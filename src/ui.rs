//! Desktop UI built with egui (pure Rust, no webview).
//!
//! The window has three pages in a left sidebar: Home (one-click idling and onboarding),
//! Your games (library with art, drops and safety marks) and Settings (account, Steam Web API
//! key, lists and about). Network work runs on a helper thread so the window stays responsive.
//! Idling runs as the normal `steamhurst idle start` child process, so state, stop and history
//! stay in one place.

use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Align, Color32, FontId, Layout, Rect, RichText, Rounding, Stroke, Vec2};

use crate::artwork::{Artwork, ArtworkStore};
use crate::config::{Settings, SettingsStore};
use crate::drops;
use crate::error::{Result, SteamhurstError};
use crate::idle::{self, IdleMode, IdleState, IdleStore};
use crate::model::{Game, REFUND_PLAYTIME_MINUTES};
use crate::paths;
use crate::policy;
use crate::session::{Session, SESSION_STDIN_ENV};
use crate::steam;
use crate::steam_local;
use crate::vault::{Backend, VaultStore};

const BG: Color32 = Color32::from_rgb(10, 14, 24);
const PANEL: Color32 = Color32::from_rgb(18, 25, 40);
const CARD: Color32 = Color32::from_rgb(25, 34, 54);
const CARD_HOVER: Color32 = Color32::from_rgb(33, 45, 70);
const ACCENT: Color32 = Color32::from_rgb(79, 209, 197);
const ACCENT_DARK: Color32 = Color32::from_rgb(24, 68, 68);
const WARN: Color32 = Color32::from_rgb(245, 179, 66);
const DANGER: Color32 = Color32::from_rgb(239, 108, 108);
const TEXT: Color32 = Color32::from_rgb(232, 238, 248);
const MUTED: Color32 = Color32::from_rgb(148, 163, 184);
const BORDER: Color32 = Color32::from_rgb(38, 49, 74);
const MAX_COVER_TEXTURES: usize = 120;
const IDLE_LOG_FILE: &str = "idle_child.log";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Games,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    WithDrops,
    NeedsAttention,
    Whitelisted,
    Selected,
}

enum UiMessage {
    Loaded {
        account: String,
        steam_id: String,
        games: Vec<Game>,
        warnings: Vec<String>,
        has_key: bool,
    },
    Error(String),
}

enum LoginMessage {
    QrCode(String),
    Scanned,
    Done(Session),
    Failed(String),
}

struct GameEntry {
    game: Game,
    selected: bool,
    art_checked: bool,
    art: Option<Artwork>,
    hero_tex: Option<egui::TextureHandle>,
    cover_tex: Option<egui::TextureHandle>,
}

/// Launches the desktop app. Returns an error message when the window cannot start.
pub fn run() -> std::result::Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1300.0, 840.0])
            .with_min_inner_size([800.0, 500.0])
            .with_title("Steamhurst"),
        ..Default::default()
    };
    eframe::run_native(
        "Steamhurst",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
    .map_err(|error| format!("could not open the window: {error}"))
}

