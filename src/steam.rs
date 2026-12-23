//! Steam login, session check and library loading.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, Write};
use std::process;
use std::time::{Duration, Instant};

use serde::Serialize;
use steam_auth::{
    CredentialsDetails, EAuthSessionGuardType, EAuthTokenPlatformType, LoginSession,
    LoginSessionOptions, PollResult, SessionError,
};
use steam_client::{
    AppInfoData, AppInfoRequest, AppsEvent, AuthEvent, ConnectionEvent, LicenseEntry, LogOnDetails,
    PackageInfoData, PackageInfoRequest, SteamClient, SteamEvent, SteamOptions,
};
use steam_enums::EMsg;
use zeroize::Zeroizing;

use crate::achievements::{
    self, Achievement, CMsgClientGetUserStats, CMsgClientGetUserStatsResponse,
    CMsgClientStoreUserStats2, CMsgClientStoreUserStatsResponse,
};
use crate::drops::DropSource;
use crate::error::{Result, SteamhurstError};
use crate::idle::{
    self, AppDrops, IdleEvent, IdleHistoryRecord, IdleMode, IdlePlan, IdleSchedule, IdleState,
    IdleStore, RunStatus,
};
use crate::library::{
    app_ids_from_package, collect_games, package_tokens_from_licenses, LibraryGame,
};
use crate::redact;
use crate::session::Session;
use crate::VERSION;

const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const LICENSE_TIMEOUT: Duration = Duration::from_secs(5);
const PICS_BATCH: usize = 100;
const PICS_TIMEOUT: Duration = Duration::from_secs(15);
const TOKEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Account details returned after a live Steam logon check.
#[derive(Debug, Clone, Serialize)]
pub struct AccountStatus {
    pub logged_in: bool,
    pub account_name: String,
    pub steam_id: String,
}

/// Owned game list for the signed-in account.
#[derive(Debug, Clone, Serialize)]
pub struct LibraryReport {
    pub account_name: String,
    pub steam_id: String,
    pub count: usize,
    pub games: Vec<LibraryGame>,
}

fn auth_session() -> Result<LoginSession> {
    let mut session = LoginSession::new(
        EAuthTokenPlatformType::KEAuthTokenPlatformTypeSteamClient,
        Some(LoginSessionOptions {
            user_agent: Some(format!("Steamhurst/{VERSION}")),
            machine_id: None,
            machine_friendly_name: Some("Steamhurst".to_string()),
        }),
    );
    session
        .set_login_timeout(LOGIN_TIMEOUT)
        .map_err(map_auth_error)?;
    Ok(session)
}

fn print_qr(url: &str) {
    match qrcode::QrCode::new(url.as_bytes()) {
        Ok(code) => {
            let rendered = code
                .render::<qrcode::render::unicode::Dense1x2>()
                .quiet_zone(true)
                .build();
            println!("{rendered}");
        }
        Err(_) => println!("Could not draw the QR code in this terminal."),
    }
    println!("QR login link: {url}");
    println!("Scan the QR code or open the link in the Steam mobile app.");
}

async fn wait_for_login(
    session: &mut LoginSession,
    mut on_remote: impl FnMut(),
) -> std::result::Result<PollResult, SteamhurstError> {
    let mut remote_seen = session.had_remote_interaction();
    loop {
        match session.poll().await {
            Ok(Some(result)) => return Ok(result),
            Ok(None) => {
                if session.had_remote_interaction() && !remote_seen {
                    remote_seen = true;
                    on_remote();
                }
                let seconds = session.poll_interval().clamp(2.0, 15.0);
                tokio::time::sleep(Duration::from_secs_f32(seconds)).await;
            }
            Err(error) => return Err(map_auth_error(error)),
        }
    }
}

fn finish_session(session: &LoginSession, result: PollResult) -> Result<Session> {
    let account_name = if result.account_name.trim().is_empty() {
        session
            .account_name()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("unknown")
            .to_string()
    } else {
        result.account_name.clone()
    };
    let steam_id = session
        .steam_id()
        .map(|id| id.steam_id64().to_string())
        .unwrap_or_default();
    Ok(Session::new(
        account_name,
        steam_id,
        result.refresh_token,
        result.new_guard_data,
    ))
}

/// Progress steps of a QR sign-in, for callers that draw their own screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QrLoginStage {
    /// The QR code link from Steam. Show it as a QR code or as a link.
    QrCode(String),
    /// The code was scanned. The user must approve in the Steam mobile app.
    Scanned,
}

/// Starts a QR login and reports progress to `on_stage`.
pub async fn login_with_qr_with(mut on_stage: impl FnMut(QrLoginStage)) -> Result<Session> {
    let mut session = auth_session()?;
    let start = session.start_with_qr().await.map_err(map_auth_error)?;
    let url = start.qr_challenge_url.ok_or_else(|| {
        SteamhurstError::Login("Steam did not return a QR login link.".to_string())
    })?;
    on_stage(QrLoginStage::QrCode(url));
    let result = wait_for_login(&mut session, || on_stage(QrLoginStage::Scanned)).await?;
    finish_session(&session, result)
}

/// Starts a QR login and waits for the Steam mobile app to approve it.
pub async fn login_with_qr() -> Result<Session> {
    login_with_qr_with(|stage| match stage {
        QrLoginStage::QrCode(url) => print_qr(&url),
        QrLoginStage::Scanned => {
            println!("QR code scanned. Approve the sign-in in the Steam mobile app.");
        }
    })
    .await
}

fn prompt_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let value = input.trim().to_string();
    if value.is_empty() {
        return Err(SteamhurstError::Login("Input cannot be empty.".to_string()));
    }
    Ok(value)
}

