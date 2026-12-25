//! The command line of the agent.

use std::io::{self, Write};
use std::process::ExitCode;

use assetscan_agent::cli::{self, Command};
use assetscan_agent::{Error, platform, run};

/// The run failed.
const FAILED: u8 = 1;
const WRONG_USAGE: u8 = 2;
/// The files wait for the shared folder.
const NOT_DELIVERED: u8 = 3;

fn main() -> ExitCode {
    let command = match cli::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("{error}\n\n{}", cli::USAGE);
            return ExitCode::from(WRONG_USAGE);
        }
    };
    execute(command).unwrap_or_else(|error| {
        eprintln!("Error: {error}");
        ExitCode::from(FAILED)
    })
}

fn execute(command: Command) -> Result<ExitCode, Error> {
    match command {
        Command::Help => show(cli::USAGE),
        Command::Version => show(cli::VERSION),
        Command::Silent { ini } => {
            if run::unattended(ini, show)?.waiting.is_some() {
                return Ok(ExitCode::from(NOT_DELIVERED));
            }
        }
        Command::Install { ini, time } => platform::install(ini, time, show)?,
        Command::Uninstall => platform::uninstall(show)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn show(message: &str) {
    // The run matters more than whoever watches it.
    let _ = writeln!(io::stdout(), "{message}");
}
