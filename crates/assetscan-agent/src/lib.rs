//! Collects the inventory of one Windows computer or Mac.

pub mod cli;
pub mod run;
pub mod settings;
pub mod task;

#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
pub mod platform;
#[cfg(windows)]
#[path = "windows/mod.rs"]
pub mod platform;

pub type Error = Box<dyn std::error::Error>;

/// Messages of the last run, in the data folder.
pub const LOG_NAME: &str = "last-run.log";