/// Password login with Steam Guard (email code, mobile code or mobile approval).
pub async fn login_with_password(account_name: Option<&str>) -> Result<Session> {
    let account = match account_name {
        Some(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => prompt_line("Steam account name: ")?,
    };
    let password = Zeroizing::new(
        rpassword::prompt_password("Steam password: ")
            .map_err(|error| SteamhurstError::Login(format!("could not read password: {error}")))?,
    );
    if password.is_empty() {
        return Err(SteamhurstError::Login(
            "Password cannot be empty.".to_string(),
        ));
    }

    let mut session = auth_session()?;
    let start = session
        .start_with_credentials(CredentialsDetails {
            account_name: account,
            password: password.to_string(),
            persistence: Some(steam_auth::ESessionPersistence::KESessionPersistencePersistent),
            steam_guard_machine_token: None,
            steam_guard_code: None,
        })
        .await
        .map_err(map_auth_error)?;

    if start.action_required {
        let actions = start.valid_actions.unwrap_or_default();
        let code_action = actions.iter().find(|action| {
            matches!(
                action.guard_type,
                EAuthSessionGuardType::KEAuthSessionGuardTypeEmailCode
                    | EAuthSessionGuardType::KEAuthSessionGuardTypeDeviceCode
            )
        });
        if let Some(action) = code_action {
            match action.guard_type {
                EAuthSessionGuardType::KEAuthSessionGuardTypeEmailCode => {
                    let detail = action.detail.as_deref().unwrap_or("check your email");
                    println!("Steam Guard code sent to email ({detail}).");
                }
                EAuthSessionGuardType::KEAuthSessionGuardTypeDeviceCode => {
                    println!("Enter the Steam Guard code from your mobile authenticator.");
                }
                _ => {}
            }
            let mut submitted = false;
            for attempt in 1..=3 {
                let code =
                    Zeroizing::new(rpassword::prompt_password("Steam Guard code: ").map_err(
                        |error| SteamhurstError::Login(format!("could not read code: {error}")),
                    )?);
                match session.submit_steam_guard_code(code.trim()).await {
                    Ok(()) => {
                        submitted = true;
                        break;
                    }
                    Err(error) if attempt < 3 => {
                        eprintln!(
                            "Steam Guard code was not accepted: {}",
                            redact::redact(&error.to_string())
                        );
                        println!("Try again.");
                    }
                    Err(error) => return Err(map_auth_error(error)),
                }
            }
            if !submitted {
                return Err(SteamhurstError::Login(
                    "Steam Guard code was not accepted.".to_string(),
                ));
            }
        } else if actions.iter().any(|action| {
            matches!(
                action.guard_type,
                EAuthSessionGuardType::KEAuthSessionGuardTypeDeviceConfirmation
                    | EAuthSessionGuardType::KEAuthSessionGuardTypeEmailConfirmation
            )
        }) {
            println!("Approve the sign-in in the Steam mobile app or your email.");
        } else {
            return Err(SteamhurstError::Login(
                "Steam requested a Steam Guard step that Steamhurst does not support.".to_string(),
            ));
        }
    }

    let result = wait_for_login(&mut session, || {
        println!("Sign-in approved. Finishing login...");
    })
    .await?;
    finish_session(&session, result)
}

fn map_auth_error(error: SessionError) -> SteamhurstError {
    let message = match error {
        SessionError::InvalidCredentials => {
            "Steam did not accept the account name or password.".to_string()
        }
        SessionError::InvalidSteamGuardCode | SessionError::InvalidTwoFactorCode => {
            "Steam did not accept the Steam Guard code.".to_string()
        }
        SessionError::RateLimited => {
            "Steam rate-limited this login. Wait a few minutes and try again.".to_string()
        }
        SessionError::Timeout => "Login timed out. Run the command again.".to_string(),
        SessionError::Canceled => "Login was canceled.".to_string(),
        other => format!("Steam login failed: {}", redact::redact(&other.to_string())),
    };
    SteamhurstError::Login(message)
}

fn map_steam_error(error: steam_client::SteamError) -> SteamhurstError {
    use steam_client::SteamError;
    let message = match error {
        SteamError::InvalidToken(_) => "Saved Steam token is not valid. Sign in again.".to_string(),
        SteamError::NotLoggedOn => "Steam connection is not logged in.".to_string(),
        SteamError::Timeout | SteamError::ResponseTimeout => {
            "Steam did not answer in time. Try again.".to_string()
        }
        other => format!(
            "Steam request failed: {}",
            redact::redact(&other.to_string())
        ),
    };
    SteamhurstError::Steam(message)
}

fn new_client() -> SteamClient {
    SteamClient::new(SteamOptions {
        machine_name: Some("Steamhurst".to_string()),
        renew_refresh_tokens: false,
        ..Default::default()
    })
}

async fn log_on_raw(
    session: &Session,
) -> std::result::Result<(SteamClient, steam_client::LogOnResponse), steam_client::SteamError> {
    let mut client = new_client();
    let response = client
        .log_on(LogOnDetails {
            refresh_token: Some(session.refresh_token.clone()),
            account_name: None,
            ..Default::default()
        })
        .await?;
    Ok((client, response))
}

async fn log_on(session: &Session) -> Result<(SteamClient, steam_client::LogOnResponse)> {
    session.validate()?;
    log_on_raw(session).await.map_err(map_steam_error)
}

/// Connects with the saved token and returns the live Steam account ID.
pub async fn verify_session(session: &Session) -> Result<AccountStatus> {
    let (mut client, response) = log_on(session).await?;
    let steam_id = response.steam_id.steam_id64().to_string();
    let _ = client.log_off().await;
    Ok(AccountStatus {
        logged_in: true,
        account_name: session.account_name.clone(),
        steam_id,
    })
}

async fn wait_for_licenses(client: &mut SteamClient) -> Result<Vec<LicenseEntry>> {
    let deadline = Instant::now() + LICENSE_TIMEOUT;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match client
            .poll_event_timeout(remaining.min(Duration::from_secs(3)))
            .await
            .map_err(map_steam_error)?
        {
            Some(SteamEvent::Apps(AppsEvent::LicenseList { licenses })) => return Ok(licenses),
            Some(SteamEvent::Connection(ConnectionEvent::Disconnected {
                will_reconnect: false,
                ..
            })) => {
                return Err(SteamhurstError::Steam(
                    "Steam closed the connection before sending licenses.".to_string(),
                ))
            }
            Some(_) => {}
            None => {}
        }
    }
    Err(SteamhurstError::Steam(
        "Steam did not send the game license list in time.".to_string(),
    ))
}

