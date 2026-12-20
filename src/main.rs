use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand};
use steamhurst::{doctor, redact, VERSION};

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

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Some(Commands::Doctor { json }) => print_doctor(&doctor::run(), json),
        None => {
            let mut command = Cli::command();
            let _ = command.print_help();
            println!("\nSteamhurst {VERSION}");
            ExitCode::SUCCESS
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