struct App {
    data_dir: std::path::PathBuf,
    art_store: ArtworkStore,
    settings_store: SettingsStore,
    settings: Settings,
    whitelist_text: String,
    blacklist_text: String,
    page: Page,
    session: Option<Session>,
    login_notice: String,
    needs_passphrase: bool,
    passphrase: String,
    focus_vault_field: bool,
    qr_rx: Option<Receiver<LoginMessage>>,
    qr_url: Option<String>,
    qr_status: String,
    local_accounts: Vec<steam_local::LocalAccount>,
    pending_session: Option<Session>,
    new_passphrase: String,
    new_passphrase_repeat: String,
    save_notice: String,
    auto_refresh: bool,
    api_key_present: bool,
    api_key_input: String,
    api_key_notice: String,
    games: Vec<GameEntry>,
    preview: Option<u32>,
    filter: Filter,
    search: String,
    loading: bool,
    rx: Option<Receiver<UiMessage>>,
    warnings: Vec<String>,
    status: String,
    mode: IdleMode,
    rotate_minutes: u64,
    duration_text: String,
    child: Option<Child>,
    idle_state: Option<IdleState>,
    idle_running: bool,
    last_poll: Instant,
    cover_count: usize,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_theme(&cc.egui_ctx);
        let data_dir = paths::data_dir();
        let settings_store = SettingsStore::new(paths::config_dir());
        let settings = settings_store
            .load()
            .unwrap_or_else(|_| Settings::default());
        let mode = IdleMode::parse(&settings.mode).unwrap_or(IdleMode::Cards);
        let duration_text = settings
            .duration_minutes
            .map(|minutes| minutes.to_string())
            .unwrap_or_default();
        let rotate_minutes = settings.rotate_minutes.max(1);
        let mut app = Self {
            data_dir: data_dir.clone(),
            art_store: ArtworkStore::detect(&data_dir),
            settings_store,
            whitelist_text: join_ids(&settings.whitelist),
            blacklist_text: join_ids(&settings.blacklist),
            settings,
            page: Page::Home,
            session: None,
            login_notice: String::new(),
            needs_passphrase: false,
            passphrase: String::new(),
            focus_vault_field: false,
            qr_rx: None,
            qr_url: None,
            qr_status: String::new(),
            local_accounts: if cfg!(any(windows, target_os = "linux")) {
                steam_local::accounts()
            } else {
                Vec::new()
            },
            pending_session: None,
            new_passphrase: String::new(),
            new_passphrase_repeat: String::new(),
            save_notice: String::new(),
            auto_refresh: false,
            api_key_present: drops::api_key_status() != drops::ApiKeyStatus::Missing,
            api_key_input: String::new(),
            api_key_notice: String::new(),
            games: Vec::new(),
            preview: None,
            filter: Filter::All,
            search: String::new(),
            loading: false,
            rx: None,
            warnings: Vec::new(),
            status: "Ready.".to_string(),
            mode,
            rotate_minutes,
            duration_text,
            child: None,
            idle_state: None,
            idle_running: false,
            last_poll: Instant::now() - Duration::from_secs(5),
            cover_count: 0,
        };
        app.try_load_session();
        app.auto_refresh = app.session.is_some();
        app
    }

    fn save_settings(&mut self) {
        if let Err(error) = self.settings_store.save(&self.settings) {
            self.status = format!("Could not save settings: {error}");
        }
    }

    fn try_load_session(&mut self) {
        let store = VaultStore::new(self.data_dir.clone());
        match store.backend() {
            None => {
                self.session = None;
                self.needs_passphrase = false;
                self.login_notice = if cfg!(any(windows, target_os = "linux")) {
                    "No saved Steam login. Use your Steam account on this PC, or sign in with the Steam mobile app."
                        .to_string()
                } else {
                    "No saved Steam login. Sign in below with the Steam mobile app.".to_string()
                };
            }
            Some(Backend::Keyring) => match store.load_keyring() {
                Ok(session) => {
                    self.session = Some(session);
                    self.needs_passphrase = false;
                    self.login_notice.clear();
                }
                Err(error) => {
                    self.login_notice = error.to_string();
                }
            },
            Some(Backend::EncryptedFile) => {
                self.session = None;
                self.needs_passphrase = true;
                self.focus_vault_field = true;
                self.login_notice =
                    "This login is in an encrypted vault. Enter the vault passphrase to unlock it."
                        .to_string();
            }
        }
    }

    fn unlock_vault(&mut self) {
        let store = VaultStore::new(self.data_dir.clone());
        match store.load_encrypted(self.passphrase.trim()) {
            Ok(session) => {
                self.session = Some(session);
                self.needs_passphrase = false;
                self.passphrase.clear();
                self.login_notice.clear();
            }
            Err(error) => {
                self.login_notice = error.to_string();
                self.focus_vault_field = true;
            }
        }
    }

    fn cancel_login(&mut self) {
        self.qr_rx = None;
        self.qr_url = None;
        self.qr_status.clear();
    }

    fn begin_qr_login(&mut self, ctx: &egui::Context) {
        self.cancel_login();
        self.pending_session = None;
        self.login_notice.clear();
        self.save_notice.clear();
        let (tx, rx) = mpsc::channel();
        self.qr_rx = Some(rx);
        self.qr_status = "Requesting a sign-in code from Steam...".to_string();
        let ctx = ctx.clone();
        let stage_tx = tx.clone();
        let stage_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(steam::login_with_qr_with(|stage| {
                    let message = match stage {
                        steam::QrLoginStage::QrCode(url) => LoginMessage::QrCode(url),
                        steam::QrLoginStage::Scanned => LoginMessage::Scanned,
                    };
                    let _ = stage_tx.send(message);
                    stage_ctx.request_repaint();
                })),
                Err(error) => Err(SteamhurstError::Message(format!(
                    "could not start network runtime: {error}"
                ))),
            };
            let message = match result {
                Ok(session) => LoginMessage::Done(session),
                Err(error) => LoginMessage::Failed(error.to_string()),
            };
            let _ = tx.send(message);
            ctx.request_repaint();
        });
    }

    fn poll_login(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.qr_rx else {
            return;
        };
        let message = match rx.try_recv() {
            Ok(message) => message,
            Err(_) => return,
        };
        match message {
            LoginMessage::QrCode(url) => {
                self.qr_url = Some(url);
                self.qr_status = "Scan this QR code with the Steam mobile app.".to_string();
            }
            LoginMessage::Scanned => {
                self.qr_status =
                    "Code scanned. Approve the sign-in in the Steam mobile app.".to_string();
            }
            LoginMessage::Done(session) => {
                self.qr_rx = None;
                self.qr_url = None;
                self.accept_session(session, ctx);
            }
            LoginMessage::Failed(error) => {
                self.qr_rx = None;
                self.qr_url = None;
                self.qr_status = error;
            }
        }
    }

    fn accept_session(&mut self, session: Session, ctx: &egui::Context) {
        let store = VaultStore::new(self.data_dir.clone());
        match store.save_keyring(&session) {
            Ok(true) => {
                self.session = Some(session);
                self.pending_session = None;
                self.login_notice.clear();
                self.qr_status.clear();
                self.qr_rx = None;
                self.qr_url = None;
                self.page = Page::Home;
                self.status = "Signed in. Reading library and card drops...".to_string();
                self.refresh(ctx);
            }
            Ok(false) => {
                self.pending_session = Some(session);
                self.focus_vault_field = true;
                self.save_notice =
                    "The OS keyring is not available. Set a vault passphrase to save this login on this computer."
                        .to_string();
            }
            Err(error) => {
                self.login_notice = format!("Signed in, but could not save the login: {error}");
            }
        }
    }

    fn save_pending_session(&mut self, ctx: &egui::Context) {
        let Some(session) = self.pending_session.clone() else {
            return;
        };
        let pass = self.new_passphrase.clone();
        if pass.chars().count() < 8 {
            self.save_notice = "Passphrase must have at least 8 characters.".to_string();
            self.focus_vault_field = true;
            return;
        }
        if pass != self.new_passphrase_repeat {
            self.save_notice = "Passphrases do not match.".to_string();
            self.focus_vault_field = true;
            return;
        }
        let store = VaultStore::new(self.data_dir.clone());
        match store.save_encrypted(&session, &pass) {
            Ok(()) => {
                self.pending_session = None;
                self.new_passphrase.clear();
                self.new_passphrase_repeat.clear();
                self.save_notice.clear();
                self.login_notice.clear();
                self.session = Some(session);
                self.page = Page::Home;
                self.status = "Signed in. Reading library and card drops...".to_string();
                self.refresh(ctx);
            }
            Err(error) => self.save_notice = error.to_string(),
        }
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        if self.session.is_none() {
            self.try_load_session();
            if self.session.is_none() {
                self.status = self.login_notice.clone();
                return;
            }
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let api_key = drops::load_api_key();
        self.loading = true;
        self.status = "Reading library and card drops...".to_string();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(load_data(
                    &session,
                    api_key.as_ref().map(|key| key.as_str()),
                )),
                Err(error) => Err(SteamhurstError::Message(format!(
                    "could not start network runtime: {error}"
                ))),
            };
            let message = match result {
                Ok((account, steam_id, games, warnings)) => UiMessage::Loaded {
                    account,
                    steam_id,
                    games,
                    warnings,
                    has_key: api_key.is_some(),
                },
                Err(error) => UiMessage::Error(error.to_string()),
            };
            let _ = tx.send(message);
            ctx.request_repaint();
        });
    }

    fn poll_messages(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        let message = match rx.try_recv() {
            Ok(message) => message,
            Err(_) => return,
        };
        self.rx = None;
        self.loading = false;
        match message {
            UiMessage::Loaded {
                account,
                steam_id,
                games,
                warnings,
                has_key,
            } => {
                self.warnings = warnings;
                self.api_key_present =
                    has_key || drops::api_key_status() != drops::ApiKeyStatus::Missing;
                self.games = games
                    .into_iter()
                    .map(|game| {
                        let auto = game.remaining_drops.is_some_and(|left| left > 0)
                            && !game.refund_risk()
                            && !self.settings.blacklist.contains(&game.app_id);
                        GameEntry {
                            game,
                            selected: auto,
                            art_checked: false,
                            art: None,
                            hero_tex: None,
                            cover_tex: None,
                        }
                    })
                    .collect();
                self.cover_count = 0;
                self.preview = self
                    .games
                    .iter()
                    .find(|entry| entry.selected)
                    .or_else(|| self.games.first())
                    .map(|entry| entry.game.app_id);
                self.status = format!(
                    "{} games loaded for {} ({}).",
                    self.games.len(),
                    account,
                    steam_id
                );
            }
            UiMessage::Error(error) => {
                self.status = format!("Refresh failed: {error}");
            }
        }
    }

    fn poll_idle(&mut self, ctx: &egui::Context) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.child = None;
                    if !status.success() {
                        let tail = self.idle_log_tail();
                        self.status = format!("Idling stopped: {tail}");
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    self.child = None;
                    self.status = format!("Could not check the idle process: {error}");
                }
            }
        }
        if self.last_poll.elapsed() >= Duration::from_millis(700) {
            self.last_poll = Instant::now();
            let store = IdleStore::new(self.data_dir.clone());
            self.idle_state = store.load_state().ok().flatten();
            self.idle_running = self
                .idle_state
                .as_ref()
                .is_some_and(|state| state.is_active(idle::unix_now()));
        }
        if self.idle_running {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn idle_log_tail(&self) -> String {
        let text = fs::read_to_string(self.data_dir.join(IDLE_LOG_FILE)).unwrap_or_default();
        let last = text
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("the idle process exited early");
        truncate(&crate::redact::redact(last), 120)
    }

    fn start_idle(&mut self) {
        let apps: Vec<u32> = self
            .games
            .iter()
            .filter(|entry| entry.selected)
            .map(|entry| entry.game.app_id)
            .collect();
        if apps.is_empty() {
            self.status = "Select at least one game first.".to_string();
            return;
        }
        let Some(session) = self.session.clone() else {
            self.status = "Sign in before idling.".to_string();
            return;
        };
        let Ok(mut payload) = serde_json::to_vec(&session) else {
            self.status = "Could not prepare the saved login for idling.".to_string();
            return;
        };
        let Ok(exe) = std::env::current_exe() else {
            self.status = "Could not find the steamhurst program.".to_string();
            return;
        };
        let mut command = Command::new(exe);
        command
            .arg("idle")
            .arg("start")
            .arg("--explicit")
            .arg("--mode")
            .arg(self.mode.as_str())
            .arg("--rotate-minutes")
            .arg(self.rotate_minutes.max(1).to_string());
        for app in &apps {
            command.arg("--app").arg(app.to_string());
        }
        if let Ok(minutes) = self.duration_text.trim().parse::<u64>() {
            if minutes > 0 {
                command.arg("--duration-minutes").arg(minutes.to_string());
            }
        }
        // Pass the unlocked session on stdin so the child does not ask for the vault
        // passphrase again. Keep its error output in a log file for the window status.
        let log = fs::create_dir_all(&self.data_dir)
            .ok()
            .and_then(|_| fs::File::create(self.data_dir.join(IDLE_LOG_FILE)).ok());
        command
            .env(SESSION_STDIN_ENV, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null());
        match log {
            Some(file) => command.stderr(Stdio::from(file)),
            None => command.stderr(Stdio::null()),
        };
        match command.spawn() {
            Ok(mut child) => {
                let sent = match child.stdin.take() {
                    Some(mut stdin) => {
                        use std::io::Write as _;
                        stdin.write_all(&payload)
                    }
                    None => Err(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        "the idle process has no input pipe",
                    )),
                };
                {
                    use zeroize::Zeroize as _;
                    payload.zeroize();
                }
                if let Err(error) = sent {
                    let _ = child.kill();
                    let _ = child.wait();
                    self.status = format!("Could not start idling: {error}");
                    return;
                }
                self.child = Some(child);
                self.status = format!("Started idling {} game(s).", apps.len());
                self.last_poll = Instant::now() - Duration::from_secs(5);
            }
            Err(error) => {
                self.status = format!("Could not start idling: {error}");
            }
        }
    }

    fn stop_idle(&mut self) {
        let store = IdleStore::new(self.data_dir.clone());
        match store.request_stop() {
            Ok(()) => {
                self.status =
                    "Stop requested. The session clears playing status and logs off.".to_string()
            }
            Err(error) => self.status = format!("Could not request stop: {error}"),
        }
    }

    fn ensure_art(&mut self, ctx: &egui::Context, app_id: u32, load_cover: bool) {
        let Some(index) = self
            .games
            .iter()
            .position(|entry| entry.game.app_id == app_id)
        else {
            return;
        };
        if self.games[index].art_checked {
            return;
        }
        self.games[index].art_checked = true;
        let Ok(art) = self.art_store.extract(app_id) else {
            return;
        };
        if let Some(path) = &art.hero {
            self.games[index].hero_tex = load_texture(ctx, app_id, "hero", path, 1280, 512);
        }
        if load_cover && self.cover_count < MAX_COVER_TEXTURES {
            if let Some(path) = &art.cover {
                self.games[index].cover_tex = load_texture(ctx, app_id, "cover", path, 320, 440);
                if self.games[index].cover_tex.is_some() {
                    self.cover_count += 1;
                }
            }
        }
        self.games[index].art = Some(art);
    }

    fn ensure_visible_art(&mut self, ctx: &egui::Context) {
        let mut ids: Vec<u32> = Vec::new();
        if let Some(preview) = self.preview {
            ids.push(preview);
        }
        for entry in &self.games {
            if self.filter.matches(entry, &self.settings, &self.search) {
                ids.push(entry.game.app_id);
                if ids.len() >= 48 {
                    break;
                }
            }
        }
        for id in ids {
            let load_cover = self.cover_count < MAX_COVER_TEXTURES;
            self.ensure_art(ctx, id, load_cover);
        }
    }

    fn toggle_whitelist(&mut self, app_id: u32) {
        if let Some(position) = self.settings.whitelist.iter().position(|id| *id == app_id) {
            self.settings.whitelist.remove(position);
        } else {
            self.settings.whitelist.push(app_id);
            self.settings.blacklist.retain(|id| *id != app_id);
        }
        self.settings.whitelist.sort_unstable();
        self.whitelist_text = join_ids(&self.settings.whitelist);
        self.blacklist_text = join_ids(&self.settings.blacklist);
        self.save_settings();
    }

    fn toggle_blacklist(&mut self, app_id: u32) {
        if let Some(position) = self.settings.blacklist.iter().position(|id| *id == app_id) {
            self.settings.blacklist.remove(position);
        } else {
            self.settings.blacklist.push(app_id);
            self.settings.whitelist.retain(|id| *id != app_id);
        }
        self.settings.blacklist.sort_unstable();
        self.whitelist_text = join_ids(&self.settings.whitelist);
        self.blacklist_text = join_ids(&self.settings.blacklist);
        self.save_settings();
    }

    fn draw_nav(&mut self, ctx: &egui::Context) {
        let mut go: Option<Page> = None;
        egui::SidePanel::left("nav")
            .exact_width(212.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::same(14.0)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("STEAMHURST")
                        .size(21.0)
                        .strong()
                        .color(ACCENT),
                );
                ui.label(RichText::new("calm card farming").size(11.0).color(MUTED));
                ui.add_space(22.0);
                for (page, label, hint) in [
                    (Page::Home, "Home", "Start idling and see live status"),
                    (
                        Page::Games,
                        "Your games",
                        "Library, card drops and safety marks",
                    ),
                    (Page::Settings, "Settings", "Account, Web API key and lists"),
                ] {
                    let active = self.page == page;
                    let button = egui::Button::new(RichText::new(label).size(15.0).strong().color(
                        if active {
                            Color32::from_rgb(8, 20, 20)
                        } else {
                            TEXT
                        },
                    ))
                    .fill(if active { ACCENT } else { Color32::TRANSPARENT })
                    .min_size(Vec2::new(ui.available_width(), 38.0))
                    .rounding(Rounding::same(10.0));
                    if ui.add(button).on_hover_text(hint).clicked() {
                        go = Some(page);
                    }
                    ui.add_space(4.0);
                }
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.label(
                        RichText::new(format!("Steamhurst v{}", env!("CARGO_PKG_VERSION")))
                            .size(10.0)
                            .color(MUTED),
                    );
                    ui.add_space(8.0);
                    if let Some(session) = &self.session {
                        egui::Frame::none()
                            .fill(CARD)
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::same(10.0))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(truncate(&session.account_name, 20))
                                        .size(13.0)
                                        .strong()
                                        .color(TEXT),
                                );
                                ui.label(RichText::new("Signed in").size(11.0).color(ACCENT));
                            });
                    }
                    if self.idle_running {
                        ui.add_space(6.0);
                        pill(ui, "IDLING NOW", ACCENT);
                    }
                });
            });
        if let Some(page) = go {
            self.page = page;
        }
    }

    fn draw_header(&mut self, ctx: &egui::Context) {
        let (title, subtitle) = match self.page {
            Page::Home => (
                "Home",
                "Pick your games, press Start, and Steamhurst does the rest.",
            ),
            Page::Games => (
                "Your games",
                "Click a game to preview it. Use the boxes to choose what to idle.",
            ),
            Page::Settings => (
                "Settings",
                "Your account, the Steam Web API key, safety lists and app info.",
            ),
        };
        let mut refresh = false;
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(22.0, 12.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(title).size(24.0).strong().color(TEXT));
                        ui.label(RichText::new(subtitle).size(12.0).color(MUTED));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.loading,
                                egui::Button::new(
                                    RichText::new(if self.loading {
                                        "Refreshing..."
                                    } else {
                                        "Refresh"
                                    })
                                    .color(TEXT),
                                )
                                .fill(CARD)
                                .rounding(Rounding::same(8.0)),
                            )
                            .on_hover_text("Read your Steam library and card drops again")
                            .clicked()
                        {
                            refresh = true;
                        }
                        if self.idle_running {
                            pill(ui, "IDLING", ACCENT);
                        }
                    });
                });
            });
        if refresh {
            self.refresh(ctx);
        }
    }

    fn draw_status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("statusbar")
            .frame(
                egui::Frame::none()
                    .fill(PANEL)
                    .inner_margin(egui::Margin::symmetric(18.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(truncate(&self.status, 120))
                            .size(11.0)
                            .color(MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Unofficial app. Not made by Valve.")
                                .size(10.0)
                                .color(MUTED),
                        );
                    });
                });
            });
    }

    fn draw_home(&mut self, ctx: &egui::Context) {
        let selected_count = self.games.iter().filter(|entry| entry.selected).count();
        let selected_drops: u32 = self
            .games
            .iter()
            .filter(|entry| entry.selected)
            .filter_map(|entry| entry.game.remaining_drops)
            .sum();
        let known_drops = self
            .games
            .iter()
            .filter(|entry| entry.selected)
            .all(|entry| entry.game.remaining_drops.is_some());
        let total_drops: u32 = self
            .games
            .iter()
            .filter_map(|entry| entry.game.remaining_drops)
            .sum();
        let with_drops = self
            .games
            .iter()
            .filter(|entry| entry.game.remaining_drops.is_some_and(|left| left > 0))
            .count();
        let idle_state = self.idle_state.clone();
        let idle_running = self.idle_running;
        let loading = self.loading;
        let warnings = self.warnings.clone();
        let api_key_present = self.api_key_present;

        struct QuickRow {
            app_id: u32,
            name: String,
            drops: Option<u32>,
            selected: bool,
        }
        let mut quick: Vec<QuickRow> = self
            .games
            .iter()
            .map(|entry| QuickRow {
                app_id: entry.game.app_id,
                name: entry.game.name.clone(),
                drops: entry.game.remaining_drops,
                selected: entry.selected,
            })
            .collect();
        quick.sort_by(|left, right| {
            let key = |drops: Option<u32>| match drops {
                Some(left) if left > 0 => (0u8, u32::MAX - left),
                None => (1u8, 0),
                Some(_) => (2u8, 0),
            };
            key(left.drops)
                .cmp(&key(right.drops))
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });

        let mut start = false;
        let mut stop = false;
        let mut go_settings = false;
        let mut go_games = false;
        let mut settings_changed = false;
        let mut mode = self.mode;
        let mut toggles: Vec<(u32, bool)> = Vec::new();
        let mut preview_clicked: Option<u32> = None;
        let mut select_all_drops = false;
        let mut clear_selection = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(22.0, 14.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        if !warnings.is_empty() {
                            card(ui, |ui| {
                                section_label(ui, "NOTES");
                                for warning in &warnings {
                                    ui.label(RichText::new(warning).size(12.0).color(WARN));
                                }
                            });
                            ui.add_space(12.0);
                        }

                        if !loading && (!api_key_present || selected_count == 0) {
                            card(ui, |ui| {
                                section_label(ui, "GETTING STARTED");
                                ui.add_space(6.0);
                                row_status(ui, true, "Steam account connected");
                                let mut action_settings = false;
                                let mut action_games = false;
                                if api_key_present {
                                    row_status(ui, true, "Steam Web API key added");
                                } else {
                                    row_status(ui, false, "Add a free Steam Web API key (optional, shows card drops)");
                                    action_settings = ui
                                        .add(
                                            egui::Button::new(RichText::new("Open Settings").color(TEXT))
                                                .fill(CARD_HOVER)
                                                .rounding(Rounding::same(8.0)),
                                        )
                                        .clicked();
                                }
                                if selected_count > 0 {
                                    row_status(ui, true, "Games picked for idling");
                                } else {
                                    row_status(ui, false, "Pick games to idle");
                                    action_games = ui
                                        .add(
                                            egui::Button::new(RichText::new("Open Your games").color(TEXT))
                                                .fill(CARD_HOVER)
                                                .rounding(Rounding::same(8.0)),
                                        )
                                        .clicked();
                                }
                                if action_settings {
                                    go_settings = true;
                                }
                                if action_games {
                                    go_games = true;
                                }
                            });
                            ui.add_space(12.0);
                        }

                        if let Some(state) = idle_state.as_ref().filter(|_| idle_running) {
                                let now = idle::unix_now();
                                let elapsed = now.saturating_sub(state.started_at);
                                let apps = state
                                    .current_apps
                                    .iter()
                                    .map(|app| {
                                        self.games
                                            .iter()
                                            .find(|entry| entry.game.app_id == *app)
                                            .map(|entry| entry.game.name.clone())
                                            .unwrap_or_else(|| format!("App {app}"))
                                    })
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                let time_left = state
                                    .ends_at
                                    .map(|end| format!("{} left", format_duration(end.saturating_sub(now))))
                                    .unwrap_or_else(|| "No time limit".to_string());
                                egui::Frame::none()
                                    .fill(ACCENT_DARK)
                                    .rounding(Rounding::same(14.0))
                                    .stroke(Stroke::new(1.5_f32, ACCENT))
                                    .inner_margin(egui::Margin::same(18.0))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.label(RichText::new("IDLING NOW").size(12.0).strong().color(ACCENT));
                                                ui.label(RichText::new(truncate(&apps, 70)).size(20.0).strong().color(TEXT));
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Mode: {}  ·  {} running  ·  {}",
                                                        match state.mode {
                                                            IdleMode::Cards => "farm cards",
                                                            IdleMode::Playtime => "boost playtime",
                                                        },
                                                        format_duration(elapsed),
                                                        time_left
                                                    ))
                                                    .size(12.0)
                                                    .color(TEXT),
                                                );
                                                if !state.drops_remaining.is_empty() {
                                                    let drops = state
                                                        .drops_remaining
                                                        .iter()
                                                        .map(|item| format!("{}: {} drops", item.app_id, item.remaining))
                                                        .collect::<Vec<_>>()
                                                        .join("  ·  ");
                                                    ui.label(RichText::new(drops).size(11.0).color(TEXT));
                                                }
                                            });
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new("  Stop idling  ")
                                                                .size(15.0)
                                                                .strong()
                                                                .color(TEXT),
                                                        )
                                                        .fill(Color32::from_rgb(90, 42, 42))
                                                        .min_size(Vec2::new(150.0, 40.0))
                                                        .rounding(Rounding::same(10.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    stop = true;
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(12.0);
                        } else {
                            let can_start = selected_count > 0 && !loading;
                            card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(if can_start {
                                                "Ready to idle"
                                            } else if loading {
                                                "Reading your Steam library..."
                                            } else {
                                                "Pick games to start"
                                            })
                                            .size(20.0)
                                            .strong()
                                            .color(TEXT),
                                        );
                                        let summary = if selected_count == 0 {
                                            "Go to Your games and tick the games you want to idle.".to_string()
                                        } else if known_drops {
                                            format!(
                                                "{selected_count} game(s) selected  ·  {selected_drops} card drop(s) remaining"
                                            )
                                        } else {
                                            format!(
                                                "{selected_count} game(s) selected  ·  add a Web API key to see exact card drops"
                                            )
                                        };
                                        ui.label(RichText::new(summary).size(12.0).color(MUTED));
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui
                                            .add_enabled(
                                                can_start,
                                                egui::Button::new(
                                                    RichText::new("  Start idling  ")
                                                        .size(17.0)
                                                        .strong()
                                                        .color(Color32::from_rgb(8, 20, 20)),
                                                )
                                                .fill(ACCENT)
                                                .min_size(Vec2::new(180.0, 46.0))
                                                .rounding(Rounding::same(12.0)),
                                            )
                                            .on_hover_text("Start idling in the background")
                                            .clicked()
                                        {
                                            start = true;
                                        }
                                    });
                                });
                            });
                            ui.add_space(12.0);
                        }

                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(12.0, 12.0);
                            stat_card(ui, &self.games.len().to_string(), "Games in library", TEXT);
                            stat_card(ui, &selected_count.to_string(), "Games selected", ACCENT);
                            stat_card(
                                ui,
                                &if api_key_present {
                                    total_drops.to_string()
                                } else {
                                    "?".to_string()
                                },
                                "Card drops left",
                                if api_key_present { ACCENT } else { MUTED },
                            );
                            stat_card(
                                ui,
                                &if api_key_present {
                                    with_drops.to_string()
                                } else {
                                    "?".to_string()
                                },
                                "Games with drops",
                                if api_key_present { TEXT } else { MUTED },
                            );
                        });
                        ui.add_space(14.0);

                        card(ui, |ui| {
                            section_label(ui, "WHAT DO YOU WANT TO DO?");
                            ui.add_space(8.0);
                            let half = ((ui.available_width() - 12.0) / 2.0).clamp(220.0, 420.0);
                            ui.horizontal(|ui| {
                                if choice_card(
                                    ui,
                                    half,
                                    mode == IdleMode::Cards,
                                    "Farm trading cards",
                                    "Idles one game at a time until its card drops run out. Steamhurst rotates with random gaps.",
                                ) {
                                    mode = IdleMode::Cards;
                                }
                                if choice_card(
                                    ui,
                                    half,
                                    mode == IdleMode::Playtime,
                                    "Boost playtime",
                                    "Shows up to 32 selected games as running at the same time to add playtime hours.",
                                ) {
                                    mode = IdleMode::Playtime;
                                }
                            });
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                if mode == IdleMode::Cards {
                                    ui.label(RichText::new("Minutes per game").size(12.0).color(MUTED));
                                    if ui
                                        .add(egui::Slider::new(&mut self.rotate_minutes, 5..=120))
                                        .changed()
                                    {
                                        self.settings.rotate_minutes = self.rotate_minutes;
                                        settings_changed = true;
                                    }
                                    ui.label(RichText::new("with random gaps up to 20%").size(11.0).color(MUTED));
                                } else {
                                    ui.label(
                                        RichText::new("Playtime mode keeps all selected games running together.")
                                            .size(12.0)
                                            .color(MUTED),
                                    );
                                }
                            });
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Stop after").size(12.0).color(MUTED));
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.duration_text)
                                        .hint_text("no limit")
                                        .desired_width(84.0),
                                );
                                ui.label(RichText::new("minutes (leave empty for no limit)").size(11.0).color(MUTED));
                                if ui
                                    .button("Save plan")
                                    .on_hover_text("Save these options for the next start")
                                    .clicked()
                                {
                                    let minutes = self
                                        .duration_text
                                        .trim()
                                        .parse::<u64>()
                                        .ok()
                                        .filter(|minutes| *minutes > 0);
                                    self.settings.duration_minutes = minutes;
                                    settings_changed = true;
                                    self.status = "Plan saved.".to_string();
                                }
                            });
                            ui.add_space(10.0);
                            egui::CollapsingHeader::new(RichText::new("Safety rules").size(13.0).strong().color(TEXT))
                                .default_open(false)
                                .show(ui, |ui| {
                                    if ui
                                        .checkbox(
                                            &mut self.settings.skip_refundable,
                                            "Skip low-playtime games (protects new purchases)",
                                        )
                                        .on_hover_text("Skips games under 2 hours of playtime when a Web API key is set")
                                        .changed()
                                    {
                                        settings_changed = true;
                                    }
                                    if ui
                                        .checkbox(
                                            &mut self.settings.skip_unknown_drops,
                                            "Cards: skip games with unknown drops",
                                        )
                                        .changed()
                                    {
                                        settings_changed = true;
                                    }
                                    ui.label(
                                        RichText::new(
                                            "Whitelisted games are always kept unless blacklisted. Manage lists in Settings.",
                                        )
                                        .size(11.0)
                                        .color(MUTED),
                                    );
                                });
                        });
                        ui.add_space(14.0);

                        card(ui, |ui| {
                            ui.horizontal(|ui| {
                                section_label(ui, "GAMES WITH CARD DROPS");
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("Clear selection").clicked() {
                                        clear_selection = true;
                                    }
                                    if !quick.is_empty()
                                        && ui
                                            .button("Pick games with drops")
                                            .on_hover_text("Select every game that has card drops left")
                                            .clicked()
                                    {
                                        select_all_drops = true;
                                    }
                                });
                            });
                            ui.add_space(4.0);
                            if quick.is_empty() {
                                if loading {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(RichText::new("Loading your games...").size(12.0).color(MUTED));
                                    });
                                } else {
                                    ui.label(
                                        RichText::new("No games loaded yet. Press Refresh at the top right.")
                                            .size(12.0)
                                            .color(MUTED),
                                    );
                                }
                            } else {
                                for row in quick.iter_mut().take(10) {
                                    let is_preview = self.preview == Some(row.app_id);
                                    let bg = if is_preview { CARD_HOVER } else { CARD };
                                    egui::Frame::none()
                                        .fill(bg)
                                        .rounding(Rounding::same(8.0))
                                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                let mut selected = row.selected;
                                                if ui.checkbox(&mut selected, "").changed() {
                                                    row.selected = selected;
                                                    toggles.push((row.app_id, selected));
                                                }
                                                let name = ui.add(
                                                    egui::Label::new(
                                                        RichText::new(truncate(&row.name, 44))
                                                            .size(13.0)
                                                            .color(TEXT),
                                                    )
                                                    .sense(egui::Sense::click()),
                                                );
                                                if name.clicked() {
                                                    preview_clicked = Some(row.app_id);
                                                }
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    let (label, color) = match row.drops {
                                                        Some(0) => ("0 drops".to_string(), DANGER),
                                                        Some(left) => (format!("{left} drops left"), ACCENT),
                                                        None => ("drops unknown".to_string(), MUTED),
                                                    };
                                                    ui.label(RichText::new(label).size(11.0).color(color));
                                                });
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                                if quick.len() > 10 {
                                    ui.label(
                                        RichText::new(format!(
                                            "Showing 10 of {}. Open Your games to see all.",
                                            quick.len()
                                        ))
                                        .size(11.0)
                                        .color(MUTED),
                                    );
                                }
                            }
                        });
                    });
            });

        if mode != self.mode {
            self.mode = mode;
            self.settings.mode = match mode {
                IdleMode::Cards => "cards".to_string(),
                IdleMode::Playtime => "playtime".to_string(),
            };
            settings_changed = true;
        }
        for (app_id, selected) in toggles {
            if let Some(entry) = self
                .games
                .iter_mut()
                .find(|entry| entry.game.app_id == app_id)
            {
                entry.selected = selected;
                if selected {
                    self.preview = Some(app_id);
                }
            }
        }
        if select_all_drops {
            for entry in &mut self.games {
                if entry.game.remaining_drops.is_some_and(|left| left > 0)
                    && !self.settings.blacklist.contains(&entry.game.app_id)
                {
                    entry.selected = true;
                }
            }
            self.status = "Selected every game with card drops left.".to_string();
        }
        if clear_selection {
            for entry in &mut self.games {
                entry.selected = false;
            }
            self.status = "Selection cleared.".to_string();
        }
        if let Some(app_id) = preview_clicked {
            self.preview = Some(app_id);
            self.page = Page::Games;
        }
        if settings_changed {
            self.save_settings();
        }
        if start {
            self.start_idle();
        }
        if stop {
            self.stop_idle();
        }
        if go_settings {
            self.page = Page::Settings;
        }
        if go_games {
            self.page = Page::Games;
        }
    }

    fn draw_games(&mut self, ctx: &egui::Context) {
        self.ensure_visible_art(ctx);
        let selected_count = self.games.iter().filter(|entry| entry.selected).count();
        let idle_running = self.idle_running;
        let loading = self.loading;
        let mut filter_clicked: Option<Filter> = None;
        let mut preview_clicked: Option<u32> = None;
        let mut selection_changed: Option<(u32, bool)> = None;
        let mut whitelist_clicked: Option<u32> = None;
        let mut blacklist_clicked: Option<u32> = None;
        let mut refresh_clicked = false;
        let mut start = false;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(22.0, 12.0)),
            )
            .show(ctx, |ui| {
                if loading {
                    ui.add_space(80.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                        ui.add_space(10.0);
                        ui.label(RichText::new("Reading your Steam library...").color(MUTED));
                    });
                    return;
                }
                if self.games.is_empty() {
                    ui.add_space(80.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("No games loaded yet")
                                .size(22.0)
                                .strong()
                                .color(TEXT),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Press Refresh to read your library and card drops.")
                                .color(MUTED),
                        );
                        ui.add_space(8.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Refresh").color(Color32::from_rgb(8, 20, 20)),
                                )
                                .fill(ACCENT)
                                .rounding(Rounding::same(8.0)),
                            )
                            .clicked()
                        {
                            refresh_clicked = true;
                        }
                    });
                    return;
                }

                self.draw_hero(ui, &mut whitelist_clicked, &mut blacklist_clicked);
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text("Search games...")
                            .desired_width(220.0),
                    );
                    ui.add_space(6.0);
                    for (filter, label) in [
                        (Filter::All, "All"),
                        (Filter::WithDrops, "Has drops"),
                        (Filter::NeedsAttention, "Warnings"),
                        (Filter::Whitelisted, "Whitelisted"),
                        (Filter::Selected, "Selected"),
                    ] {
                        let active = self.filter == filter;
                        if ui
                            .add(
                                egui::Button::new(RichText::new(label).color(if active {
                                    Color32::from_rgb(8, 20, 20)
                                } else {
                                    TEXT
                                }))
                                .fill(if active { ACCENT } else { CARD })
                                .rounding(Rounding::same(8.0)),
                            )
                            .clicked()
                        {
                            filter_clicked = Some(filter);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                selected_count > 0 && !idle_running,
                                egui::Button::new(
                                    RichText::new("Start idling")
                                        .strong()
                                        .color(Color32::from_rgb(8, 20, 20)),
                                )
                                .fill(ACCENT)
                                .rounding(Rounding::same(8.0)),
                            )
                            .clicked()
                        {
                            start = true;
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Clear").color(MUTED))
                                    .fill(Color32::TRANSPARENT),
                            )
                            .clicked()
                        {
                            for entry in &mut self.games {
                                entry.selected = false;
                            }
                        }
                        ui.label(
                            RichText::new(format!("{selected_count} selected"))
                                .size(12.0)
                                .color(MUTED),
                        );
                    });
                });
                if let Some(filter) = filter_clicked {
                    self.filter = filter;
                }
                ui.add_space(10.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        let mut shown = 0usize;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(12.0, 12.0);
                            for entry in &mut self.games {
                                if !self.filter.matches(entry, &self.settings, &self.search) {
                                    continue;
                                }
                                shown += 1;
                                let is_preview = self.preview == Some(entry.game.app_id);
                                let frame = egui::Frame::none()
                                    .fill(if is_preview { CARD_HOVER } else { CARD })
                                    .rounding(Rounding::same(12.0))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .stroke(if is_preview {
                                        Stroke::new(1.5_f32, ACCENT)
                                    } else {
                                        Stroke::new(1.0_f32, BORDER)
                                    });
                                frame.show(ui, |ui| {
                                    ui.set_width(156.0);
                                    let (rect, response) = ui.allocate_exact_size(
                                        Vec2::new(156.0, 200.0),
                                        egui::Sense::click(),
                                    );
                                    let rounding = Rounding::same(8.0);
                                    let painter = ui.painter_at(rect);
                                    if let Some(tex) = &entry.cover_tex {
                                        paint_cover(&painter, rect, tex, rounding);
                                    } else {
                                        let tint = placeholder_color(entry.game.app_id);
                                        painter.rect_filled(rect, rounding, tint);
                                        let label = entry
                                            .game
                                            .name
                                            .chars()
                                            .take(2)
                                            .collect::<String>()
                                            .to_uppercase();
                                        painter.text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            label,
                                            FontId::proportional(42.0),
                                            Color32::from_white_alpha(190),
                                        );
                                    }
                                    painter.rect_stroke(
                                        rect,
                                        rounding,
                                        Stroke::new(1.0_f32, Color32::from_black_alpha(80)),
                                    );
                                    let badge_text = match entry.game.remaining_drops {
                                        Some(0) => "0 drops".to_string(),
                                        Some(left) => format!("{left} drops left"),
                                        None => "drops ?".to_string(),
                                    };
                                    let badge_color = match entry.game.remaining_drops {
                                        Some(0) => DANGER,
                                        Some(_) => ACCENT,
                                        None => MUTED,
                                    };
                                    let badge_rect = Rect::from_min_size(
                                        rect.right_top() + Vec2::new(-88.0, 8.0),
                                        Vec2::new(80.0, 20.0),
                                    );
                                    painter.rect_filled(
                                        badge_rect,
                                        Rounding::same(6.0),
                                        Color32::from_black_alpha(190),
                                    );
                                    painter.text(
                                        badge_rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        badge_text,
                                        FontId::proportional(11.0),
                                        badge_color,
                                    );
                                    let check_rect = Rect::from_min_size(
                                        rect.left_top() + Vec2::new(6.0, 6.0),
                                        Vec2::new(24.0, 24.0),
                                    );
                                    let mut selected = entry.selected;
                                    let check = ui.put(
                                        check_rect,
                                        egui::Checkbox::without_text(&mut selected),
                                    );
                                    if check.changed() {
                                        selection_changed = Some((entry.game.app_id, selected));
                                    }
                                    if response.clicked() {
                                        preview_clicked = Some(entry.game.app_id);
                                    }
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(truncate(&entry.game.name, 22))
                                            .size(13.0)
                                            .strong()
                                            .color(TEXT),
                                    );
                                    ui.horizontal(|ui| {
                                        let playtime = entry
                                            .game
                                            .playtime_minutes
                                            .map(format_playtime)
                                            .unwrap_or_else(|| "playtime ?".to_string());
                                        ui.label(RichText::new(playtime).size(11.0).color(MUTED));
                                        if entry.game.refund_risk() {
                                            ui.label(
                                                RichText::new(format!(
                                                    "under {}h",
                                                    REFUND_PLAYTIME_MINUTES / 60
                                                ))
                                                .size(11.0)
                                                .color(WARN),
                                            );
                                        }
                                        if self.settings.whitelist.contains(&entry.game.app_id) {
                                            ui.label(
                                                RichText::new("whitelisted")
                                                    .size(11.0)
                                                    .color(ACCENT),
                                            );
                                        }
                                        if self.settings.blacklist.contains(&entry.game.app_id) {
                                            ui.label(
                                                RichText::new("blocked").size(11.0).color(DANGER),
                                            );
                                        }
                                    });
                                });
                            }
                        });
                        if shown == 0 {
                            ui.add_space(40.0);
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("No games match this filter.").color(MUTED));
                            });
                        }
                    });
            });
        if let Some((app_id, selected)) = selection_changed {
            if let Some(entry) = self
                .games
                .iter_mut()
                .find(|entry| entry.game.app_id == app_id)
            {
                entry.selected = selected;
            }
            if selected {
                self.preview = Some(app_id);
            }
        }
        if let Some(app_id) = preview_clicked {
            self.preview = Some(app_id);
        }
        if let Some(app_id) = whitelist_clicked {
            self.toggle_whitelist(app_id);
        }
        if let Some(app_id) = blacklist_clicked {
            self.toggle_blacklist(app_id);
        }
        if refresh_clicked {
            self.refresh(ctx);
        }
        if start {
            self.start_idle();
        }
    }

    fn draw_hero(
        &mut self,
        ui: &mut egui::Ui,
        whitelist_clicked: &mut Option<u32>,
        blacklist_clicked: &mut Option<u32>,
    ) {
        let Some(app_id) = self.preview else {
            return;
        };
        let Some(entry) = self.games.iter().find(|entry| entry.game.app_id == app_id) else {
            return;
        };
        let game = entry.game.clone();
        let hero_tex = entry.hero_tex.clone();
        let width = ui.available_width().max(320.0);
        let height = 190.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, Rounding::same(16.0), CARD);
        if let Some(tex) = &hero_tex {
            let image_size = tex.size_vec2();
            let uv = cover_uv(image_size, Vec2::new(width, height));
            painter.image(tex.id(), rect, uv, Color32::from_white_alpha(255));
        } else {
            let tint = placeholder_color(game.app_id);
            painter.rect_filled(rect, Rounding::same(16.0), tint);
        }
        let mut y = rect.top();
        let steps = 24;
        let step_height = height / steps as f32;
        for _ in 0..steps {
            let alpha = 30u8.saturating_add((150.0 * (1.0 - (y - rect.top()) / height)) as u8);
            painter.rect_filled(
                Rect::from_min_size(egui::pos2(rect.left(), y), Vec2::new(width, step_height)),
                0.0,
                Color32::from_rgba_unmultiplied(8, 12, 22, alpha),
            );
            y += step_height;
        }
        painter.rect_stroke(
            rect,
            Rounding::same(16.0),
            Stroke::new(1.0_f32, Color32::from_rgb(45, 58, 86)),
        );
        let left = rect.left() + 22.0;
        painter.text(
            egui::pos2(left, rect.top() + 28.0),
            egui::Align2::LEFT_TOP,
            "PREVIEW",
            FontId::proportional(11.0),
            ACCENT,
        );
        painter.text(
            egui::pos2(left, rect.top() + 48.0),
            egui::Align2::LEFT_TOP,
            truncate(&game.name, 48),
            FontId::proportional(28.0),
            TEXT,
        );
        painter.text(
            egui::pos2(left, rect.top() + 92.0),
            egui::Align2::LEFT_TOP,
            hero_facts(&game),
            FontId::proportional(13.0),
            MUTED,
        );
        let button_area = Rect::from_min_size(
            egui::pos2(left, rect.bottom() - 44.0),
            Vec2::new(540.0, 30.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(button_area)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let whitelisted = self.settings.whitelist.contains(&app_id);
        if child
            .add(
                egui::Button::new(
                    RichText::new(if whitelisted {
                        "Remove from whitelist"
                    } else {
                        "Whitelist (force keep)"
                    })
                    .size(12.0)
                    .color(if whitelisted {
                        Color32::from_rgb(8, 20, 20)
                    } else {
                        TEXT
                    }),
                )
                .fill(if whitelisted {
                    ACCENT
                } else {
                    Color32::from_black_alpha(170)
                })
                .rounding(Rounding::same(8.0)),
            )
            .clicked()
        {
            *whitelist_clicked = Some(app_id);
        }
        let blacklisted = self.settings.blacklist.contains(&app_id);
        if child
            .add(
                egui::Button::new(
                    RichText::new(if blacklisted {
                        "Unblock"
                    } else {
                        "Blacklist (never idle)"
                    })
                    .size(12.0)
                    .color(if blacklisted {
                        Color32::from_rgb(30, 10, 10)
                    } else {
                        TEXT
                    }),
                )
                .fill(if blacklisted {
                    DANGER
                } else {
                    Color32::from_black_alpha(170)
                })
                .rounding(Rounding::same(8.0)),
            )
            .clicked()
        {
            *blacklist_clicked = Some(app_id);
        }
        if game.remaining_drops == Some(0) {
            child.label(
                RichText::new("No card drops left for this game.")
                    .size(12.0)
                    .color(DANGER),
            );
        }
    }

    fn draw_login(&mut self, ctx: &egui::Context) {
        let mut unlock = false;
        let mut begin_qr = false;
        let mut cancel = false;
        let mut save_pending = false;
        let mut local_login: Option<usize> = None;
        let mut rescan_local = false;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(24.0)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(36.0);
                    ui.label(
                        RichText::new("Welcome to Steamhurst")
                            .size(34.0)
                            .strong()
                            .color(ACCENT),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("A calm, cross-platform Steam card farmer.")
                            .size(15.0)
                            .color(MUTED),
                    );
                    ui.add_space(18.0);
                    egui::Frame::none()
                        .fill(PANEL)
                        .rounding(Rounding::same(16.0))
                        .inner_margin(egui::Margin::same(20.0))
                        .show(ui, |ui| {
                            ui.set_max_width(500.0);
                            if self.pending_session.is_some() {
                                ui.label(RichText::new("Save your Steam login").size(18.0).strong().color(TEXT));
                                ui.add_space(6.0);
                                ui.label(RichText::new(&self.save_notice).size(12.0).color(WARN));
                                ui.add_space(8.0);
                                                let first = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_passphrase)
                                        .password(true)
                                        .hint_text("New vault passphrase (at least 8 characters)")
                                        .desired_width(320.0),
                                );
                                ui.add_space(6.0);
                                let repeat = ui.add(
                                    egui::TextEdit::singleline(&mut self.new_passphrase_repeat)
                                        .password(true)
                                        .hint_text("Repeat passphrase")
                                        .desired_width(320.0),
                                );
                                if self.focus_vault_field {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                                    first.request_focus();
                                    self.focus_vault_field = false;
                                } else if first.lost_focus()
                                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                                {
                                    repeat.request_focus();
                                }
                                let repeat_enter = repeat.lost_focus()
                                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                                ui.add_space(10.0);
                                if repeat_enter
                                    || ui
                                    .add(
                                        egui::Button::new(RichText::new("Save login").color(Color32::from_rgb(8, 20, 20)))
                                            .fill(ACCENT)
                                            .rounding(Rounding::same(8.0)),
                                    )
                                    .clicked()
                                {
                                    save_pending = true;
                                }
                            } else if self.needs_passphrase {
                                ui.label(RichText::new("Unlock saved login").size(18.0).strong().color(TEXT));
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Your session is stored in an encrypted vault file. Enter its passphrase.")
                                        .size(13.0)
                                        .color(MUTED),
                                );
                                ui.add_space(10.0);
                                let field = ui.add(
                                    egui::TextEdit::singleline(&mut self.passphrase)
                                        .password(true)
                                        .hint_text("Vault passphrase")
                                        .desired_width(320.0),
                                );
                                if self.focus_vault_field {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                                    field.request_focus();
                                    self.focus_vault_field = false;
                                }
                                let enter = field.lost_focus()
                                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                                if enter
                                    || ui
                                        .add(
                                            egui::Button::new(RichText::new("Unlock").color(Color32::from_rgb(8, 20, 20)))
                                                .fill(ACCENT)
                                                .rounding(Rounding::same(8.0)),
                                        )
                                        .clicked()
                                {
                                    unlock = true;
                                }
                            } else if self.qr_rx.is_some() || self.qr_url.is_some() {
                                ui.label(RichText::new("Sign in with Steam").size(18.0).strong().color(TEXT));
                                ui.add_space(6.0);
                                ui.label(RichText::new(&self.qr_status).size(13.0).color(MUTED));
                                ui.add_space(8.0);
                                if let Some(url) = &self.qr_url {
                                    ui.vertical_centered(|ui| {
                                        draw_qr(ui, url, 240.0);
                                    });
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::Label::new(RichText::new(url).size(10.0).color(MUTED))
                                            .selectable(true),
                                    );
                                    ui.label(
                                        RichText::new("In the Steam mobile app: Steam Guard > Sign in with QR code.")
                                            .size(11.0)
                                            .color(MUTED),
                                    );
                                } else {
                                    ui.add_space(20.0);
                                    ui.spinner();
                                    ui.add_space(20.0);
                                }
                                ui.add_space(10.0);
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new("Cancel").color(TEXT))
                                            .fill(CARD)
                                            .rounding(Rounding::same(8.0)),
                                    )
                                    .clicked()
                                {
                                    cancel = true;
                                }
                            } else {
                                let have_local = cfg!(any(windows, target_os = "linux")) && !self.local_accounts.is_empty();
                                if cfg!(any(windows, target_os = "linux")) {
                                    ui.label(RichText::new("Use Steam on this PC").size(18.0).strong().color(TEXT));
                                    ui.add_space(6.0);
                                    if self.local_accounts.is_empty() {
                                        ui.label(
                                            RichText::new("No Steam account found on this PC. Open the Steam client and sign in, then press Check Steam again. Or use the QR code below.")
                                                .size(13.0)
                                                .color(MUTED),
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new("No QR code needed. Pick the Steam account signed in on this PC.")
                                                .size(13.0)
                                                .color(MUTED),
                                        );
                                        ui.add_space(10.0);
                                        let running = steam_local::steam_running();
                                        for (index, account) in self.local_accounts.iter().enumerate() {
                                            ui.horizontal(|ui| {
                                                let label = format!(
                                                    "  Continue as {} ({})  ",
                                                    account.persona_name, account.account_name
                                                );
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(label)
                                                                .size(14.0)
                                                                .strong()
                                                                .color(Color32::from_rgb(8, 20, 20)),
                                                        )
                                                        .fill(ACCENT)
                                                        .rounding(Rounding::same(8.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    local_login = Some(index);
                                                }
                                                if account.active {
                                                    let tag = if running { "In use now" } else { "Last used" };
                                                    ui.label(RichText::new(tag).size(11.0).color(MUTED));
                                                }
                                            });
                                        }
                                    }
                                    ui.add_space(8.0);
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("Check Steam again").size(12.0).color(TEXT))
                                                .fill(CARD)
                                                .rounding(Rounding::same(8.0)),
                                        )
                                        .clicked()
                                    {
                                        rescan_local = true;
                                    }
                                    ui.add_space(14.0);
                                    ui.separator();
                                    ui.add_space(10.0);
                                    ui.label(RichText::new("Or sign in with a QR code").size(14.0).strong().color(TEXT));
                                } else {
                                    ui.label(RichText::new("Sign in with Steam").size(18.0).strong().color(TEXT));
                                }
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("Use the Steam mobile app to scan a QR code. Your Steam password is never typed here and never saved.")
                                        .size(13.0)
                                        .color(MUTED),
                                );
                                ui.add_space(12.0);
                                let qr_button = if have_local {
                                    egui::Button::new(RichText::new("  Show QR code  ").size(14.0).color(TEXT))
                                        .fill(CARD)
                                        .rounding(Rounding::same(8.0))
                                } else {
                                    egui::Button::new(
                                        RichText::new("  Show QR code  ")
                                            .size(15.0)
                                            .strong()
                                            .color(Color32::from_rgb(8, 20, 20)),
                                    )
                                    .fill(ACCENT)
                                    .rounding(Rounding::same(8.0))
                                };
                                if ui.add(qr_button).clicked() {
                                    begin_qr = true;
                                }
                                if !self.login_notice.is_empty() {
                                    ui.add_space(10.0);
                                    ui.label(RichText::new(&self.login_notice).size(12.0).color(WARN));
                                }
                                if !self.qr_status.is_empty() {
                                    ui.add_space(8.0);
                                    ui.label(RichText::new(&self.qr_status).size(12.0).color(WARN));
                                }
                            }
                        });
                    if !self.status.is_empty() {
                        ui.add_space(12.0);
                        ui.label(RichText::new(&self.status).size(12.0).color(MUTED));
                    }
                });
            });
        if unlock {
            self.unlock_vault();
            if self.session.is_some() {
                self.refresh(ctx);
            }
        }
        if begin_qr {
            self.begin_qr_login(ctx);
        }
        if cancel {
            self.cancel_login();
        }
        if save_pending {
            self.save_pending_session(ctx);
        }
        if rescan_local {
            self.local_accounts = if cfg!(any(windows, target_os = "linux")) {
                steam_local::accounts()
            } else {
                Vec::new()
            };
            self.login_notice = if self.local_accounts.is_empty() {
                "No Steam account found. Open Steam, sign in with 'Remember my password', then press Check Steam again."
                    .to_string()
            } else {
                String::new()
            };
        }
        if let Some(index) = local_login {
            if let Some(account) = self.local_accounts.get(index).cloned() {
                match steam_local::login_account(&account) {
                    Ok(session) => {
                        self.login_notice.clear();
                        self.qr_status.clear();
                        self.accept_session(session, ctx);
                    }
                    Err(error) => self.login_notice = error.to_string(),
                }
            }
        }
    }

    fn draw_settings_page(&mut self, ctx: &egui::Context) {
        let mut save_key = false;
        let mut clear_key = false;
        let mut sign_out = false;
        let mut refresh = false;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG)
                    .inner_margin(egui::Margin::symmetric(22.0, 12.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width(780.0);

                            card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                section_label(ui, "STEAM ACCOUNT");
                                ui.add_space(4.0);
                                if let Some(session) = &self.session {
                                    ui.label(
                                        RichText::new(format!(
                                            "Signed in as {} ({})",
                                            session.account_name, session.steam_id
                                        ))
                                        .size(14.0)
                                        .color(TEXT),
                                    );
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("Refresh library").color(TEXT))
                                                .fill(CARD_HOVER)
                                                .rounding(Rounding::same(8.0)),
                                        )
                                        .clicked()
                                    {
                                        refresh = true;
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("Sign out").color(TEXT))
                                                .fill(Color32::from_rgb(90, 42, 42))
                                                .rounding(Rounding::same(8.0)),
                                        )
                                        .on_hover_text("Remove the saved Steam login from this computer")
                                        .clicked()
                                    {
                                        sign_out = true;
                                    }
                                });
                            });
                            ui.add_space(12.0);

                            card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                section_label(ui, "STEAM WEB API KEY (OPTIONAL)");
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "A free key from steamcommunity.com/dev/apikey adds remaining card drops and playtime. The game list after a local sign-in does not need a key on Windows: Steamhurst asks the running Steam client for your games. The key is saved in the OS keyring, never in a file.",
                                    )
                                    .size(12.0)
                                    .color(MUTED),
                                );
                                ui.add_space(6.0);
                                let status_text = match drops::api_key_status() {
                                    drops::ApiKeyStatus::Environment => {
                                        format!("Key found in {}.", drops::API_KEY_ENV)
                                    }
                                    drops::ApiKeyStatus::Keyring => {
                                        "Key saved in the OS keyring.".to_string()
                                    }
                                    drops::ApiKeyStatus::Missing => {
                                        "No key set. Card drops and playtime are unknown. On Windows, the game list still loads from the signed-in Steam client.".to_string()
                                    }
                                };
                                ui.label(
                                    RichText::new(status_text)
                                        .size(12.0)
                                        .color(if self.api_key_present { ACCENT } else { WARN }),
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.api_key_input)
                                            .password(true)
                                            .hint_text("Paste Steam Web API key")
                                            .desired_width(300.0),
                                    );
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new("Save & refresh").color(Color32::from_rgb(8, 20, 20)))
                                                .fill(ACCENT)
                                                .rounding(Rounding::same(8.0)),
                                        )
                                        .clicked()
                                    {
                                        save_key = true;
                                    }
                                    if ui
                                        .add(egui::Button::new(RichText::new("Remove").color(TEXT)).fill(CARD_HOVER))
                                        .clicked()
                                    {
                                        clear_key = true;
                                    }
                                });
                                if !self.api_key_notice.is_empty() {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(&self.api_key_notice).size(12.0).color(WARN));
                                }
                            });
                            ui.add_space(12.0);

                            card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                section_label(ui, "SAFETY LISTS");
                                ui.add_space(4.0);
                                ui.label(RichText::new("Whitelist (always keep, unless blacklisted)").size(12.0).color(MUTED));
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.whitelist_text)
                                            .hint_text("App IDs, for example 440, 570")
                                            .desired_width(f32::INFINITY),
                                    )
                                    .changed()
                                {
                                    self.settings.whitelist = parse_ids(&self.whitelist_text);
                                    self.save_settings();
                                }
                                ui.add_space(8.0);
                                ui.label(RichText::new("Blacklist (never idle)").size(12.0).color(MUTED));
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.blacklist_text)
                                            .hint_text("App IDs, for example 730")
                                            .desired_width(f32::INFINITY),
                                    )
                                    .changed()
                                {
                                    self.settings.blacklist = parse_ids(&self.blacklist_text);
                                    self.save_settings();
                                }
                            });
                            ui.add_space(12.0);

                            card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                section_label(ui, "STEAM ARTWORK");
                                ui.add_space(4.0);
                                if self.art_store.roots().is_empty() {
                                    ui.label(
                                        RichText::new(
                                            "No Steam folder found. Set STEAMHURST_STEAM_DIR to your Steam folder to import wallpapers from its library cache.",
                                        )
                                        .size(12.0)
                                        .color(WARN),
                                    );
                                } else {
                                    for root in self.art_store.roots().iter().take(4) {
                                        ui.label(RichText::new(root.display().to_string()).size(11.0).color(MUTED));
                                    }
                                }
                            });
                            ui.add_space(12.0);

                            card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                section_label(ui, "ABOUT");
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!("Steamhurst {}", env!("CARGO_PKG_VERSION")))
                                        .size(13.0)
                                        .strong()
                                        .color(TEXT),
                                );
                                ui.label(
                                    RichText::new(format!("Data folder: {}", self.data_dir.display()))
                                        .size(11.0)
                                        .color(MUTED),
                                );
                                ui.label(
                                    RichText::new(
                                        "Steamhurst is an independent project. It is not made by Valve. Automated idling can conflict with Steam's rules. Use it only with your own account.",
                                    )
                                    .size(11.0)
                                    .color(MUTED),
                                );
                            });
                        });
                    });
            });
        if save_key {
            let key = self.api_key_input.trim().to_string();
            match drops::save_api_key(&key) {
                Ok(()) => {
                    self.api_key_present = true;
                    self.api_key_input.clear();
                    self.api_key_notice = "Key saved. Refreshing drop counts...".to_string();
                    self.refresh(ctx);
                }
                Err(error) => self.api_key_notice = error.to_string(),
            }
        }
        if clear_key {
            match drops::clear_api_key() {
                Ok(removed) => {
                    self.api_key_present = drops::api_key_status() != drops::ApiKeyStatus::Missing;
                    self.api_key_notice = if removed {
                        "Key removed from the OS keyring.".to_string()
                    } else {
                        "No key was stored in the keyring.".to_string()
                    };
                }
                Err(error) => self.api_key_notice = error.to_string(),
            }
        }
        if refresh {
            self.refresh(ctx);
        }
        if sign_out {
            match VaultStore::new(self.data_dir.clone()).clear() {
                Ok(()) => {
                    self.session = None;
                    self.games.clear();
                    self.preview = None;
                    self.warnings.clear();
                    self.needs_passphrase = false;
                    self.pending_session = None;
                    self.cancel_login();
                    self.local_accounts = if cfg!(any(windows, target_os = "linux")) {
                        steam_local::accounts()
                    } else {
                        Vec::new()
                    };
                    self.page = Page::Home;
                    self.login_notice = if cfg!(any(windows, target_os = "linux")) {
                        "Signed out. Use your Steam account on this PC, or sign in with the Steam mobile app."
                            .to_string()
                    } else {
                        "Signed out. Sign in below with the Steam mobile app.".to_string()
                    };
                    self.status = "Signed out.".to_string();
                }
                Err(error) => self.status = format!("Could not sign out: {error}"),
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_login(ctx);
        self.poll_messages();
        if self.auto_refresh {
            if self.session.is_some() && !self.loading {
                self.auto_refresh = false;
                self.refresh(ctx);
            } else if self.session.is_none() {
                self.auto_refresh = false;
            }
        }
        self.poll_idle(ctx);
        if self.session.is_none() {
            self.draw_login(ctx);
            return;
        }
        self.draw_nav(ctx);
        self.draw_header(ctx);
        self.draw_status_bar(ctx);
        match self.page {
            Page::Home => self.draw_home(ctx),
            Page::Games => self.draw_games(ctx),
            Page::Settings => self.draw_settings_page(ctx),
        }
    }
}