async fn collect_package_info(
    client: &mut SteamClient,
    packages: &[(u32, Option<u64>)],
) -> Result<Vec<PackageInfoData>> {
    let mut results: HashMap<u32, PackageInfoData> = HashMap::new();
    for batch in packages.chunks(PICS_BATCH) {
        let requests: Vec<PackageInfoRequest> = batch
            .iter()
            .map(|&(package_id, access_token)| PackageInfoRequest {
                package_id,
                access_token,
            })
            .collect();
        client
            .get_product_info_with_tokens(Vec::new(), requests)
            .await
            .map_err(map_steam_error)?;
        let batch_set: BTreeSet<u32> = batch.iter().map(|(id, _)| *id).collect();
        let mut covered: BTreeSet<u32> = BTreeSet::new();
        let mut any = false;
        let deadline = Instant::now() + PICS_TIMEOUT;
        while Instant::now() < deadline {
            let wait = if any {
                Duration::from_secs(3)
            } else {
                Duration::from_secs(5)
            };
            match client
                .poll_event_timeout(wait)
                .await
                .map_err(map_steam_error)?
            {
                Some(SteamEvent::Apps(AppsEvent::ProductInfoResponse {
                    packages,
                    unknown_packages,
                    ..
                })) => {
                    any = true;
                    for (package_id, info) in packages {
                        if batch_set.contains(&package_id) {
                            covered.insert(package_id);
                            results.insert(package_id, info);
                        }
                    }
                    for package_id in unknown_packages {
                        if batch_set.contains(&package_id) {
                            covered.insert(package_id);
                        }
                    }
                    if covered.len() == batch_set.len() {
                        break;
                    }
                }
                Some(SteamEvent::Connection(ConnectionEvent::Disconnected {
                    will_reconnect: false,
                    ..
                })) => {
                    return Err(SteamhurstError::Steam(
                        "Steam closed the connection while reading packages.".to_string(),
                    ))
                }
                Some(_) => {}
                None => {
                    if any {
                        break;
                    }
                }
            }
        }
        if !any {
            return Err(SteamhurstError::Steam(
                "Steam did not send package info in time.".to_string(),
            ));
        }
    }
    let mut packages: Vec<PackageInfoData> = results.into_values().collect();
    packages.sort_by_key(|package| package.package_id);
    Ok(packages)
}

async fn collect_app_info(
    client: &mut SteamClient,
    apps: &[(u32, Option<u64>)],
) -> Result<HashMap<u32, AppInfoData>> {
    let mut results: HashMap<u32, AppInfoData> = HashMap::new();
    for batch in apps.chunks(PICS_BATCH) {
        let requests: Vec<AppInfoRequest> = batch
            .iter()
            .map(|&(app_id, access_token)| AppInfoRequest {
                app_id,
                access_token,
            })
            .collect();
        client
            .get_product_info_with_tokens(requests, Vec::new())
            .await
            .map_err(map_steam_error)?;
        let batch_set: BTreeSet<u32> = batch.iter().map(|(id, _)| *id).collect();
        let mut covered: BTreeSet<u32> = BTreeSet::new();
        let mut any = false;
        let deadline = Instant::now() + PICS_TIMEOUT;
        while Instant::now() < deadline {
            let wait = if any {
                Duration::from_secs(3)
            } else {
                Duration::from_secs(5)
            };
            match client
                .poll_event_timeout(wait)
                .await
                .map_err(map_steam_error)?
            {
                Some(SteamEvent::Apps(AppsEvent::ProductInfoResponse {
                    apps,
                    unknown_apps,
                    ..
                })) => {
                    any = true;
                    for (app_id, info) in apps {
                        if batch_set.contains(&app_id) {
                            covered.insert(app_id);
                            results.insert(app_id, info);
                        }
                    }
                    for app_id in unknown_apps {
                        if batch_set.contains(&app_id) {
                            covered.insert(app_id);
                        }
                    }
                    if covered.len() == batch_set.len() {
                        break;
                    }
                }
                Some(SteamEvent::Connection(ConnectionEvent::Disconnected {
                    will_reconnect: false,
                    ..
                })) => {
                    return Err(SteamhurstError::Steam(
                        "Steam closed the connection while reading apps.".to_string(),
                    ))
                }
                Some(_) => {}
                None => {
                    if any {
                        break;
                    }
                }
            }
        }
        if !any {
            return Err(SteamhurstError::Steam(
                "Steam did not send app info in time.".to_string(),
            ));
        }
    }
    Ok(results)
}

