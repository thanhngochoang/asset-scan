//! The live registry.

use assetscan_core::registry::{Hive, Registry, Value, View};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::PCWSTR;
use winreg::RegKey;
use winreg::enums::{
    HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_BINARY,
    REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_QWORD, REG_SZ,
};

use super::wide;

pub struct WindowsRegistry;

impl WindowsRegistry {
    /// A text value of the 64-bit machine hive.
    pub fn machine_text(&self, path: &str, name: &str) -> Option<String> {
        match self.value(&Hive::LocalMachine, View::Bits64, path, name)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }
}

fn open(hive: &Hive, view: View, path: &str) -> Option<RegKey> {
    let view = match view {
        View::Bits32 => KEY_WOW64_32KEY,
        View::Bits64 => KEY_WOW64_64KEY,
    };
    let (root, path) = match hive {
        Hive::LocalMachine => (HKEY_LOCAL_MACHINE, path.to_owned()),
        Hive::User(sid) => (HKEY_USERS, format!(r"{sid}\{path}")),
    };
    RegKey::predef(root)
        .open_subkey_with_flags(path, KEY_READ | view)
        .ok()
}

impl Registry for WindowsRegistry {
    fn key_exists(&self, hive: &Hive, view: View, path: &str) -> bool {
        open(hive, view, path).is_some()
    }

    fn subkeys(&self, hive: &Hive, view: View, path: &str) -> Vec<String> {
        open(hive, view, path)
            .map(|key| key.enum_keys().filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    fn value(&self, hive: &Hive, view: View, path: &str, name: &str) -> Option<Value> {
        let raw = open(hive, view, path)?.get_raw_value(name).ok()?;
        let bytes = raw.bytes.as_ref();
        Some(match raw.vtype {
            REG_SZ => Value::Text(first_text(bytes)),
            REG_EXPAND_SZ => Value::Text(expand(&first_text(bytes))),
            REG_MULTI_SZ => Value::MultiText(
                texts(bytes)
                    .split('\0')
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect(),
            ),
            REG_DWORD => Value::Dword(u32::from_le_bytes(bytes.try_into().ok()?)),
            REG_QWORD => Value::Qword(u64::from_le_bytes(bytes.try_into().ok()?)),
            REG_BINARY => Value::Binary(bytes.to_vec()),
            _ => return None,
        })
    }

    fn localized(&self, reference: &str) -> Option<String> {
        let reference = wide(reference);
        let mut text = [0_u16; 1024];
        // SAFETY: the reference is zero-terminated and the buffer writable.
        unsafe { SHLoadIndirectString(PCWSTR(reference.as_ptr()), &mut text, None).ok()? };
        Some(until_zero(&text))
    }
}

fn texts(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16_lossy(&units)
}

fn first_text(bytes: &[u8]) -> String {
    let text = texts(bytes);
    text.split('\0').next().unwrap_or_default().to_owned()
}

fn until_zero(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn expand(text: &str) -> String {
    let source = wide(text);
    let source = PCWSTR(source.as_ptr());
    // SAFETY: the source is zero-terminated; the first call only measures.
    unsafe {
        let length = ExpandEnvironmentStringsW(source, None);
        let mut expanded = vec![0_u16; length as usize];
        match ExpandEnvironmentStringsW(source, Some(&mut expanded)) {
            0 => text.to_owned(),
            _ => until_zero(&expanded),
        }
    }
}
