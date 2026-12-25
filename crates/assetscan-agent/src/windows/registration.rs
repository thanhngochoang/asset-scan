//! The values that a person typed into the window.
//!
//! They are kept in that person's part of the registry, where the daily task
//! can read them without opening any file that a user controls.

use assetscan_core::model::Registration;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_USERS};

use super::{Account, Error};

const KEY: &str = r"Software\AssetScan Agent";
const NUMBER: &str = "HardwareNo";
/// Longer values were not typed into the window.
const MAX_CHARS: usize = 255;

pub fn remember_registration(values: &Registration) -> Result<(), Error> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(KEY)?;
    key.set_value(NUMBER, &values.hardware_no)?;
    for (value, number) in values.inputs.iter().zip(1..) {
        key.set_value(format!("Input{number}"), value)?;
    }
    Ok(())
}

/// Values of the first signed-in user who entered a number.
pub fn remembered_registration(account: &Account) -> Option<Registration> {
    account.inventoried_users().iter().find_map(|sid| {
        let key = RegKey::predef(HKEY_USERS)
            .open_subkey(format!(r"{sid}\{KEY}"))
            .ok()?;
        let text = |name: &str| -> String {
            let value: String = key.get_value(name).unwrap_or_default();
            value.chars().take(MAX_CHARS).collect()
        };
        let values = Registration {
            hardware_no: text(NUMBER),
            inputs: std::array::from_fn(|i| text(&format!("Input{}", i + 1))),
        };
        (!values.hardware_no.is_empty()).then_some(values)
    })
}
