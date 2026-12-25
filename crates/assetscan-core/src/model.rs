//! What one collection run finds on one computer.

use serde::{Deserialize, Serialize};

/// Number of free-form fields on the AssetScan form.
pub const INPUT_COUNT: usize = 6;

/// Marks an entry that differs from the previous run.
///
/// Removed software is not reported; it is missing from the next inventory.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChangeFlag {
    #[default]
    None,
    Add,
    Update,
}

impl ChangeFlag {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Add => "ADD",
            Self::Update => "UPDATE",
        }
    }
}

/// Values a person types in: the management number and the six inputs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub hardware_no: String,
    pub inputs: [String; INPUT_COUNT],
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hardware {
    pub manufacturer: String,
    pub model: String,
    pub serial: String,
    pub computer_name: String,
    pub cpu: String,
    pub cpu_count: String,
    pub core_count: String,
    pub logical_processor_count: String,
    pub cpu_clock_mhz: String,
    pub cpu_sockets: String,
    pub memory_bytes: String,
    pub disk_bytes: String,
    pub ip_address: String,
    /// Twelve upper-case hexadecimal digits without separators.
    pub mac_address: String,
    pub os_name: String,
    pub user_name: String,
    pub is_virtual: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Software {
    pub name: String,
    pub vendor: String,
    pub version: String,
    /// Where it was registered, such as `64bit/HKLM`.
    pub scope: String,
    /// Name of its key below `Uninstall`.
    pub registry_key: String,
    #[serde(skip)]
    pub change: ChangeFlag,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub name: String,
    /// The product that this patch belongs to.
    pub parent: String,
    pub vendor: String,
    pub version: String,
    #[serde(skip)]
    pub change: ChangeFlag,
}

/// Local time at which the run started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Timestamp {
    /// Reads the format of [`Timestamp::display`].
    pub fn parse(text: &str) -> Option<Self> {
        let is_separator = |c: char| matches!(c, '/' | ' ' | ':');
        let mut parts = text.split(is_separator);
        let time = Self {
            year: parts.next()?.parse().ok()?,
            month: parts.next()?.parse().ok()?,
            day: parts.next()?.parse().ok()?,
            hour: parts.next()?.parse().ok()?,
            minute: parts.next()?.parse().ok()?,
            second: parts.next()?.parse().ok()?,
        };
        (parts.next().is_none() && time.display() == text).then_some(time)
    }

    /// `20220913164611`, as used in file names.
    pub fn compact(&self) -> String {
        format!(
            "{:04}{:02}{:02}{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// `2022/09/13 16:46:11`, as used in CSV cells.
    pub fn display(&self) -> String {
        format!(
            "{:04}/{:02}/{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inventory {
    pub registration: Registration,
    pub hardware: Hardware,
    /// Whether any hardware or registration value changed since the last run.
    pub hardware_change: ChangeFlag,
    pub software: Vec<Software>,
    pub patches: Vec<Patch>,
    pub collected_at: Timestamp,
}