/// Asks Steam for PICS access tokens for restricted apps or packages.
async fn request_access_tokens(
    client: &mut SteamClient,
    app_ids: &[u32],
    package_ids: &[u32],
) -> Result<(HashMap<u32, u64>, HashMap<u32, u64>)> {
    client
        .get_access_tokens(app_ids.to_vec(), package_ids.to_vec())
        .await
        .map_err(map_steam_error)?;
    let deadline = Instant::now() + TOKEN_TIMEOUT;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match client
            .poll_event_timeout(remaining.min(Duration::from_secs(3)))
            .await
            .map_err(map_steam_error)?
        {
            Some(SteamEvent::Apps(AppsEvent::AccessTokensResponse {
                app_tokens,
                package_tokens,
                ..
            })) => return Ok((app_tokens, package_tokens)),
            Some(SteamEvent::Connection(ConnectionEvent::Disconnected {
                will_reconnect: false,
                ..
            })) => {
                return Err(SteamhurstError::Steam(
                    "Steam closed the connection while reading access tokens.".to_string(),
                ))
            }
            _ => {}
        }
    }
    Err(SteamhurstError::Steam(
        "Steam did not send access tokens in time.".to_string(),
    ))
}

fn token_requests(ids: &[u32], tokens: &HashMap<u32, u64>) -> Vec<(u32, Option<u64>)> {
    ids.iter()
        .filter_map(|id| tokens.get(id).map(|token| (*id, Some(*token))))
        .collect()
}

/// Reads owned games from the license list and PICS product info.
async fn games_from_licenses(client: &mut SteamClient) -> Result<Vec<LibraryGame>> {
    let licenses = wait_for_licenses(client).await?;
    let requests = package_tokens_from_licenses(&licenses);
    let mut packages = collect_package_info(client, &requests).await?;

    let tokenless: Vec<u32> = packages
        .iter()
        .filter(|package| package.missing_token)
        .map(|package| package.package_id)
        .collect();
    if !tokenless.is_empty() {
        if let Ok((_, tokens)) = request_access_tokens(client, &[], &tokenless).await {
            let retry = token_requests(&tokenless, &tokens);
            if !retry.is_empty() {
                if let Ok(more) = collect_package_info(client, &retry).await {
                    for info in more {
                        packages.retain(|package| package.package_id != info.package_id);
                        packages.push(info);
                    }
                }
            }
        }
    }

    let mut app_ids = BTreeSet::new();
    for package in &packages {
        for app_id in app_ids_from_package(package) {
            app_ids.insert(app_id);
        }
    }
    let app_ids: Vec<u32> = app_ids.into_iter().collect();
    if app_ids.is_empty() {
        return Ok(Vec::new());
    }
    let requests: Vec<(u32, Option<u64>)> = app_ids.iter().map(|&id| (id, None)).collect();
    let mut apps = collect_app_info(client, &requests).await?;

    let tokenless: Vec<u32> = apps
        .values()
        .filter(|app| app.missing_token)
        .map(|app| app.app_id)
        .collect();
    if !tokenless.is_empty() {
        if let Ok((tokens, _)) = request_access_tokens(client, &tokenless, &[]).await {
            let retry = token_requests(&tokenless, &tokens);
            if !retry.is_empty() {
                if let Ok(more) = collect_app_info(client, &retry).await {
                    apps.extend(more);
                }
            }
        }
    }
    Ok(collect_games(&apps))
}

/// Reads owned games with the running Steam client on this PC (a keyless local helper).
///
/// The helper asks the Steam client which candidate app IDs are owned. PICS product info then
/// gives names and keeps only games. When PICS fails, the owned apps keep a plain `App <id>`
/// name.
async fn games_from_local_client(
    client: &mut SteamClient,
) -> std::result::Result<Vec<LibraryGame>, String> {
    let ids = crate::local_client::candidate_app_ids()?;
    let owned = tokio::task::spawn_blocking(move || crate::local_client::owned_app_ids(&ids))
        .await
        .map_err(|error| format!("Steam client helper task failed: {error}"))??;
    if owned.is_empty() {
        return Err(
            "The Steam client reports no owned games. Sign in to Steam, then try again."
                .to_string(),
        );
    }
    let requests: Vec<(u32, Option<u64>)> = owned.iter().map(|&id| (id, None)).collect();
    let mut apps = match collect_app_info(client, &requests).await {
        Ok(apps) => apps,
        Err(_) => return Ok(games_from_local_names(&owned)),
    };
    let tokenless: Vec<u32> = apps
        .values()
        .filter(|app| app.missing_token)
        .map(|app| app.app_id)
        .collect();
    if !tokenless.is_empty() {
        if let Ok((tokens, _)) = request_access_tokens(client, &tokenless, &[]).await {
            let retry = token_requests(&tokenless, &tokens);
            if !retry.is_empty() {
                if let Ok(more) = collect_app_info(client, &retry).await {
                    apps.extend(more);
                }
            }
        }
    }
    let games = collect_games(&apps);
    if games.is_empty() {
        return Ok(games_from_local_names(&owned));
    }
    Ok(games)
}

/// Fallback game list: owned app IDs with a plain name.
fn games_from_local_names(owned: &[u32]) -> Vec<LibraryGame> {
    let mut games: Vec<LibraryGame> = owned
        .iter()
        .map(|&app_id| LibraryGame {
            app_id,
            name: format!("App {app_id}"),
        })
        .collect();
    games.sort_by_key(|game| (game.name.to_lowercase(), game.app_id));
    games
}

fn games_from_owned(owned: Vec<crate::drops::OwnedGameInfo>) -> Vec<LibraryGame> {
    let mut games: Vec<LibraryGame> = owned
        .into_iter()
        .map(|game| LibraryGame {
            app_id: game.app_id,
            name: game.name.unwrap_or_else(|| format!("App {}", game.app_id)),
        })
        .collect();
    games.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then(left.app_id.cmp(&right.app_id))
    });
    games
}