impl Filter {
    fn matches(&self, entry: &GameEntry, settings: &Settings, search: &str) -> bool {
        let query = search.trim().to_lowercase();
        if !query.is_empty()
            && !entry.game.name.to_lowercase().contains(&query)
            && !entry.game.app_id.to_string().contains(&query)
        {
            return false;
        }
        match self {
            Self::All => true,
            Self::WithDrops => entry.game.remaining_drops.is_some_and(|left| left > 0),
            Self::NeedsAttention => {
                entry.game.refund_risk()
                    || entry.game.remaining_drops == Some(0)
                    || settings.blacklist.contains(&entry.game.app_id)
                    || !policy::select_apps(
                        std::slice::from_ref(&entry.game),
                        IdleMode::Cards,
                        settings,
                    )
                    .selected
                    .contains(&entry.game.app_id)
            }
            Self::Whitelisted => settings.whitelist.contains(&entry.game.app_id),
            Self::Selected => entry.selected,
        }
    }
}

async fn load_data(
    session: &Session,
    api_key: Option<&str>,
) -> Result<(String, String, Vec<Game>, Vec<String>)> {
    let report = steam::fetch_library(session).await?;
    let steam_id = report.steam_id.clone();
    let mut warnings = Vec::new();
    let web = match api_key {
        Some(key) if !steam_id.trim().is_empty() => {
            let (data, web_warnings) = drops::fetch_web_data(key, &steam_id).await;
            warnings.extend(web_warnings);
            data
        }
        Some(_) => {
            warnings.push(
                "The saved session has no Steam ID. Sign in again for drop counts.".to_string(),
            );
            drops::WebData::default()
        }
        None => {
            warnings.push(
                "No Steam Web API key: card drops and playtime are unknown. Add a key in Settings for drop counts, playtime and the refund guard."
                    .to_string(),
            );
            drops::WebData::default()
        }
    };
    let games: Vec<Game> = report
        .games
        .into_iter()
        .map(|item| {
            let mut game = Game::steam(item.app_id, item.name);
            game.remaining_drops = web.drops_remaining.get(&item.app_id).copied();
            game.playtime_minutes = web.playtime_minutes.get(&item.app_id).copied();
            game
        })
        .collect();
    Ok((report.account_name, steam_id, games, warnings))
}

