//! Everything that talks to macOS.
//!
//! The agent runs as the person who uses the Mac, because shared folders are
//! mounted for one person and nothing it reads needs more rights.

mod apps;
mod facts;
mod install;
mod share;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use assetscan_core::config::OracleCheck;
use assetscan_core::hardware::main_adapter;
use assetscan_core::model::{ChangeFlag, Hardware, Inventory, Registration};
use assetscan_core::state::State;

pub use facts::now;
pub use install::{install, is_installed, request_install, uninstall};
pub use share::{is_full_path, open_destination};

use crate::Error;

const NAME: &str = "AssetScan Agent";

pub struct Account;

impl Account {
    pub fn current() -> Result<Self, Error> {
        Ok(Self)
    }

    /// Only Windows runs the agent with more rights than its user.
    pub fn is_system(&self) -> bool {
        false
    }
}

fn home() -> Result<PathBuf, Error> {
    std::env::home_dir().ok_or_else(|| "The home folder is unknown.".into())
}

pub fn personal_data() -> Result<PathBuf, Error> {
    let folder = home()?.join("Library/Application Support").join(NAME);
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

pub fn data_folder(_: &Account) -> Result<PathBuf, Error> {
    personal_data()
}

/// Where an administrator puts the settings: next to the program or its app
/// bundle, or in the library of the whole computer.
pub fn program_folders() -> Result<Vec<PathBuf>, Error> {
    let program = std::env::current_exe()?;
    let mut folders: Vec<PathBuf> = program.parent().map(Path::to_owned).into_iter().collect();
    let bundle = program
        .ancestors()
        .find(|path| path.extension().is_some_and(|end| end == "app"));
    folders.extend(bundle.and_then(Path::parent).map(Path::to_owned));
    folders.push(Path::new("/Library/Application Support").join(NAME));
    Ok(folders)
}

pub fn is_protected(_: &Path) -> bool {
    false
}

/// The state of the previous run already holds the values, because window and
/// daily run share one data folder.
pub fn remembered_registration(_: &Account) -> Option<Registration> {
    None
}

pub fn remember_registration(_: &Registration) -> Result<(), Error> {
    Ok(())
}

pub fn start(program: &str, arguments: &str) -> io::Result<()> {
    Command::new(program)
        .args(arguments.split_whitespace())
        .spawn()
        .map(drop)
}

/// Collects everything. A source that fails is reported through `warn` and
/// replaced by what the previous run found, because gaps would look like
/// changes to whoever reads the files.
pub fn inventory(
    _: &Account,
    previous: Option<&State>,
    _: OracleCheck,
    _: &Path,
    mut warn: impl FnMut(String),
) -> Result<Inventory, Error> {
    let collected_at = now();
    let old = previous
        .map(|state| state.hardware.clone())
        .unwrap_or_default();
    let mut or_old = |what: &str, found: Result<String, Error>, old: &String| {
        found.unwrap_or_else(|error| {
            warn(format!("Cannot read the {what}: {error}"));
            old.clone()
        })
    };

    let overview = facts::overview();
    let mut hardware = Hardware {
        manufacturer: "Apple Inc.".into(),
        computer_name: facts::computer_name()?,
        os_name: or_old("macOS version", facts::os_name(), &old.os_name),
        user_name: or_old("user name", facts::user_name(), &old.user_name),
        cpu: or_old(
            "processor",
            facts::kernel("machdep.cpu.brand_string"),
            &old.cpu,
        ),
        cpu_count: or_old("processor", facts::kernel("hw.packages"), &old.cpu_count),
        core_count: or_old(
            "processor",
            facts::kernel("hw.physicalcpu"),
            &old.core_count,
        ),
        logical_processor_count: or_old(
            "processor",
            facts::kernel("hw.logicalcpu"),
            &old.logical_processor_count,
        ),
        // Macs with Apple silicon do not tell their clock.
        cpu_clock_mhz: facts::clock_mhz().unwrap_or_default(),
        memory_bytes: or_old(
            "memory size",
            facts::kernel("hw.memsize"),
            &old.memory_bytes,
        ),
        disk_bytes: or_old("disk capacity", facts::disk_bytes(), &old.disk_bytes),
        is_virtual: facts::kernel("kern.hv_vmm_present").is_ok_and(|value| value == "1"),
        ..Hardware::default()
    };
    hardware.cpu_sockets = hardware.cpu_count.clone();
    match overview {
        Ok(overview) => {
            hardware.model = overview.model();
            hardware.serial = overview.serial_number;
        }
        Err(error) => {
            warn(format!("Cannot read the model and serial number: {error}"));
            hardware.model = old.model.clone();
            hardware.serial = old.serial.clone();
        }
    }
    match facts::adapters() {
        Ok(adapters) => match main_adapter(adapters) {
            Some(adapter) => {
                hardware.ip_address = adapter.ipv4.to_string();
                hardware.mac_address = adapter.mac_text();
            }
            None => {
                // Offline: the MAC address still identifies the computer.
                warn("No connected network adapter found.".into());
                hardware.mac_address = old.mac_address.clone();
            }
        },
        Err(error) => {
            warn(format!("Cannot read the network adapters: {error}"));
            hardware.ip_address = old.ip_address.clone();
            hardware.mac_address = old.mac_address.clone();
        }
    }

    let patches = apps::system_updates().unwrap_or_else(|error| {
        warn(format!("Cannot read the installed updates: {error}"));
        previous
            .map(|state| state.patches.clone())
            .unwrap_or_default()
    });
    Ok(Inventory {
        registration: Registration::default(),
        hardware,
        hardware_change: ChangeFlag::None,
        software: apps::installed(&home()?),
        patches,
        collected_at,
    })
}

/// Output of a system program, which must be given with its full path.
fn output(program: &str, arguments: &[impl AsRef<OsStr>]) -> Result<Vec<u8>, Error> {
    let output = Command::new(program)
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("{program}: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(format!("{program}: {message}").into())
    }
}

fn text(program: &str, arguments: &[impl AsRef<OsStr>]) -> Result<String, Error> {
    let bytes = output(program, arguments)?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}