/// Logs on and returns owned games sorted by name.
///
/// A local sign-in shares its token with the Steam client that runs on this PC. Steam does
/// not send the license list to that second connection in most cases. The game list is read
/// in this order, until one works:
/// 1. the Steam Web API key, when one is saved;
/// 2. the keyless local helper: asks the running Steam client which apps are owned (Windows);
/// 3. the license list and PICS product info (a QR or password sign-in gets the license list).
pub async fn fetch_library(session: &Session) -> Result<LibraryReport> {
    let (mut client, response) = log_on(session).await?;
    let steam_id = response.steam_id.steam_id64().to_string();

    let mut games: Vec<LibraryGame> = Vec::new();
    let mut api_error: Option<String> = None;
    if let Some(key) = crate::drops::load_api_key() {
        if !steam_id.is_empty() {
            match crate::drops::fetch_owned_games(key.as_str(), &steam_id).await {
                Ok(owned) if !owned.is_empty() => games = games_from_owned(owned),
                Ok(_) => {}
                Err(error) => api_error = Some(error.to_string()),
            }
        }
    }
    let mut local_error: Option<String> = None;
    if games.is_empty() && crate::local_client::available() {
        match games_from_local_client(&mut client).await {
            Ok(found) if !found.is_empty() => games = found,
            Ok(_) => {}
            Err(error) => local_error = Some(error),
        }
    }
    if games.is_empty() {
        if let Err(license_error) = games_from_licenses(&mut client).await {
            let _ = client.log_off().await;
            let mut details = vec![license_error.to_string()];
            if let Some(error) = local_error {
                details.push(format!("Local Steam client helper: {error}"));
            }
            if let Some(error) = api_error {
                details.push(error);
            }
            let message = format!(
                "Steamhurst could not read your games. Start the Steam client and sign in on this PC (Windows), or add your Steam Web API key in Settings. {}",
                details.join(" ")
            );
            return Err(SteamhurstError::Message(message));
        }
    }
    let _ = client.log_off().await;

    Ok(LibraryReport {
        account_name: session.account_name.clone(),
        steam_id,
        count: games.len(),
        games,
    })
}

/// Final result of an idle run.
#[derive(Debug, Clone, Serialize)]
pub struct IdleReport {
    pub status: RunStatus,
    pub mode: IdleMode,
    pub apps: Vec<u32>,
    pub started_at: u64,
    pub ended_at: u64,
    pub seconds: u64,
    pub reason: String,
}

enum IdleEnd {
    Stopped,
    Finished,
    /// Every remaining card app ran out of drops or was filtered out.
    Drained,
    Failed(String),
}

