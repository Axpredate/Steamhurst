use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::Shell;
use steamhurst::achievements;
use steamhurst::config::{Settings, SettingsStore};
use steamhurst::drops::{self, DropSource, WebData};
use steamhurst::idle::{self, IdleMode, IdlePlan, IdleStore};
use steamhurst::model::{ClientKind, Game};
use steamhurst::steam::{
    AccountStatus, AchievementListReport, AchievementPreview, IdleReport, LibraryReport,
};
use steamhurst::vault::{Backend, VaultStore};
use steamhurst::{artwork, doctor, paths, policy, redact, steam, steam_local, VERSION};
use steamhurst::{Result, SteamhurstError};
use zeroize::Zeroizing;

/// Steamhurst: a small cross-platform Steam library idler for PC and Linux ARM64 devices.
#[derive(Debug, Parser)]
#[command(name = "steamhurst", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Check local folders and platform support. Never contacts Steam.
    Doctor {
        /// Print the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Sign in to Steam and save a refresh token. Uses a QR code by default.
    Login {
        /// Use account name and password instead of a QR code.
        #[arg(long)]
        password: bool,
        /// Steam account name for password login.
        #[arg(long)]
        account: Option<String>,
        /// Do not use the OS keyring. Use an encrypted vault file with a passphrase.
        #[arg(long)]
        no_keyring: bool,
        /// Use the Steam account signed in on this PC (Windows only). No QR code needed.
        #[arg(long)]
        local: bool,
    },
    /// Check the saved Steam login with a live connection.
    Status {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List games owned by the signed-in Steam account.
    Library {
        /// Print the list as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Remove the saved Steam session from this computer.
    Logout {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Idle games for trading cards or playtime.
    Idle {
        #[command(subcommand)]
        command: IdleCommands,
    },
    /// List achievements and unlock chosen ones after confirmation.
    Achievements {
        #[command(subcommand)]
        command: AchievementCommands,
    },
    /// Open the desktop app with game art extracted from Steam.
    #[command(alias = "ui")]
    Gui,
    /// Show remaining card drops for owned games. Needs a Steam Web API key.
    Drops {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Extract Steam game art (hero wallpaper, cover and logo) from the local Steam cache.
    Artwork {
        /// Steam app ID.
        app_id: u32,
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Manage the optional Steam Web API key used for card drop counts.
    ApiKey {
        #[command(subcommand)]
        command: ApiKeyCommands,
    },
    /// Generate shell completions to standard output.
    Completions {
        /// Target shell: bash, elvish, fish, powershell or zsh.
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Debug, Subcommand)]
enum ApiKeyCommands {
    /// Read a Steam Web API key without echo and save it in the OS keyring.
    Set,
    /// Show where the key comes from without printing it.
    Status {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Remove the key from the OS keyring.
    Clear {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
enum IdleCommands {
    /// Start idling in the foreground. Stop with `idle stop` or Ctrl+C.
    Start {
        /// Steam app ID to idle. Repeat for more games.
        #[arg(long = "app", required = true, value_name = "APP_ID")]
        apps: Vec<u32>,
        /// Idling mode: cards (one game at a time) or playtime (all together).
        #[arg(long, default_value = "cards", value_parser = ["cards", "playtime"])]
        mode: String,
        /// Stop after this many minutes. Unlimited when omitted.
        #[arg(long)]
        duration_minutes: Option<u64>,
        /// Base minutes per game in cards mode (default 30, with random gaps).
        #[arg(long)]
        rotate_minutes: Option<u64>,
        /// The apps are already chosen: skip the refund, drop and whitelist filter.
        #[arg(long)]
        explicit: bool,
        /// In cards mode, also skip games whose drop count is unknown.
        #[arg(long)]
        strict_drops: bool,
        /// Print the final result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show saved idle state. Does not contact Steam.
    Status {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Ask a running idle session to stop cleanly.
    Stop {
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show recent local idle history.
    History {
        /// Maximum number of records to show.
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Print the records as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Subcommand)]
enum AchievementCommands {
    /// List achievements and lock state for one owned game.
    List {
        /// Steam app ID.
        app_id: u32,
        /// Print the list as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Preview and unlock named achievements after explicit confirmation.
    Unlock {
        /// Steam app ID.
        app_id: u32,
        /// Achievement API name. Repeat for each achievement.
        #[arg(long = "id", required = true, value_name = "API_NAME")]
        ids: Vec<String>,
        /// Confirm without typing the confirmation phrase.
        #[arg(long)]
        yes: bool,
        /// Achievements per Steam request (1-10).
        #[arg(long, default_value_t = 5)]
        batch_size: usize,
        /// Print the preview on stderr and the result as JSON on stdout.
        #[arg(long)]
        json: bool,
    },
}

fn print_doctor(report: &doctor::DoctorReport, json: bool) -> ExitCode {
    if json {
        match serde_json::to_string_pretty(report) {
            Ok(text) => println!("{text}"),
            Err(error) => {
                eprintln!("Could not build doctor JSON: {error}");
                return ExitCode::from(2);
            }
        }
    } else {
        println!("Steamhurst {} ({})", report.version, report.target);
        for check in &report.checks {
            let mark = if check.ok { "ok" } else { "FAIL" };
            println!("[{mark}] {}: {}", check.name, redact::redact(&check.detail));
        }
        println!("Data folder: {}", report.data_dir);
        println!("Config folder: {}", report.config_dir);
    }
    if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}

fn prompt_passphrase(prompt: &str) -> Result<Zeroizing<String>> {
    let passphrase =
        Zeroizing::new(rpassword::prompt_password(prompt).map_err(|error| {
            SteamhurstError::Vault(format!("could not read passphrase: {error}"))
        })?);
    Ok(passphrase)
}

fn save_session(
    store: &VaultStore,
    session: &steamhurst::session::Session,
    no_keyring: bool,
) -> Result<()> {
    if !no_keyring && store.save_keyring(session)? {
        println!("Token saved in the OS keyring.");
        return Ok(());
    }
    if !no_keyring {
        println!("OS keyring is not available. Using an encrypted vault file.");
    }
    let passphrase = loop {
        let first = prompt_passphrase("New vault passphrase (at least 8 characters): ")?;
        if first.chars().count() < 8 {
            eprintln!("Passphrase must have at least 8 characters.");
            continue;
        }
        let second = prompt_passphrase("Repeat vault passphrase: ")?;
        if *first != *second {
            eprintln!("Passphrases do not match.");
            continue;
        }
        break first;
    };
    store.save_encrypted(session, &passphrase)?;
    println!(
        "Token saved in encrypted vault: {}",
        store.vault_path().display()
    );
    Ok(())
}

fn load_session(store: &VaultStore) -> Result<steamhurst::session::Session> {
    if std::env::var_os(steamhurst::session::SESSION_STDIN_ENV).is_some_and(|value| value == "1") {
        let mut text = Zeroizing::new(String::new());
        io::stdin().read_to_string(&mut text).map_err(|error| {
            SteamhurstError::Vault(format!(
                "could not read the session from the desktop window: {error}"
            ))
        })?;
        let session: steamhurst::session::Session = serde_json::from_str(&text).map_err(|_| {
            SteamhurstError::Vault("the desktop window sent an invalid session".to_string())
        })?;
        session.validate()?;
        return Ok(session);
    }
    match store.backend() {
        None => Err(SteamhurstError::NotLoggedIn),
        Some(Backend::Keyring) => store.load_keyring(),
        Some(Backend::EncryptedFile) => {
            let passphrase = prompt_passphrase("Vault passphrase: ")?;
            store.load_encrypted(&passphrase)
        }
    }
}

fn print_status(status: &AccountStatus, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(status)?);
    } else {
        println!("Logged in as {}", status.account_name);
        println!("Steam ID: {}", status.steam_id);
    }
    Ok(())
}

fn print_library(report: &LibraryReport, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(report)?);
    } else {
        println!(
            "{} games for {} ({})",
            report.count, report.account_name, report.steam_id
        );
        for game in &report.games {
            println!("{}\t{}", game.app_id, redact::redact(&game.name));
        }
    }
    Ok(())
}

fn print_idle_report(report: &IdleReport, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(report)?);
    } else {
        println!(
            "Idle {}: {} app(s), {} seconds ({}).",
            report.status.as_str(),
            report.apps.len(),
            report.seconds,
            report.reason
        );
    }
    Ok(())
}

fn print_achievement_list(report: &AchievementListReport, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(report)?);
    } else {
        println!(
            "{} achievements for {} ({} unlocked)",
            report.total,
            achievements::game_label(report.app_id, report.game_name.as_deref()),
            report.unlocked
        );
        for item in &report.achievements {
            let mark = if item.achieved { "x" } else { " " };
            let display = item
                .name
                .as_deref()
                .map(|name| format!(" - {}", redact::redact(name)))
                .unwrap_or_default();
            println!("[{mark}] {}{}", item.api_name, display);
        }
    }
    Ok(())
}

fn print_achievement_preview(preview: &AchievementPreview, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "Preview: no achievement has changed yet.")?;
    writeln!(
        out,
        "Game: {}",
        achievements::game_label(preview.app_id, preview.game_name.as_deref())
    )?;
    writeln!(out, "Achievements to unlock ({}):", preview.selected.len())?;
    for item in &preview.selected {
        let display = item
            .name
            .as_deref()
            .map(|name| format!(" - {}", redact::redact(name)))
            .unwrap_or_default();
        writeln!(out, "  {}{}", item.api_name, display)?;
        if let Some(description) = &item.description {
            writeln!(out, "    {}", redact::redact(description))?;
        }
    }
    Ok(())
}

fn prompt_confirmation(prompt: &str) -> Result<String> {
    eprint!("{prompt}");
    io::stderr().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

async fn run(command: Commands) -> Result<ExitCode> {
    match command {
        Commands::Doctor { json } => Ok(print_doctor(&doctor::run(), json)),
        Commands::Completions { shell } => {
            let mut command = Cli::command();
            clap_complete::generate(shell, &mut command, "steamhurst", &mut io::stdout());
            Ok(ExitCode::SUCCESS)
        }
        Commands::Login {
            password,
            account,
            no_keyring,
            local,
        } => {
            let session = if local {
                steam_local::login()?
            } else if password {
                steam::login_with_password(account.as_deref()).await?
            } else {
                steam::login_with_qr().await?
            };
            let store = VaultStore::new(paths::data_dir());
            save_session(&store, &session, no_keyring)?;
            if session.steam_id.is_empty() {
                println!("Logged in as {}.", session.account_name);
            } else {
                println!(
                    "Logged in as {} ({}).",
                    session.account_name, session.steam_id
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Status { json } => {
            let store = VaultStore::new(paths::data_dir());
            let session = load_session(&store)?;
            let status = steam::verify_session(&session).await?;
            print_status(&status, json)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Library { json } => {
            let store = VaultStore::new(paths::data_dir());
            let session = load_session(&store)?;
            let report = steam::fetch_library(&session).await?;
            print_library(&report, json)?;
            Ok(ExitCode::SUCCESS)
        }
        Commands::Logout { json } => {
            let store = VaultStore::new(paths::data_dir());
            let had_session = store.backend().is_some();
            store.clear()?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "logged_out": true,
                        "had_session": had_session
                    }))?
                );
            } else if had_session {
                println!("Saved Steam session removed.");
            } else {
                println!("No saved Steam session.");
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Idle { command } => match command {
            IdleCommands::Start {
                apps,
                mode,
                duration_minutes,
                rotate_minutes,
                explicit,
                strict_drops,
                json,
            } => {
                let mode = IdleMode::parse(&mode).map_err(SteamhurstError::Idle)?;
                let settings_store = SettingsStore::new(paths::config_dir());
                let mut settings = match settings_store.load() {
                    Ok(settings) => settings,
                    Err(error) => {
                        eprintln!("Warning: {error}. Using defaults.");
                        Settings::default()
                    }
                };
                if let Some(minutes) = rotate_minutes {
                    settings.rotate_minutes = minutes.max(1);
                }
                if strict_drops {
                    settings.skip_unknown_drops = true;
                }
                let rotate_base_secs =
                    settings.rotate_minutes.checked_mul(60).ok_or_else(|| {
                        SteamhurstError::Idle("rotation interval is too large".to_string())
                    })?;
                let total_minutes = duration_minutes.or(settings.duration_minutes);
                let duration_secs = match total_minutes {
                    Some(minutes) => Some(minutes.checked_mul(60).ok_or_else(|| {
                        SteamhurstError::Idle("duration is too large".to_string())
                    })?),
                    None => None,
                };
                let initial_plan = IdlePlan::new(mode, apps, rotate_base_secs, duration_secs)
                    .map_err(SteamhurstError::Idle)?;
                let store = IdleStore::new(paths::data_dir());
                let now = idle::unix_now();
                if let Some(state) = store.load_state()? {
                    if state.is_active(now) {
                        return Err(SteamhurstError::Idle(format!(
                            "an idle session is already running (PID {}); run `steamhurst idle stop` first",
                            state.pid
                        )));
                    }
                }
                let session = load_session(&VaultStore::new(paths::data_dir()))?;
                let api_key = drops::load_api_key();
                let mut drops_source: Option<DropSource> = None;
                let mut force_apps: Vec<u32> = Vec::new();
                let plan = if explicit {
                    initial_plan
                } else {
                    let (names, steam_id) = match steam::fetch_library(&session).await {
                        Ok(report) => (
                            report
                                .games
                                .into_iter()
                                .map(|game| (game.app_id, game.name))
                                .collect::<BTreeMap<u32, String>>(),
                            report.steam_id,
                        ),
                        Err(error) => {
                            eprintln!(
                                "Warning: could not read game names: {}",
                                redact::redact(&error.to_string())
                            );
                            (BTreeMap::new(), session.steam_id.clone())
                        }
                    };
                    let web = match &api_key {
                        Some(key) if !steam_id.trim().is_empty() => {
                            let (data, warnings) = drops::fetch_web_data(key, &steam_id).await;
                            for warning in warnings {
                                eprintln!("Warning: {}", redact::redact(&warning));
                            }
                            data
                        }
                        _ => {
                            eprintln!(
                                "Tip: run `steamhurst api-key set` to read card drops and playtime for the safety checks."
                            );
                            WebData::default()
                        }
                    };
                    let games: Vec<Game> = initial_plan
                        .apps
                        .iter()
                        .map(|app_id| Game {
                            client: ClientKind::Steam,
                            app_id: *app_id,
                            name: names
                                .get(app_id)
                                .cloned()
                                .unwrap_or_else(|| format!("App {app_id}")),
                            remaining_drops: web.drops_remaining.get(app_id).copied(),
                            playtime_minutes: web.playtime_minutes.get(app_id).copied(),
                        })
                        .collect();
                    let selection = policy::select_apps(&games, mode, &settings);
                    if !selection.skipped.is_empty() {
                        eprintln!("Skipped: {}", selection.skipped_summary());
                    }
                    if selection.selected.is_empty() {
                        return Err(SteamhurstError::Idle(format!(
                            "no games left after the safety checks: {}",
                            selection.skipped_summary()
                        )));
                    }
                    if mode == IdleMode::Cards {
                        if let (Some(key), true) = (api_key.clone(), !steam_id.trim().is_empty()) {
                            drops_source = Some(DropSource::new(key));
                            force_apps = settings.whitelist.clone();
                        }
                    }
                    IdlePlan::new(mode, selection.selected, rotate_base_secs, duration_secs)
                        .map_err(SteamhurstError::Idle)?
                };
                let report = steam::run_idle(
                    &session,
                    plan,
                    store,
                    idle::random_seed(),
                    drops_source,
                    force_apps,
                )
                .await?;
                print_idle_report(&report, json)?;
                Ok(ExitCode::SUCCESS)
            }
            IdleCommands::Status { json } => {
                let store = IdleStore::new(paths::data_dir());
                let state = store.load_state()?;
                let now = idle::unix_now();
                let active = state.as_ref().is_some_and(|item| item.is_active(now));
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "running": active,
                            "state": state
                        }))?
                    );
                } else if let Some(state) = state {
                    let status = if active {
                        "running"
                    } else if state.status == idle::RunStatus::Running {
                        "stale"
                    } else {
                        state.status.as_str()
                    };
                    println!("Idle status: {status}");
                    println!("PID: {}", state.pid);
                    println!("Mode: {}", state.mode.as_str());
                    println!(
                        "Apps: {}",
                        state
                            .apps
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                    let current = if state.current_apps.is_empty() {
                        "none".to_string()
                    } else {
                        state
                            .current_apps
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    println!("Current: {current}");
                    if !state.drops_remaining.is_empty() {
                        println!(
                            "Drops remaining: {}",
                            state
                                .drops_remaining
                                .iter()
                                .map(|item| format!("{}={}", item.app_id, item.remaining))
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                    println!(
                        "Started: {} ({} seconds ago)",
                        state.started_at,
                        now.saturating_sub(state.started_at)
                    );
                    if let Some(error) = &state.last_error {
                        println!("Last error: {}", redact::redact(error));
                    }
                } else {
                    println!("No idle session state found.");
                }
                Ok(ExitCode::SUCCESS)
            }
            IdleCommands::Stop { json } => {
                let store = IdleStore::new(paths::data_dir());
                let state = store.load_state()?;
                let now = idle::unix_now();
                let active = state.as_ref().is_some_and(|item| item.is_active(now));
                if active {
                    store.request_stop()?;
                }
                let pid = state.as_ref().map(|item| item.pid);
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "stop_requested": active,
                            "running": active,
                            "pid": pid
                        }))?
                    );
                } else if active {
                    println!(
                        "Stop requested for idle session (PID {}).",
                        pid.unwrap_or(0)
                    );
                } else {
                    println!("No idle session is running.");
                }
                Ok(ExitCode::SUCCESS)
            }
            IdleCommands::History { limit, json } => {
                let records = IdleStore::new(paths::data_dir()).read_history(limit)?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&records)?);
                } else if records.is_empty() {
                    println!("No idle history.");
                } else {
                    for record in &records {
                        println!(
                            "{}\t{}\t{}\t{}s\t{}",
                            record.app_id,
                            record.mode.as_str(),
                            record.started_at,
                            record.seconds,
                            redact::redact(&record.reason)
                        );
                    }
                }
                Ok(ExitCode::SUCCESS)
            }
        },
        Commands::Gui => {
            #[cfg(feature = "ui")]
            {
                steamhurst::ui::run().map_err(SteamhurstError::Message)?;
                Ok(ExitCode::SUCCESS)
            }
            #[cfg(not(feature = "ui"))]
            {
                Err(SteamhurstError::Message(
                    "This build has no desktop UI. Build with the default `ui` feature."
                        .to_string(),
                ))
            }
        }
        Commands::Drops { json } => {
            let key = drops::load_api_key().ok_or_else(|| {
                SteamhurstError::Message(
                    "Steam Web API key not set. Run `steamhurst api-key set` or set STEAMHURST_STEAM_API_KEY."
                        .to_string(),
                )
            })?;
            let session = load_session(&VaultStore::new(paths::data_dir()))?;
            let steam_id = if session.steam_id.trim().is_empty() {
                steam::verify_session(&session).await?.steam_id
            } else {
                session.steam_id.clone()
            };
            let badges = drops::fetch_badges(&key, &steam_id).await?;
            let owned = drops::fetch_owned_games(&key, &steam_id)
                .await
                .unwrap_or_default();
            let names: BTreeMap<u32, String> = owned
                .iter()
                .filter_map(|game| game.name.clone().map(|name| (game.app_id, name)))
                .collect();
            let playtime: BTreeMap<u32, u32> = owned
                .iter()
                .filter_map(|game| game.playtime_minutes.map(|minutes| (game.app_id, minutes)))
                .collect();
            let mut rows: Vec<serde_json::Value> = badges
                .iter()
                .map(|(app_id, remaining)| {
                    serde_json::json!({
                        "app_id": app_id,
                        "name": names.get(app_id),
                        "remaining_drops": remaining,
                        "playtime_minutes": playtime.get(app_id),
                    })
                })
                .collect();
            rows.sort_by(|left, right| {
                let left_key = (
                    left["remaining_drops"].as_u64().unwrap_or(0),
                    left["name"].as_str().unwrap_or("").to_lowercase(),
                );
                let right_key = (
                    right["remaining_drops"].as_u64().unwrap_or(0),
                    right["name"].as_str().unwrap_or("").to_lowercase(),
                );
                right_key.cmp(&left_key)
            });
            if json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else {
                let with_drops = rows
                    .iter()
                    .filter(|row| row["remaining_drops"].as_u64().unwrap_or(0) > 0)
                    .count();
                println!("{with_drops} game(s) with card drops remaining:");
                for row in &rows {
                    let app_id = row["app_id"].as_u64().unwrap_or(0);
                    let name = row["name"]
                        .as_str()
                        .map(redact::redact)
                        .unwrap_or_else(|| format!("App {app_id}"));
                    let remaining = row["remaining_drops"].as_u64().unwrap_or(0);
                    let minutes = row["playtime_minutes"]
                        .as_u64()
                        .map(|minutes| format!(", {} min played", minutes))
                        .unwrap_or_default();
                    println!("{app_id}\t{name}\t{remaining} drops{minutes}");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::Artwork { app_id, json } => {
            let store = artwork::ArtworkStore::detect(paths::data_dir());
            let extracted = store.extract(app_id)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "artwork": extracted,
                        "steam_roots": store.roots(),
                    }))?
                );
            } else if extracted.is_empty() {
                if store.roots().is_empty() {
                    println!(
                        "No Steam folder found. Set STEAMHURST_STEAM_DIR to your Steam folder."
                    );
                } else {
                    println!(
                        "No Steam art found for app {app_id}. Start Steam and open the game page once, then try again."
                    );
                }
            } else {
                println!("Steam art for app {app_id}:");
                if let Some(path) = &extracted.hero {
                    println!("  wallpaper: {}", path.display());
                }
                if let Some(path) = &extracted.cover {
                    println!("  cover: {}", path.display());
                }
                if let Some(path) = &extracted.logo {
                    println!("  logo: {}", path.display());
                }
                if let Some(source) = &extracted.source {
                    println!("  extracted from: {}", source.display());
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        Commands::ApiKey { command } => match command {
            ApiKeyCommands::Set => {
                let key = Zeroizing::new(
                    rpassword::prompt_password("Steam Web API key: ").map_err(|error| {
                        SteamhurstError::Message(format!("could not read the key: {error}"))
                    })?,
                );
                drops::save_api_key(key.trim())?;
                println!("Steam Web API key saved in the OS keyring.");
                Ok(ExitCode::SUCCESS)
            }
            ApiKeyCommands::Status { json } => {
                let status = drops::api_key_status();
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "status": status,
                            "environment_variable": drops::API_KEY_ENV,
                        }))?
                    );
                } else {
                    println!(
                        "Steam Web API key: {status:?} (environment variable {})",
                        drops::API_KEY_ENV
                    );
                }
                Ok(ExitCode::SUCCESS)
            }
            ApiKeyCommands::Clear { json } => {
                let removed = drops::clear_api_key()?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({"removed": removed}))?
                    );
                } else if removed {
                    println!("Steam Web API key removed from the OS keyring.");
                } else {
                    println!("No Steam Web API key was saved in the OS keyring.");
                }
                Ok(ExitCode::SUCCESS)
            }
        },
        Commands::Achievements { command } => match command {
            AchievementCommands::List { app_id, json } => {
                let session = load_session(&VaultStore::new(paths::data_dir()))?;
                let report = steam::list_achievements(&session, app_id).await?;
                print_achievement_list(&report, json)?;
                Ok(ExitCode::SUCCESS)
            }
            AchievementCommands::Unlock {
                app_id,
                ids,
                yes,
                batch_size,
                json,
            } => {
                achievements::ensure_unlock_allowed(app_id)
                    .map_err(SteamhurstError::Achievement)?;
                achievements::validate_batch_size(batch_size)
                    .map_err(SteamhurstError::Achievement)?;
                let session = load_session(&VaultStore::new(paths::data_dir()))?;
                let preview = steam::preview_achievements(&session, app_id, &ids).await?;
                if json {
                    let mut err = io::stderr();
                    print_achievement_preview(&preview, &mut err)?;
                    err.flush()?;
                } else {
                    let mut out = io::stdout();
                    print_achievement_preview(&preview, &mut out)?;
                    out.flush()?;
                }
                let confirmed = if yes {
                    true
                } else {
                    let phrase = achievements::confirmation_phrase(app_id, &preview.requested);
                    let answer = prompt_confirmation(&format!("Type `{phrase}` to confirm: "))?;
                    achievements::verify_confirmation(&answer, app_id, &preview.requested)
                };
                if !confirmed {
                    return Err(SteamhurstError::Achievement(
                        "confirmation did not match. No achievement was changed.".to_string(),
                    ));
                }
                let report =
                    steam::unlock_achievements(&session, app_id, &preview.requested, batch_size)
                        .await?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    let label = achievements::game_label(app_id, report.game_name.as_deref());
                    println!(
                        "Unlocked {} achievement(s) for {label} in {} batch(es):",
                        report.unlocked.len(),
                        report.batches
                    );
                    for name in &report.unlocked {
                        println!("  {name}");
                    }
                }
                Ok(ExitCode::SUCCESS)
            }
        },
    }
}

