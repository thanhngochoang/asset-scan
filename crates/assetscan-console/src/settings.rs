//! What the console remembers between two starts.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::PathBuf;

use assetscan_core::export::write_atomically;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Folder that receives the files of all computers.
    pub inbox: String,
    /// Networks to search, as typed.
    pub ranges: String,
    /// Age in days from which an inventory counts as old.
    pub stale_days: u32,
    /// Devices that will never send an inventory, such as printers.
    pub ignored: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            inbox: String::new(),
            ranges: String::new(),
            stale_days: 7,
            ignored: BTreeSet::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Result<Self, String> {
        let file = file().map_err(|error| error.to_string())?;
        match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| format!("{} is damaged: {error}", file.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("{}: {error}", file.display())),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let file = file()?;
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        write_atomically(&file, &serde_json::to_vec_pretty(self)?)
    }
}

fn file() -> io::Result<PathBuf> {
    let folder = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::home_dir().map(|home| home.join("Library/Application Support"))
    };
    let folder = folder.ok_or_else(|| io::Error::other("The home folder is unknown."))?;
    Ok(folder.join("AssetScan Console").join("settings.json"))
}