async fn wait_backoff(
    store: &IdleStore,
    schedule: &IdleSchedule,
    state: &mut IdleState,
    attempt: u32,
) -> bool {
    let delay = idle::reconnect_delay_secs(attempt);
    eprintln!("Steam connection lost. Retrying in {delay}s...");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(delay) {
        if store.stop_requested() || schedule.is_finished(idle::unix_now()) {
            return false;
        }
        state.updated_at = idle::unix_now();
        let _ = store.save_state(state);
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    !(store.stop_requested() || schedule.is_finished(idle::unix_now()))
}

fn record_idle_history(
    store: &IdleStore,
    app_id: u32,
    mode: IdleMode,
    started_at: u64,
    ended_at: u64,
    reason: &str,
) -> Result<()> {
    if ended_at <= started_at {
        return Ok(());
    }
    store.append_history(&IdleHistoryRecord {
        app_id,
        mode,
        started_at,
        ended_at,
        seconds: ended_at.saturating_sub(started_at),
        reason: reason.to_string(),
    })
}

/// Runs an idle session until duration, stop request, Ctrl+C or an unrecoverable error.
///
/// The playing status is always cleared and the client logs off before returning. In cards
/// mode with a `drops_source`, remaining drops are checked at each rotation, drained games
/// are removed, and the session ends cleanly when no app is left. Apps in `force_apps`
/// (the whitelist) are never removed by a drop check.
pub async fn run_idle(
    session: &Session,
    plan: IdlePlan,
    store: IdleStore,
    seed: u64,
    drops_source: Option<DropSource>,
    force_apps: Vec<u32>,
) -> Result<IdleReport> {
    session.validate()?;
    let started_at = idle::unix_now();
    let mut schedule = IdleSchedule::new(plan.clone(), started_at, seed);
    store.clear_stop()?;
    let mut state = IdleState {
        pid: process::id(),
        mode: plan.mode,
        apps: plan.apps.clone(),
        current_apps: schedule.playing(),
        started_at,
        updated_at: started_at,
        ends_at: schedule.ends_at(),
        status: RunStatus::Running,
        last_error: None,
        drops_remaining: Vec::new(),
    };
    store.save_state(&state)?;

    let mut end = IdleEnd::Stopped;
    let mut attempt = 0u32;
    let mut history_app: Option<u32> = None;
    let mut history_since = started_at;

    'outer: loop {
        if store.stop_requested() {
            end = IdleEnd::Stopped;
            break;
        }
        if schedule.is_finished(idle::unix_now()) {
            end = IdleEnd::Finished;
            break;
        }
        let (mut client, _logon) = match log_on_raw(session).await {
            Ok(pair) => pair,
            Err(error) => {
                if matches!(error, steam_client::SteamError::InvalidToken(_)) {
                    end = IdleEnd::Failed(redact::redact(&map_steam_error(error).to_string()));
                    break;
                }
                let message = redact::redact(&map_steam_error(error).to_string());
                state.last_error = Some(message);
                state.updated_at = idle::unix_now();
                let _ = store.save_state(&state);
                if !wait_backoff(&store, &schedule, &mut state, attempt).await {
                    end = if schedule.is_finished(idle::unix_now()) {
                        IdleEnd::Finished
                    } else {
                        IdleEnd::Stopped
                    };
                    break;
                }
                attempt = attempt.saturating_add(1);
                continue;
            }
        };

        let playing = schedule.playing();
        if let Err(error) = client.games_played(playing.clone()).await {
            let message = redact::redact(&map_steam_error(error).to_string());
            state.last_error = Some(message);
            state.updated_at = idle::unix_now();
            let _ = store.save_state(&state);
            let _ = client.log_off().await;
            if !wait_backoff(&store, &schedule, &mut state, attempt).await {
                end = if schedule.is_finished(idle::unix_now()) {
                    IdleEnd::Finished
                } else {
                    IdleEnd::Stopped
                };
                break;
            }
            attempt = attempt.saturating_add(1);
            continue;
        }
        attempt = 0;
        state.last_error = None;
        state.current_apps = playing.clone();
        state.updated_at = idle::unix_now();
        store.save_state(&state)?;
        if plan.mode == IdleMode::Cards {
            let app = schedule.current_app().unwrap_or(0);
            history_app = Some(app);
            history_since = idle::unix_now();
            let position = schedule
                .plan()
                .apps
                .iter()
                .position(|&item| item == app)
                .unwrap_or(0)
                + 1;
            eprintln!(
                "Idling {app} ({position}/{}) in card mode.",
                plan.apps.len()
            );
        } else {
            eprintln!(
                "Idling {} app(s) in playtime mode: {}",
                plan.apps.len(),
                schedule
                    .playing()
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }

        let mut last_saved = idle::unix_now();
        let connection_end: Option<String> = loop {
            if store.stop_requested() {
                end = IdleEnd::Stopped;
                break None;
            }
            let now = idle::unix_now();
            if plan.mode == IdleMode::Cards
                && schedule.cards_rotation_due(now)
                && !session.steam_id.trim().is_empty()
            {
                if let Some(source) = drops_source.as_ref() {
                    match source.fetch_badges(&session.steam_id).await {
                        Ok(map) => {
                            let active: Vec<u32> = schedule
                                .apps()
                                .iter()
                                .copied()
                                .filter(|app| {
                                    force_apps.contains(app)
                                        || map.get(app).copied().unwrap_or(1) > 0
                                })
                                .collect();
                            state.drops_remaining = schedule
                                .apps()
                                .iter()
                                .filter_map(|app| {
                                    map.get(app).map(|remaining| AppDrops {
                                        app_id: *app,
                                        remaining: *remaining,
                                    })
                                })
                                .collect();
                            if active.is_empty() {
                                end = IdleEnd::Drained;
                                break None;
                            }
                            if active != schedule.apps() {
                                let previous = schedule.current_app();
                                let next = schedule.replace_apps(now, active.clone());
                                if let (Some(previous), Some(next)) = (previous, next) {
                                    if previous != next {
                                        record_idle_history(
                                            &store,
                                            previous,
                                            plan.mode,
                                            history_since,
                                            now,
                                            "drops-refresh",
                                        )?;
                                        history_app = Some(next);
                                        history_since = now;
                                    }
                                    if let Err(error) = client.games_played(vec![next]).await {
                                        break Some(redact::redact(
                                            &map_steam_error(error).to_string(),
                                        ));
                                    }
                                    eprintln!("Now idling {next} in card mode (drops refreshed).");
                                }
                                state.apps = active;
                                state.current_apps = schedule.playing();
                                state.updated_at = now;
                                store.save_state(&state)?;
                            }
                        }
                        Err(error) => {
                            eprintln!(
                                "Could not refresh card drops: {}",
                                redact::redact(&error.to_string())
                            );
                        }
                    }
                }
            }
            let events = schedule.tick(now);
            let mut connection_error: Option<String> = None;
            for event in events {
                match event {
                    IdleEvent::Finished { .. } => {
                        end = IdleEnd::Finished;
                        break;
                    }
                    IdleEvent::Rotate { previous, next, at } => {
                        record_idle_history(
                            &store,
                            previous,
                            plan.mode,
                            history_since,
                            at,
                            "rotated",
                        )?;
                        history_app = Some(next);
                        history_since = at;
                        if let Err(error) = client.games_played(vec![next]).await {
                            connection_error =
                                Some(redact::redact(&map_steam_error(error).to_string()));
                            break;
                        }
                        state.current_apps = vec![next];
                        state.updated_at = at;
                        store.save_state(&state)?;
                        eprintln!("Now idling {next} in card mode.");
                    }
                    IdleEvent::Heartbeat { .. } => {
                        if let Err(error) = client.games_played(schedule.playing()).await {
                            connection_error =
                                Some(redact::redact(&map_steam_error(error).to_string()));
                            break;
                        }
                    }
                }
            }
            if matches!(
                end,
                IdleEnd::Finished | IdleEnd::Drained | IdleEnd::Failed(_)
            ) {
                break None;
            }
            if schedule.is_finished(now) {
                end = IdleEnd::Finished;
                break None;
            }
            if let Some(message) = connection_error {
                break Some(message);
            }
            if now >= last_saved.saturating_add(10) {
                state.current_apps = schedule.playing();
                state.updated_at = now;
                store.save_state(&state)?;
                last_saved = now;
            }

            let mut resend_playing = false;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = tokio::signal::ctrl_c() => {
                    end = IdleEnd::Stopped;
                    break None;
                }
                event = client.poll_event_timeout(Duration::from_secs(1)) => {
                    match event {
                        Ok(Some(SteamEvent::Connection(ConnectionEvent::Disconnected {
                            will_reconnect: false,
                            reason,
                        }))) => {
                            break Some(format!("Steam connection closed ({reason:?})"));
                        }
                        Ok(Some(SteamEvent::Connection(ConnectionEvent::ReconnectFailed {
                            attempts,
                            ..
                        }))) => {
                            break Some(format!("Steam reconnect failed after {attempts} tries"));
                        }
                        Ok(Some(SteamEvent::Apps(AppsEvent::PlayingState {
                            blocked: true,
                            playing_app,
                        }))) => {
                            end = IdleEnd::Failed(format!(
                                "another Steam session is already playing app {playing_app}"
                            ));
                            break None;
                        }
                        Ok(Some(SteamEvent::Auth(AuthEvent::LoggedOn { .. }))) => {
                            resend_playing = true;
                        }
                        Ok(Some(_)) | Ok(None) => {}
                        Err(error) => {
                            break Some(redact::redact(&map_steam_error(error).to_string()));
                        }
                    }
                }
            }
            if resend_playing {
                if let Err(error) = client.games_played(schedule.playing()).await {
                    break Some(redact::redact(&map_steam_error(error).to_string()));
                }
            }
        };

        let _ = client.games_played(Vec::new()).await;
        let _ = client.log_off().await;

        if let Some(message) = connection_end {
            state.last_error = Some(message);
            state.updated_at = idle::unix_now();
            let _ = store.save_state(&state);
            if !wait_backoff(&store, &schedule, &mut state, attempt).await {
                end = if schedule.is_finished(idle::unix_now()) {
                    IdleEnd::Finished
                } else {
                    IdleEnd::Stopped
                };
                break;
            }
            attempt = attempt.saturating_add(1);
            continue 'outer;
        }
        break;
    }

    let ended_at = idle::unix_now().max(started_at);
    let reason = match &end {
        IdleEnd::Stopped => "stopped",
        IdleEnd::Finished => "finished",
        IdleEnd::Drained => "no-card-drops",
        IdleEnd::Failed(_) => "failed",
    };
    if plan.mode == IdleMode::Cards {
        if let Some(app) = history_app {
            record_idle_history(&store, app, plan.mode, history_since, ended_at, reason)?;
        }
    } else {
        for &app in &plan.apps {
            record_idle_history(&store, app, plan.mode, started_at, ended_at, reason)?;
        }
    }

    let (status, error) = match end {
        IdleEnd::Stopped => (RunStatus::Stopped, None),
        IdleEnd::Finished | IdleEnd::Drained => (RunStatus::Finished, None),
        IdleEnd::Failed(message) => (RunStatus::Failed, Some(message)),
    };
    state.status = status;
    state.current_apps = Vec::new();
    state.updated_at = ended_at;
    state.last_error = error.clone();
    store.save_state(&state)?;
    store.clear_stop()?;
    if let Some(message) = error {
        return Err(SteamhurstError::Idle(message));
    }
    Ok(IdleReport {
        status,
        mode: plan.mode,
        apps: schedule.plan().apps.clone(),
        started_at,
        ended_at,
        seconds: ended_at.saturating_sub(started_at),
        reason: reason.to_string(),
    })
}

