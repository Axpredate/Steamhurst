//! Idle planning, pacing, local run state and history.
//!
//! The scheduler is pure and deterministic for a given seed and start time, so tests use a
//! fake clock instead of sleeping. The live runner in `steam.rs` owns the Steam connection.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Result, SteamhurstError};

/// Maximum number of apps sent in one playtime status.
pub const MAX_PLAYTIME_APPS: usize = 32;
/// Default interval between card-farm rotations (30 minutes).
pub const DEFAULT_ROTATE_SECS: u64 = 30 * 60;
/// Minimum refresh interval for the playing status (15 minutes).
pub const MIN_HEARTBEAT_SECS: u64 = 15 * 60;
/// Maximum refresh interval for the playing status (30 minutes).
pub const MAX_HEARTBEAT_SECS: u64 = 30 * 60;
/// A running state older than this is treated as stale after a crash.
pub const STALE_STATE_SECS: u64 = 90;
/// Card rotation intervals vary by up to 20 percent around the base value.
pub const ROTATE_JITTER_PERCENT: u64 = 20;
const MAX_BACKOFF_SECS: u64 = 300;
const BASE_BACKOFF_SECS: u64 = 5;

const STATE_FILE: &str = "idle_state.json";
const STOP_FILE: &str = "idle_stop.flag";
const HISTORY_FILE: &str = "idle_history.jsonl";

/// Seconds since the Unix epoch, or zero if the clock is before 1970.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Random seed from the OS, with a time-based fallback.
pub fn random_seed() -> u64 {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_ok() {
        u64::from_le_bytes(bytes)
    } else {
        unix_now().wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (std::process::id() as u64)
    }
}

/// How games are idled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdleMode {
    /// Farm cards: one game at a time, rotating after paced intervals.
    Cards,
    /// Build playtime: show all selected games as playing together.
    Playtime,
}

impl IdleMode {
    pub fn parse(value: &str) -> std::result::Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "cards" | "card" => Ok(Self::Cards),
            "playtime" | "play" => Ok(Self::Playtime),
            other => Err(format!(
                "unknown idle mode `{other}`; use `cards` or `playtime`"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cards => "cards",
            Self::Playtime => "playtime",
        }
    }
}

/// Validated idle plan from CLI arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdlePlan {
    pub mode: IdleMode,
    pub apps: Vec<u32>,
    pub rotate_base_secs: u64,
    pub duration_secs: Option<u64>,
}

impl IdlePlan {
    /// Validates apps and timings. Duplicate app IDs are removed while keeping order.
    pub fn new(
        mode: IdleMode,
        apps: Vec<u32>,
        rotate_base_secs: u64,
        duration_secs: Option<u64>,
    ) -> std::result::Result<Self, String> {
        let mut unique = Vec::new();
        for app in apps {
            if app == 0 {
                return Err("app ID must be greater than zero".to_string());
            }
            if !unique.contains(&app) {
                unique.push(app);
            }
        }
        if unique.is_empty() {
            return Err("choose at least one app with --app <APP_ID>".to_string());
        }
        if mode == IdleMode::Playtime && unique.len() > MAX_PLAYTIME_APPS {
            return Err(format!(
                "playtime mode accepts at most {MAX_PLAYTIME_APPS} apps"
            ));
        }
        if rotate_base_secs == 0 {
            return Err("rotation interval must be greater than zero".to_string());
        }
        if duration_secs == Some(0) {
            return Err("duration must be greater than zero".to_string());
        }
        Ok(Self {
            mode,
            apps: unique,
            rotate_base_secs,
            duration_secs,
        })
    }
}

/// Something the runner must do at the current time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdleEvent {
    Rotate { previous: u32, next: u32, at: u64 },
    Heartbeat { at: u64 },
    Finished { at: u64 },
}

/// Small deterministic random generator (SplitMix64) for pacing.
#[derive(Debug, Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    fn range_inclusive(&mut self, min: u64, max: u64) -> u64 {
        if max <= min {
            return min;
        }
        let span = max - min + 1;
        min + (self.next_u64() % span)
    }
}

