//! Everything that talks to Windows.

mod account;
mod collect;
mod folders;
mod install;
mod oracle;
mod registration;
mod registry;
mod system;
mod wmi_info;

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::PWSTR;

pub use account::Account;
pub use collect::inventory;
pub use folders::{is_protected, personal_data};
pub use install::{install, is_installed, request_install, uninstall};
pub use registration::{remember_registration, remembered_registration};
pub use system::now;

use crate::Error;

/// Keeps console programs from flashing a window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn data_folder(account: &Account) -> Result<PathBuf, Error> {
    if account.is_system() {
        folders::system_data()
    } else {
        personal_data()
    }
}

/// Where an administrator puts the settings.
pub fn program_folders() -> Result<Vec<PathBuf>, Error> {
    let program = std::env::current_exe()?;
    Ok(program.parent().map(Path::to_owned).into_iter().collect())
}

pub fn is_full_path(path: &str) -> bool {
    Path::new(path).is_absolute()
}

/// Windows connects to shared folders by itself.
pub fn open_destination(path: &str, _may_ask: bool) -> Result<PathBuf, Error> {
    Ok(PathBuf::from(path))
}

/// Starts the configured program without waiting for it.
pub fn start(program: &str, arguments: &str) -> io::Result<()> {
    Command::new(program).raw_arg(arguments).spawn().map(drop)
}

/// Encodes a string for a Windows function, with the final zero.
fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Reads a string that Windows returned.
///
/// # Safety
/// `text` must be null or point to a zero-terminated string.
unsafe fn read(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: guaranteed by the caller.
    String::from_utf16_lossy(unsafe { text.as_wide() })
}
