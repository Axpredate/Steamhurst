use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand};
use steamhurst::steam::{AccountStatus, LibraryReport};
use steamhurst::vault::{Backend, VaultStore};
use steamhurst::{doctor, paths, redact, steam, VERSION};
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

async fn run(command: Commands) -> Result<ExitCode> {
    match command {
        Commands::Doctor { json } => Ok(print_doctor(&doctor::run(), json)),
        Commands::Login {
            password,
            account,
            no_keyring,
        } => {
            let session = if password {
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
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let Some(command) = cli.command else {
        let mut command = Cli::command();
        let _ = command.print_help();
        println!("\nSteamhurst {VERSION}");
        return ExitCode::SUCCESS;
    };
    match run(command).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{}", redact::redact(&error.to_string()));
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