fn apply_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(12, 18, 30);
    visuals.faint_bg_color = CARD;
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.inactive.bg_fill = CARD;
    visuals.widgets.inactive.weak_bg_fill = CARD;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.hovered.bg_fill = CARD_HOVER;
    visuals.widgets.hovered.weak_bg_fill = CARD_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.bg_fill = ACCENT_DARK;
    visuals.widgets.active.weak_bg_fill = ACCENT_DARK;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    visuals.selection.bg_fill = ACCENT_DARK;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.window_rounding = Rounding::same(12.0);
    visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(45, 58, 86));
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.interact_size.y = 26.0;
    ctx.set_style(style);
}

fn card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(PANEL)
        .rounding(Rounding::same(14.0))
        .stroke(Stroke::new(1.0_f32, BORDER))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn stat_card(ui: &mut egui::Ui, value: &str, label: &str, color: Color32) {
    egui::Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::symmetric(16.0, 12.0))
        .show(ui, |ui| {
            ui.set_min_width(168.0);
            ui.label(RichText::new(value).size(26.0).strong().color(color));
            ui.label(RichText::new(label).size(12.0).color(MUTED));
        });
}

fn choice_card(ui: &mut egui::Ui, width: f32, selected: bool, title: &str, detail: &str) -> bool {
    let fill = if selected { ACCENT_DARK } else { CARD };
    let stroke = if selected {
        Stroke::new(1.5_f32, ACCENT)
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let inner = egui::Frame::none()
        .fill(fill)
        .rounding(Rounding::same(12.0))
        .stroke(stroke)
        .inner_margin(egui::Margin::same(14.0))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.set_min_height(78.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(15.0).strong().color(if selected {
                    ACCENT
                } else {
                    TEXT
                }));
                ui.add_space(4.0);
                ui.label(RichText::new(detail).size(12.0).color(MUTED));
            });
        });
    let click = ui.interact(
        inner.response.rect,
        ui.id().with(title),
        egui::Sense::click(),
    );
    if click.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    click.clicked()
}