/// Achievement list and lock state for one owned game.
#[derive(Debug, Clone, Serialize)]
pub struct AchievementListReport {
    pub app_id: u32,
    pub game_name: Option<String>,
    pub total: usize,
    pub unlocked: usize,
    pub achievements: Vec<Achievement>,
}

/// Preview shown before an achievement unlock is confirmed.
#[derive(Debug, Clone, Serialize)]
pub struct AchievementPreview {
    pub app_id: u32,
    pub game_name: Option<String>,
    pub requested: Vec<String>,
    pub selected: Vec<Achievement>,
}

/// Result of confirmed achievement unlocks.
#[derive(Debug, Clone, Serialize)]
pub struct AchievementUnlockReport {
    pub app_id: u32,
    pub game_name: Option<String>,
    pub unlocked: Vec<String>,
    pub batches: usize,
    pub batch_size: usize,
}

async fn fetch_app_name(client: &mut SteamClient, app_id: u32) -> Option<String> {
    let apps = collect_app_info(client, &[(app_id, None)]).await.ok()?;
    apps.get(&app_id)
        .and_then(crate::library::game_from_app)
        .map(|game| game.name)
}

async fn request_user_stats(
    client: &mut SteamClient,
    app_id: u32,
    steam_id: u64,
) -> Result<CMsgClientGetUserStatsResponse> {
    let request = CMsgClientGetUserStats {
        game_id: Some(u64::from(app_id)),
        crc_stats: Some(0),
        schema_local_version: None,
        steam_id_for_user: Some(steam_id),
    };
    client
        .send_request_and_wait(EMsg::ClientGetUserStats, &request)
        .await
        .map_err(map_steam_error)
}

async fn fetch_user_stats(
    client: &mut SteamClient,
    app_id: u32,
    steam_id: u64,
) -> Result<CMsgClientGetUserStatsResponse> {
    let response = request_user_stats(client, app_id, steam_id).await?;
    let result = response.eresult.unwrap_or(2);
    if result == achievements::ERESULT_OK {
        return Ok(response);
    }
    // Steam can refuse user-private stats until the app is marked as playing. Mark it,
    // retry once, and always clear the playing status before returning.
    client
        .games_played(vec![app_id])
        .await
        .map_err(map_steam_error)?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let retry = request_user_stats(client, app_id, steam_id).await;
    let _ = client.games_played(Vec::new()).await;
    let retry = retry?;
    let retry_result = retry.eresult.unwrap_or(2);
    if retry_result != achievements::ERESULT_OK {
        return Err(SteamhurstError::Achievement(format!(
            "Steam returned result code {retry_result} for achievements of app {app_id}"
        )));
    }
    Ok(retry)
}

fn achievements_from_response(
    response: &CMsgClientGetUserStatsResponse,
) -> Result<Vec<Achievement>> {
    let schema = response.schema.clone().unwrap_or_default();
    let stats: Vec<(u32, u32)> = response
        .stats
        .iter()
        .map(|stat| (stat.stat_id.unwrap_or(0), stat.stat_value.unwrap_or(0)))
        .collect();
    achievements::build_achievements(&schema, &response.achievement_blocks, &stats)
        .map_err(SteamhurstError::Achievement)
}