fn rotation_interval(rng: &mut SplitMix64, base_secs: u64) -> u64 {
    let base = base_secs.max(1);
    let min = (base.saturating_mul(100 - ROTATE_JITTER_PERCENT) / 100).max(1);
    let max = (base.saturating_mul(100 + ROTATE_JITTER_PERCENT) / 100).max(min);
    rng.range_inclusive(min, max)
}

fn heartbeat_interval(rng: &mut SplitMix64) -> u64 {
    rng.range_inclusive(MIN_HEARTBEAT_SECS, MAX_HEARTBEAT_SECS)
}

/// Reconnect backoff in seconds: 5, 10, 20, 40, 80, 160, then 300.
pub fn reconnect_delay_secs(attempt: u32) -> u64 {
    let shift = attempt.min(6);
    BASE_BACKOFF_SECS
        .saturating_mul(1u64 << shift)
        .min(MAX_BACKOFF_SECS)
}

/// Stateful idle scheduler driven by a clock in epoch seconds.
#[derive(Debug, Clone)]
pub struct IdleSchedule {
    plan: IdlePlan,
    index: usize,
    started_at: u64,
    rotates_at: Option<u64>,
    heartbeat_at: u64,
    ends_at: Option<u64>,
    rng: SplitMix64,
}

impl IdleSchedule {
    pub fn new(plan: IdlePlan, now: u64, seed: u64) -> Self {
        let mut rng = SplitMix64::new(seed);
        let ends_at = plan.duration_secs.map(|secs| now.saturating_add(secs));
        let rotates_at = if plan.mode == IdleMode::Cards {
            Some(now.saturating_add(rotation_interval(&mut rng, plan.rotate_base_secs)))
        } else {
            None
        };
        let heartbeat_at = now.saturating_add(heartbeat_interval(&mut rng));
        Self {
            plan,
            index: 0,
            started_at: now,
            rotates_at,
            heartbeat_at,
            ends_at,
            rng,
        }
    }

    pub fn plan(&self) -> &IdlePlan {
        &self.plan
    }

    pub fn started_at(&self) -> u64 {
        self.started_at
    }

    pub fn ends_at(&self) -> Option<u64> {
        self.ends_at
    }

    pub fn is_finished(&self, now: u64) -> bool {
        self.ends_at.is_some_and(|end| now >= end)
    }

    pub fn current_app(&self) -> Option<u32> {
        if self.plan.mode == IdleMode::Cards {
            self.plan.apps.get(self.index).copied()
        } else {
            None
        }
    }

    /// Current card-mode app list (it can shrink when drops run out).
    pub fn apps(&self) -> &[u32] {
        &self.plan.apps
    }

    /// True when the card rotation timer is due at `now`.
    pub fn cards_rotation_due(&self, now: u64) -> bool {
        self.plan.mode == IdleMode::Cards && self.rotates_at.is_some_and(|at| now >= at)
    }

    /// Replaces the card-mode app list during a run and starts at the first app. Returns the
    /// new current app. Used when a live drop check finds drained games.
    pub fn replace_apps(&mut self, now: u64, apps: Vec<u32>) -> Option<u32> {
        if self.plan.mode != IdleMode::Cards || apps.is_empty() {
            return None;
        }
        self.plan.apps = apps;
        self.index = 0;
        let interval = rotation_interval(&mut self.rng, self.plan.rotate_base_secs);
        self.rotates_at = Some(now.saturating_add(interval));
        self.plan.apps.first().copied()
    }

    /// App IDs currently shown as playing.
    pub fn playing(&self) -> Vec<u32> {
        match self.plan.mode {
            IdleMode::Cards => self
                .plan
                .apps
                .get(self.index)
                .map(|&app| vec![app])
                .unwrap_or_default(),
            IdleMode::Playtime => self.plan.apps.clone(),
        }
    }