/// Returns true when double-clicked on Windows (the program owns its console alone).
/// The console is then detached and the desktop app starts instead of printing help.
#[cfg(all(windows, feature = "ui"))]
fn start_gui_from_explorer() -> bool {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut ids = [0u32; 4];
    let count = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
    if count != 1 {
        return false;
    }
    unsafe {
        FreeConsole();
    }
    true
}

#[cfg(not(all(windows, feature = "ui")))]
fn start_gui_from_explorer() -> bool {
    false
}

/// Returns true when started without a terminal inside a Linux desktop session (file manager
/// or launcher), where printing help would look like nothing happened.
#[cfg(all(target_os = "linux", feature = "ui"))]
fn start_gui_from_desktop() -> bool {
    use std::io::IsTerminal;
    let has_display = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    has_display && !io::stdin().is_terminal() && !io::stdout().is_terminal()
}

#[cfg(not(all(target_os = "linux", feature = "ui")))]
fn start_gui_from_desktop() -> bool {
    false
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut from_explorer = false;
    let command = match cli.command {
        Some(command) => command,
        None => {
            if start_gui_from_explorer() {
                from_explorer = true;
                Commands::Gui
            } else if start_gui_from_desktop() {
                Commands::Gui
            } else {
                let mut command = Cli::command();
                let _ = command.print_help();
                println!("\nSteamhurst {VERSION}");
                return ExitCode::SUCCESS;
            }
        }
    };
    match run(command).await {
        Ok(code) => code,
        Err(error) => {
            let message = redact::redact(&error.to_string());
            eprintln!("{message}");
            if from_explorer {
                show_error_box(&format!("Steamhurst could not start:\n\n{message}"));
            }
            ExitCode::from(1)
        }
    }
}

/// Shows a native error box. Used on Windows when the console was detached and the window
/// could not open, so the program does not close without a message.
#[cfg(all(windows, feature = "ui"))]
fn show_error_box(message: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let text: Vec<u16> = std::ffi::OsStr::new(message)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let title: Vec<u16> = std::ffi::OsStr::new("Steamhurst")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(all(windows, feature = "ui")))]
fn show_error_box(_message: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
