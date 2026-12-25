//! Puts the inventory of this computer together.

use std::fmt::Display;
use std::fs;
use std::path::Path;

use assetscan_core::config::OracleCheck;
use assetscan_core::hardware::{is_virtual_machine, main_adapter, os_name, summarize_processors};
use assetscan_core::model::{ChangeFlag, Hardware, Inventory, Patch, Registration, Software};
use assetscan_core::state::State;
use assetscan_core::{oracle as opatch, software};

use super::account::Account;
use super::registry::WindowsRegistry;
use super::wmi_info::Wmi;
use super::{Error, oracle, system};

const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
const ORACLE_OUTPUT: &str = "OracleInventory.dat";

/// Collects everything. A source that fails is reported through `warn` and
/// replaced by what the previous run found, because gaps would look like
/// changes to whoever reads the files.
pub fn inventory(
    account: &Account,
    previous: Option<&State>,
    oracle_check: OracleCheck,
    data_folder: &Path,
    mut warn: impl FnMut(String),
) -> Result<Inventory, Error> {
    let collected_at = system::now();
    let registry = WindowsRegistry;
    let old = previous
        .map(|state| state.hardware.clone())
        .unwrap_or_default();
    let bios = |name| {
        let text = registry.machine_text(BIOS, name).unwrap_or_default();
        text.trim().to_owned()
    };
    let manufacturer = bios("SystemManufacturer");
    let model = bios("SystemProductName");
    let mut hardware = Hardware {
        is_virtual: is_virtual_machine(&manufacturer, &model),
        manufacturer,
        model,
        computer_name: system::computer_name()?,
        os_name: match system::windows_info(&registry) {
            Some(info) => os_name(info),
            None => {
                warn("Cannot determine the Windows release.".into());
                old.os_name.clone()
            }
        },
        // Nobody may be signed in when the task runs.
        user_name: account.person().unwrap_or_else(|| old.user_name.clone()),
        ..Hardware::default()
    };

    match system::adapters() {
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

    let mut found = software::collect(&registry, true, &account.inventoried_users());

    let old_hotfixes = || -> Vec<Patch> {
        let patches = previous
            .map(|state| state.patches.clone())
            .unwrap_or_default();
        patches
            .into_iter()
            .filter(|patch| patch.parent == software::WINDOWS)
            .collect()
    };
    match Wmi::connect() {
        Ok(wmi) => {
            let mut keep_old = |what: &str, error: &dyn Display| {
                warn(format!("Cannot read the {what}: {error}"));
            };
            hardware.serial = wmi.serial().unwrap_or_else(|error| {
                keep_old("serial number", &error);
                old.serial.clone()
            });
            hardware.memory_bytes = match wmi.memory_bytes() {
                Ok(bytes) => bytes.map(|bytes| bytes.to_string()).unwrap_or_default(),
                Err(error) => {
                    keep_old("memory size", &error);
                    old.memory_bytes.clone()
                }
            };
            hardware.disk_bytes = match wmi.disk_bytes() {
                Ok(0) => String::new(),
                Ok(bytes) => bytes.to_string(),
                Err(error) => {
                    keep_old("disk capacity", &error);
                    old.disk_bytes.clone()
                }
            };
            match wmi.processors() {
                Ok(processors) => {
                    let summary = summarize_processors(&processors);
                    hardware.cpu = summary.names;
                    hardware.cpu_clock_mhz = summary.clocks_mhz;
                    // WMI has one entry for each occupied socket.
                    hardware.cpu_sockets = summary.count.clone();
                    hardware.cpu_count = summary.count;
                    hardware.core_count = summary.cores;
                    hardware.logical_processor_count = summary.logical_processors;
                }
                Err(error) => {
                    keep_old("processors", &error);
                    copy_processor(&old, &mut hardware);
                }
            }
            found.patches.extend(wmi.hotfixes().unwrap_or_else(|error| {
                keep_old("Windows updates", &error);
                old_hotfixes()
            }));
        }
        Err(error) => {
            warn(format!("Cannot connect to WMI: {error}"));
            hardware.serial = old.serial.clone();
            hardware.memory_bytes = old.memory_bytes.clone();
            hardware.disk_bytes = old.disk_bytes.clone();
            copy_processor(&old, &mut hardware);
            found.patches.extend(old_hotfixes());
        }
    }

    if oracle_check != OracleCheck::Off {
        let products = oracle_products(oracle_check, data_folder).unwrap_or_else(|error| {
            warn(format!("Cannot list the Oracle products: {error}"));
            let software = previous
                .map(|state| state.software.clone())
                .unwrap_or_default();
            software
                .into_iter()
                .filter(|item| item.scope == opatch::SCOPE)
                .collect()
        });
        found.software.extend(products);
    }

    Ok(Inventory {
        registration: Registration::default(),
        hardware,
        hardware_change: ChangeFlag::None,
        software: found.software,
        patches: found.patches,
        collected_at,
    })
}

fn copy_processor(from: &Hardware, to: &mut Hardware) {
    to.cpu = from.cpu.clone();
    to.cpu_clock_mhz = from.cpu_clock_mhz.clone();
    to.cpu_sockets = from.cpu_sockets.clone();
    to.cpu_count = from.cpu_count.clone();
    to.core_count = from.core_count.clone();
    to.logical_processor_count = from.logical_processor_count.clone();
}

fn oracle_products(check: OracleCheck, data_folder: &Path) -> Result<Vec<Software>, Error> {
    let Some(output) = oracle::list_inventory()? else {
        return Ok(Vec::new());
    };
    if check == OracleCheck::KeepOutput {
        fs::write(data_folder.join(ORACLE_OUTPUT), &output)?;
    }
    Ok(opatch::parse(&output))
}