/// Logs on and returns the achievement list for an owned game without changing anything.
pub async fn list_achievements(session: &Session, app_id: u32) -> Result<AchievementListReport> {
    let (mut client, logon) = log_on(session).await?;
    let steam_id = logon.steam_id.steam_id64();
    let response = match fetch_user_stats(&mut client, app_id, steam_id).await {
        Ok(response) => response,
        Err(error) => {
            let _ = client.log_off().await;
            return Err(error);
        }
    };
    let game_name = fetch_app_name(&mut client, app_id).await;
    let _ = client.games_played(Vec::new()).await;
    let _ = client.log_off().await;
    let achievements = achievements_from_response(&response)?;
    let unlocked = achievements.iter().filter(|item| item.achieved).count();
    Ok(AchievementListReport {
        app_id,
        game_name,
        total: achievements.len(),
        unlocked,
        achievements,
    })
}

/// Reads the live list, checks every requested achievement is locked, and builds a preview.
/// No achievement is changed by this function.
pub async fn preview_achievements(
    session: &Session,
    app_id: u32,
    requested: &[String],
) -> Result<AchievementPreview> {
    achievements::ensure_unlock_allowed(app_id).map_err(SteamhurstError::Achievement)?;
    let report = list_achievements(session, app_id).await?;
    let label = achievements::game_label(app_id, report.game_name.as_deref());
    if report.achievements.is_empty() {
        return Err(SteamhurstError::Achievement(format!(
            "{label} has no Steam achievements"
        )));
    }
    let selected = achievements::select_locked(&report.achievements, requested)
        .map_err(|message| SteamhurstError::Achievement(format!("{label}: {message}")))?;
    let selected: Vec<Achievement> = selected.into_iter().cloned().collect();
    let requested = selected.iter().map(|item| item.api_name.clone()).collect();
    Ok(AchievementPreview {
        app_id,
        game_name: report.game_name,
        requested,
        selected,
    })
}

fn achievement_batch_error(
    app_id: u32,
    game_name: Option<&str>,
    names: &[String],
    reason: &str,
) -> SteamhurstError {
    SteamhurstError::Achievement(format!(
        "{}: could not unlock {}: {}",
        achievements::game_label(app_id, game_name),
        names.join(", "),
        redact::redact(reason)
    ))
}

async fn unlock_with_client(
    client: &mut SteamClient,
    app_id: u32,
    steam_id: u64,
    game_name: Option<String>,
    requested: &[String],
    batch_size: usize,
) -> Result<AchievementUnlockReport> {
    let label = achievements::game_label(app_id, game_name.as_deref());
    client
        .games_played(vec![app_id])
        .await
        .map_err(map_steam_error)?;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let response = fetch_user_stats(client, app_id, steam_id).await?;
    let list = achievements_from_response(&response)?;
    if list.is_empty() {
        return Err(SteamhurstError::Achievement(format!(
            "{label} has no Steam achievements"
        )));
    }
    let selected = achievements::select_locked(&list, requested)
        .map_err(|message| SteamhurstError::Achievement(format!("{label}: {message}")))?;
    let stats: Vec<(u32, u32)> = response
        .stats
        .iter()
        .map(|stat| (stat.stat_id.unwrap_or(0), stat.stat_value.unwrap_or(0)))
        .collect();
    let mut stat_values = achievements::initial_stat_values(&stats, &response.achievement_blocks);
    let crc_stats = response.crc_stats.unwrap_or(0);
    let batches: Vec<&[&Achievement]> = selected.chunks(batch_size).collect();
    let mut unlocked = Vec::new();
    for (index, batch) in batches.iter().enumerate() {
        if index > 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        client
            .games_played(vec![app_id])
            .await
            .map_err(map_steam_error)?;
        let request =
            achievements::store_for_batch(app_id, steam_id, crc_stats, &mut stat_values, batch)
                .map_err(|message| SteamhurstError::Achievement(format!("{label}: {message}")))?;
        let names: Vec<String> = batch.iter().map(|item| item.api_name.clone()).collect();
        let store_response = client
            .send_request_and_wait::<CMsgClientStoreUserStats2, CMsgClientStoreUserStatsResponse>(
                EMsg::ClientStoreUserStats2,
                &request,
            )
            .await
            .map_err(|error| {
                achievement_batch_error(
                    app_id,
                    game_name.as_deref(),
                    &names,
                    &map_steam_error(error).to_string(),
                )
            })?;
        if let Err(reason) = achievements::check_store_response(&store_response) {
            return Err(achievement_batch_error(
                app_id,
                game_name.as_deref(),
                &names,
                &reason,
            ));
        }
        unlocked.extend(names);
    }
    Ok(AchievementUnlockReport {
        app_id,
        game_name,
        unlocked,
        batches: batches.len(),
        batch_size,
    })
}

/// Logs on, re-checks lock state, and unlocks the named achievements in bounded batches.
/// Callers must get explicit user confirmation first.
pub async fn unlock_achievements(
    session: &Session,
    app_id: u32,
    requested: &[String],
    batch_size: usize,
) -> Result<AchievementUnlockReport> {
    achievements::ensure_unlock_allowed(app_id).map_err(SteamhurstError::Achievement)?;
    achievements::validate_batch_size(batch_size).map_err(SteamhurstError::Achievement)?;
    let (mut client, logon) = log_on(session).await?;
    let steam_id = logon.steam_id.steam_id64();
    let game_name = fetch_app_name(&mut client, app_id).await;
    let result = unlock_with_client(
        &mut client,
        app_id,
        steam_id,
        game_name,
        requested,
        batch_size,
    )
    .await;
    let _ = client.games_played(Vec::new()).await;
    let _ = client.log_off().await;
    result
}