    /// Earliest time when work is due, or `None` when only a stop can end the session.
    pub fn next_deadline(&self) -> Option<u64> {
        let mut deadline = self.heartbeat_at;
        if let Some(rotate) = self.rotates_at {
            deadline = deadline.min(rotate);
        }
        if let Some(end) = self.ends_at {
            deadline = deadline.min(end);
        }
        Some(deadline)
    }

    /// Applies all work due at `now`. Call at most once per timestamp to avoid extra rotations
    /// if callers pass a time far in the future; the runner calls this only after sleeping to
    /// the next deadline.
    pub fn tick(&mut self, now: u64) -> Vec<IdleEvent> {
        let mut events = Vec::new();
        if self.is_finished(now) {
            events.push(IdleEvent::Finished { at: now });
            return events;
        }
        let mut rotated = false;
        if self.plan.mode == IdleMode::Cards {
            if let Some(deadline) = self.rotates_at {
                if now >= deadline && self.plan.apps.len() > 1 {
                    let previous = self.plan.apps[self.index];
                    self.index = (self.index + 1) % self.plan.apps.len();
                    let next = self.plan.apps[self.index];
                    let interval = rotation_interval(&mut self.rng, self.plan.rotate_base_secs);
                    self.rotates_at = Some(now.saturating_add(interval));
                    self.heartbeat_at = now.saturating_add(heartbeat_interval(&mut self.rng));
                    rotated = true;
                    events.push(IdleEvent::Rotate {
                        previous,
                        next,
                        at: now,
                    });
                } else if now >= deadline {
                    let interval = rotation_interval(&mut self.rng, self.plan.rotate_base_secs);
                    self.rotates_at = Some(now.saturating_add(interval));
                    rotated = true;
                }
            }
        }
        if !rotated && now >= self.heartbeat_at {
            self.heartbeat_at = now.saturating_add(heartbeat_interval(&mut self.rng));
            events.push(IdleEvent::Heartbeat { at: now });
        }
        events
    }
}

/// Lifecycle state saved in the data folder for `idle status` and `idle stop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Stopped,
    Finished,
    Failed,
}

/// Remaining card drops for one app, saved for display in `idle status` and the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppDrops {
    pub app_id: u32,
    pub remaining: u32,
}

/// Saved idle state. No tokens are stored here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleState {
    pub pid: u32,
    pub mode: IdleMode,
    pub apps: Vec<u32>,
    pub current_apps: Vec<u32>,
    pub started_at: u64,
    pub updated_at: u64,
    pub ends_at: Option<u64>,
    pub status: RunStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// Last known remaining card drops. May be stale; refreshed at each card rotation when a
    /// Steam Web API key is set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drops_remaining: Vec<AppDrops>,
}

impl IdleState {
    /// True when the runner is still running and its heartbeat is fresh.
    pub fn is_active(&self, now: u64) -> bool {
        self.status == RunStatus::Running && now <= self.updated_at.saturating_add(STALE_STATE_SECS)
    }
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::Finished => "finished",
            Self::Failed => "failed",
        }
    }
}

/// One finished idling span for one app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleHistoryRecord {
    pub app_id: u32,
    pub mode: IdleMode,
    pub started_at: u64,
    pub ended_at: u64,
    pub seconds: u64,
    pub reason: String,
}

/// Reads and writes local idle state, stop requests and history.
#[derive(Debug, Clone)]
pub struct IdleStore {
    data_dir: PathBuf,
}

impl IdleStore {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    pub fn state_path(&self) -> PathBuf {
        self.data_dir.join(STATE_FILE)
    }

    pub fn stop_path(&self) -> PathBuf {
        self.data_dir.join(STOP_FILE)
    }

    pub fn history_path(&self) -> PathBuf {
        self.data_dir.join(HISTORY_FILE)
    }

