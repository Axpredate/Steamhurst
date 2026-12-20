//! Steam login, session check and library loading.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, Write};
use std::time::{Duration, Instant};

use serde::Serialize;
use steam_auth::{
    CredentialsDetails, EAuthSessionGuardType, EAuthTokenPlatformType, LoginSession,
    LoginSessionOptions, PollResult, SessionError,
};
use steam_client::{
    AppInfoData, AppInfoRequest, AppsEvent, ConnectionEvent, LicenseEntry, LogOnDetails,
    PackageInfoData, PackageInfoRequest, SteamClient, SteamEvent, SteamOptions,
};
use zeroize::Zeroizing;

use crate::error::{Result, SteamhurstError};
use crate::library::{app_ids_from_package, collect_games, package_ids_from_licenses, LibraryGame};
use crate::redact;
use crate::session::Session;
use crate::VERSION;

const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const LICENSE_TIMEOUT: Duration = Duration::from_secs(25);
const PICS_BATCH: usize = 100;
const PICS_TIMEOUT: Duration = Duration::from_secs(30);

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
    is_qr: bool,
) -> std::result::Result<PollResult, SteamhurstError> {
    let mut remote_seen = session.had_remote_interaction();
    loop {
        match session.poll().await {
            Ok(Some(result)) => return Ok(result),
            Ok(None) => {
                if session.had_remote_interaction() && !remote_seen {
                    remote_seen = true;
                    if is_qr {
                        println!("QR code scanned. Approve the sign-in in the Steam mobile app.");
                    } else {
                        println!("Sign-in approved. Finishing login...");
                    }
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

/// Starts a QR login and waits for the Steam mobile app to approve it.
pub async fn login_with_qr() -> Result<Session> {
    let mut session = auth_session()?;
    let start = session.start_with_qr().await.map_err(map_auth_error)?;
    let url = start.qr_challenge_url.ok_or_else(|| {
        SteamhurstError::Login("Steam did not return a QR login link.".to_string())
    })?;
    print_qr(&url);
    let result = wait_for_login(&mut session, true).await?;
    finish_session(&session, result)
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

    let result = wait_for_login(&mut session, false).await?;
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
        SteamError::InvalidToken(_) => {
            "Saved Steam token is not valid. Run `steamhurst login` again.".to_string()
        }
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

async fn log_on(session: &Session) -> Result<(SteamClient, steam_client::LogOnResponse)> {
    session.validate()?;
    let mut client = new_client();
    let response = client
        .log_on(LogOnDetails {
            refresh_token: Some(session.refresh_token.clone()),
            account_name: if session.account_name.trim().is_empty() {
                None
            } else {
                Some(session.account_name.clone())
            },
            ..Default::default()
        })
        .await
        .map_err(map_steam_error)?;
    Ok((client, response))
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
    package_ids: &[u32],
) -> Result<Vec<PackageInfoData>> {
    let mut results: HashMap<u32, PackageInfoData> = HashMap::new();
    for batch in package_ids.chunks(PICS_BATCH) {
        let requests: Vec<PackageInfoRequest> = batch
            .iter()
            .map(|&package_id| PackageInfoRequest {
                package_id,
                access_token: None,
            })
            .collect();
        client
            .get_product_info_with_tokens(Vec::new(), requests)
            .await
            .map_err(map_steam_error)?;
        let batch_set: BTreeSet<u32> = batch.iter().copied().collect();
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
    app_ids: &[u32],
) -> Result<HashMap<u32, AppInfoData>> {
    let mut results: HashMap<u32, AppInfoData> = HashMap::new();
    for batch in app_ids.chunks(PICS_BATCH) {
        let requests: Vec<AppInfoRequest> = batch
            .iter()
            .map(|&app_id| AppInfoRequest {
                app_id,
                access_token: None,
            })
            .collect();
        client
            .get_product_info_with_tokens(requests, Vec::new())
            .await
            .map_err(map_steam_error)?;
        let batch_set: BTreeSet<u32> = batch.iter().copied().collect();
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

/// Logs on, reads licenses and PICS product info, and returns owned games sorted by name.
pub async fn fetch_library(session: &Session) -> Result<LibraryReport> {
    let (mut client, response) = log_on(session).await?;
    let steam_id = response.steam_id.steam_id64().to_string();

    let licenses = wait_for_licenses(&mut client).await?;
    let package_ids = package_ids_from_licenses(&licenses);
    let packages = collect_package_info(&mut client, &package_ids).await?;
    let mut app_ids = BTreeSet::new();
    for package in &packages {
        for app_id in app_ids_from_package(package) {
            app_ids.insert(app_id);
        }
    }
    let app_ids: Vec<u32> = app_ids.into_iter().collect();
    let apps = collect_app_info(&mut client, &app_ids).await?;
    let games = collect_games(&apps);
    let _ = client.log_off().await;

    Ok(LibraryReport {
        account_name: session.account_name.clone(),
        steam_id,
        count: games.len(),
        games,
    })
}
