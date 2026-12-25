//! The window of the administrator.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod table;

use std::process::ExitCode;

use assetscan_console::command;

const TITLE: &str = "AssetScan Console";

fn main() -> ExitCode {
    // Finder passes nothing; other arguments ask for a report.
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if !arguments.is_empty() {
        attach_console();
        if arguments == ["--version"] {
            println!("{}", command::VERSION);
            return ExitCode::SUCCESS;
        }
        return match command::parse(&arguments).and_then(command::run) {
            Ok(summary) => {
                println!("{summary}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let icon = include_bytes!("../../../assets/console.png");
    if assetscan_ui::run(TITLE, [1180.0, 760.0], icon, app::App::new) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// A windowed program has no output of its own; use that of the command
/// prompt it was started from.
fn attach_console() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn AttachConsole(process: u32) -> i32;
        }
        const PARENT: u32 = u32::MAX;
        // SAFETY: takes a plain number; failing only means no output.
        unsafe { AttachConsole(PARENT) };
    }
}