    pub fn load_state(&self) -> Result<Option<IdleState>> {
        let path = self.state_path();
        match fs::read(&path) {
            Ok(bytes) => {
                let state = serde_json::from_slice(&bytes).map_err(|_| {
                    SteamhurstError::Idle("saved idle state is damaged".to_string())
                })?;
                Ok(Some(state))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save_state(&self, state: &IdleState) -> Result<()> {
        self.ensure_dir()?;
        let bytes = serde_json::to_vec_pretty(state)?;
        write_atomic_private(&self.state_path(), &bytes)
    }

    pub fn request_stop(&self) -> Result<()> {
        self.ensure_dir()?;
        write_private_file(&self.stop_path(), format!("{}\n", unix_now()).as_bytes())
    }

    pub fn stop_requested(&self) -> bool {
        self.stop_path().exists()
    }

    pub fn clear_stop(&self) -> Result<()> {
        match fs::remove_file(self.stop_path()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn append_history(&self, record: &IdleHistoryRecord) -> Result<()> {
        self.ensure_dir()?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.history_path())?;
        let line = serde_json::to_string(record)?;
        writeln!(file, "{line}")?;
        file.sync_data()?;
        Ok(())
    }

    /// Returns up to `limit` records, oldest first. Damaged lines are skipped.
    pub fn read_history(&self, limit: usize) -> Result<Vec<IdleHistoryRecord>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let bytes = match fs::read(self.history_path()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut records: Vec<IdleHistoryRecord> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if records.len() > limit {
            let start = records.len() - limit;
            records.drain(0..start);
        }
        Ok(records)
    }

    fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.data_dir, fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
        file
    };
    #[cfg(not(unix))]
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut temp = path.as_os_str().to_os_string();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    write_private_file(&temp, bytes)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "steamhurst-idle-{}-{}-{tag}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn plan_validates_and_deduplicates_apps() {
        let plan = IdlePlan::new(IdleMode::Cards, vec![440, 570, 440], 1800, None).unwrap();
        assert_eq!(plan.apps, vec![440, 570]);
        assert!(IdlePlan::new(IdleMode::Cards, vec![], 1800, None).is_err());
        assert!(IdlePlan::new(IdleMode::Cards, vec![0], 1800, None).is_err());
        assert!(IdlePlan::new(IdleMode::Cards, vec![440], 0, None).is_err());
        assert!(IdlePlan::new(IdleMode::Cards, vec![440], 1800, Some(0)).is_err());
        let apps: Vec<u32> = (1..=33).collect();
        assert!(IdlePlan::new(IdleMode::Playtime, apps.clone(), 1800, None).is_err());
        assert!(IdlePlan::new(IdleMode::Cards, apps, 1800, None).is_ok());
    }

    #[test]
    fn cards_mode_rotates_in_order_with_paced_intervals() {
        let plan = IdlePlan::new(IdleMode::Cards, vec![10, 20, 30], 100, None).unwrap();
        let mut schedule = IdleSchedule::new(plan, 1000, 42);
        assert_eq!(schedule.playing(), vec![10]);
        let rotate_at = schedule.next_deadline().unwrap();
        assert!((1080..=1120).contains(&rotate_at));
        assert!(schedule.tick(rotate_at - 1).is_empty());
        let events = schedule.tick(rotate_at);
        assert!(matches!(
            events.first(),
            Some(IdleEvent::Rotate {
                previous: 10,
                next: 20,
                at,
            }) if *at == rotate_at
        ));
        assert_eq!(schedule.playing(), vec![20]);
        let next_at = schedule.next_deadline().unwrap();
        assert!(schedule.tick(next_at).iter().any(|event| matches!(
            event,
            IdleEvent::Rotate {
                previous: 20,
                next: 30,
                ..
            }
        )));
        let last_at = schedule.next_deadline().unwrap();
        assert!(schedule.tick(last_at).iter().any(|event| matches!(
            event,
            IdleEvent::Rotate {
                previous: 30,
                next: 10,
                ..
            }
        )));
    }

    #[test]
    fn cards_interval_stays_within_jitter_bounds() {
        for seed in 0..50 {
            let plan = IdlePlan::new(IdleMode::Cards, vec![1, 2], 1800, None).unwrap();
            let schedule = IdleSchedule::new(plan, 0, seed);
            let deadline = schedule.rotates_at.unwrap();
            assert!((1440..=2160).contains(&deadline), "seed {seed}: {deadline}");
        }
    }

    #[test]
    fn playtime_mode_sends_all_apps_and_sends_heartbeat() {
        let plan = IdlePlan::new(IdleMode::Playtime, vec![1, 2, 3], 1800, None).unwrap();
        let mut schedule = IdleSchedule::new(plan, 500, 7);
        assert_eq!(schedule.playing(), vec![1, 2, 3]);
        let heartbeat_at = schedule.next_deadline().unwrap();
        assert!((500 + MIN_HEARTBEAT_SECS..=500 + MAX_HEARTBEAT_SECS).contains(&heartbeat_at));
        let events = schedule.tick(heartbeat_at);
        assert_eq!(events, vec![IdleEvent::Heartbeat { at: heartbeat_at }]);
        assert!(schedule.tick(heartbeat_at + 1).is_empty());
    }

    #[test]
    fn duration_finishes_before_rotation_and_heartbeat() {
        let plan = IdlePlan::new(IdleMode::Cards, vec![10, 20], 100, Some(50)).unwrap();
        let mut schedule = IdleSchedule::new(plan, 1000, 5);
        assert_eq!(schedule.ends_at(), Some(1050));
        assert!(!schedule.is_finished(1049));
        assert_eq!(schedule.tick(1050), vec![IdleEvent::Finished { at: 1050 }]);
        assert!(schedule.is_finished(1050));
    }

    #[test]
    fn reconnect_backoff_grows_and_caps() {
        assert_eq!(reconnect_delay_secs(0), 5);
        assert_eq!(reconnect_delay_secs(1), 10);
        assert_eq!(reconnect_delay_secs(2), 20);
        assert_eq!(reconnect_delay_secs(6), 300);
        assert_eq!(reconnect_delay_secs(100), 300);
    }

    #[test]
    fn store_round_trips_state_and_history() {
        let dir = test_dir("store");
        let store = IdleStore::new(&dir);
        assert_eq!(store.load_state().unwrap(), None);
        assert!(!store.stop_requested());
        assert!(store.read_history(10).unwrap().is_empty());

        let state = IdleState {
            pid: 1234,
            mode: IdleMode::Cards,
            apps: vec![440, 570],
            current_apps: vec![440],
            started_at: 100,
            updated_at: 110,
            ends_at: Some(500),
            status: RunStatus::Running,
            last_error: None,
            drops_remaining: vec![AppDrops {
                app_id: 440,
                remaining: 2,
            }],
        };
        store.save_state(&state).unwrap();
        assert_eq!(store.load_state().unwrap(), Some(state.clone()));
        assert!(state.is_active(110));
        assert!(!state.is_active(110 + STALE_STATE_SECS + 1));

        store.request_stop().unwrap();
        assert!(store.stop_requested());
        store.clear_stop().unwrap();
        assert!(!store.stop_requested());

        let record = IdleHistoryRecord {
            app_id: 440,
            mode: IdleMode::Cards,
            started_at: 100,
            ended_at: 220,
            seconds: 120,
            reason: "rotated".to_string(),
        };
        store.append_history(&record).unwrap();
        store.append_history(&record).unwrap();
        assert_eq!(store.read_history(1).unwrap().len(), 1);
        assert_eq!(store.read_history(10).unwrap().len(), 2);
        assert_eq!(store.read_history(10).unwrap()[0], record);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn damaged_state_is_reported() {
        let dir = test_dir("damaged");
        let store = IdleStore::new(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(store.state_path(), b"not json").unwrap();
        assert!(store.load_state().is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