fn row_status(ui: &mut egui::Ui, done: bool, text: &str) {
    ui.horizontal(|ui| {
        let (label, color) = if done {
            ("OK", ACCENT)
        } else {
            ("To do", WARN)
        };
        pill(ui, label, color);
        ui.label(RichText::new(text).size(13.0).color(TEXT));
    });
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).strong().color(ACCENT));
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            28,
        ))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(12.0).color(color));
        });
}

fn draw_qr(ui: &mut egui::Ui, url: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, Rounding::same(8.0), Color32::WHITE);
    let Ok(code) = qrcode::QrCode::new(url.as_bytes()) else {
        return;
    };
    let width = code.width();
    if width == 0 {
        return;
    }
    let colors = code.to_colors();
    let margin = size * 0.05;
    let cell = (size - margin * 2.0) / width as f32;
    for (index, color) in colors.iter().enumerate() {
        if *color == qrcode::Color::Dark {
            let x = index % width;
            let y = index / width;
            let min = egui::pos2(
                rect.left() + margin + x as f32 * cell,
                rect.top() + margin + y as f32 * cell,
            );
            painter.rect_filled(
                Rect::from_min_size(min, Vec2::splat(cell + 0.5)),
                0.0,
                Color32::BLACK,
            );
        }
    }
}

fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {secs:02}s")
    } else {
        format!("{secs}s")
    }
}

fn format_playtime(minutes: u32) -> String {
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{:.1} h", minutes as f32 / 60.0)
    }
}

fn join_ids(ids: &[u32]) -> String {
    ids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_ids(text: &str) -> Vec<u32> {
    let mut ids: Vec<u32> = text
        .split([',', ' ', ';', '\n'])
        .filter_map(|part| part.trim().parse::<u32>().ok())
        .filter(|id| *id != 0)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut short: String = text
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>()
        .trim_end()
        .to_string();
    short.push('…');
    short
}

fn hero_facts(game: &Game) -> String {
    let drops = match game.remaining_drops {
        Some(0) => "no card drops left".to_string(),
        Some(left) => format!("{left} card drop(s) remaining"),
        None => "card drops unknown".to_string(),
    };
    let playtime = game
        .playtime_minutes
        .map(|minutes| format!("{} played", format_playtime(minutes)))
        .unwrap_or_else(|| "playtime unknown".to_string());
    let mut text = format!("App {}  ·  {drops}  ·  {playtime}", game.app_id);
    if game.refund_risk() {
        text.push_str("  ·  refund risk (under 2 h)");
    }
    text
}

fn placeholder_color(app_id: u32) -> Color32 {
    let hash = app_id.wrapping_mul(2_654_435_761);
    let r = 30 + (hash & 0x3f) as u8;
    let g = 38 + ((hash >> 6) & 0x3f) as u8;
    let b = 56 + ((hash >> 12) & 0x4f) as u8;
    Color32::from_rgb(r, g, b)
}

fn cover_uv(image_size: Vec2, target: Vec2) -> Rect {
    if image_size.x <= 0.0 || image_size.y <= 0.0 {
        return Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    let image_aspect = image_size.x / image_size.y;
    let target_aspect = target.x / target.y;
    if image_aspect > target_aspect {
        let width = target_aspect / image_aspect;
        let start = (1.0 - width) / 2.0;
        Rect::from_min_max(egui::pos2(start, 0.0), egui::pos2(start + width, 1.0))
    } else {
        let height = image_aspect / target_aspect;
        let start = (1.0 - height) / 2.0;
        Rect::from_min_max(egui::pos2(0.0, start), egui::pos2(1.0, start + height))
    }
}

fn paint_cover(
    painter: &egui::Painter,
    rect: Rect,
    texture: &egui::TextureHandle,
    _rounding: Rounding,
) {
    let uv = cover_uv(texture.size_vec2(), rect.size());
    painter.image(texture.id(), rect, uv, Color32::WHITE);
}

fn load_texture(
    ctx: &egui::Context,
    app_id: u32,
    kind: &str,
    path: &Path,
    max_width: u32,
    max_height: u32,
) -> Option<egui::TextureHandle> {
    let bytes = fs::read(path).ok()?;
    let image = image::load_from_memory(&bytes).ok()?;
    let image = image.thumbnail(max_width, max_height).to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    if size[0] == 0 || size[1] == 0 {
        return None;
    }
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture(
        format!("{app_id}-{kind}"),
        color_image,
        egui::TextureOptions::LINEAR,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_id_lists_and_formats_helpers() {
        assert_eq!(parse_ids("440, 570 440; x 0"), vec![440, 570]);
        assert_eq!(parse_ids(""), Vec::<u32>::new());
        assert_eq!(join_ids(&[440, 570]), "440, 570");
        assert_eq!(format_playtime(45), "45 min");
        assert_eq!(format_playtime(90), "1.5 h");
        assert_eq!(format_playtime(95), "1.6 h");
        assert_eq!(truncate("short", 10), "short");
        assert_eq!(truncate("a long game name", 8), "a long…");
    }

    #[test]
    fn cover_crop_stays_inside_texture() {
        let uv = cover_uv(Vec2::new(1920.0, 620.0), Vec2::new(800.0, 190.0));
        assert!(uv.min.x >= 0.0 && uv.max.x <= 1.0);
        assert!(uv.min.y >= 0.0 && uv.max.y <= 1.0);
        let uv = cover_uv(Vec2::new(600.0, 900.0), Vec2::new(156.0, 200.0));
        assert!(uv.min.x >= 0.0 && uv.max.x <= 1.0);
        assert!(uv.min.y >= 0.0 && uv.max.y <= 1.0);
    }

    #[test]
    fn filter_matches_search_and_policy() {
        let settings = Settings {
            blacklist: vec![9],
            ..Settings::default()
        };
        let make = |app_id: u32, drops: Option<u32>, playtime: Option<u32>, selected: bool| {
            let mut game = Game::steam(app_id, format!("Game {app_id}"));
            game.remaining_drops = drops;
            game.playtime_minutes = playtime;
            GameEntry {
                game,
                selected,
                art_checked: true,
                art: None,
                hero_tex: None,
                cover_tex: None,
            }
        };
        let with_drops = make(1, Some(2), Some(500), true);
        assert!(Filter::All.matches(&with_drops, &settings, ""));
        assert!(Filter::WithDrops.matches(&with_drops, &settings, "game 1"));
        assert!(!Filter::WithDrops.matches(&with_drops, &settings, "other"));
        assert!(Filter::Selected.matches(&with_drops, &settings, ""));
        let refund = make(2, Some(2), Some(30), false);
        assert!(Filter::NeedsAttention.matches(&refund, &settings, ""));
        let blocked = make(9, Some(2), Some(500), false);
        assert!(Filter::NeedsAttention.matches(&blocked, &settings, ""));
    }
}
