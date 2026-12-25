//! Finds and loads `AssetScan.ini`.

use std::fs;
use std::path::{Path, PathBuf};

use assetscan_core::config::{Config, set_output_path};
use assetscan_core::text::decode;

use crate::{Error, platform};

pub const FILE_NAME: &str = "AssetScan.ini";
pub const PREFILL_FILE_NAME: &str = "default.csv";

pub struct Settings {
    pub config: Config,
    /// `None` when there is no settings file and the defaults apply.
    pub file: Option<PathBuf>,
}

impl Settings {
    /// Reads the given file, or else the first one that names an output
    /// folder.
    ///
    /// `trusted_only` leaves out places that any user can write to, which is
    /// necessary for a run with SYSTEM rights.
    pub fn load(given: Option<PathBuf>, trusted_only: bool) -> Result<Self, Error> {
        if let Some(file) = given {
            return Self::read(&file);
        }
        let mut places = platform::program_folders()?;
        if !trusted_only {
            places.insert(0, PathBuf::new());
            places.push(platform::personal_data()?);
        }
        let mut first = None;
        for file in places.iter().map(|folder| folder.join(FILE_NAME)) {
            if !file.is_file() {
                continue;
            }
            let settings = Self::read(&file)?;
            if settings.config.output_path.is_some() {
                return Ok(settings);
            }
            first.get_or_insert(settings);
        }
        Ok(first.unwrap_or(Self {
            config: Config::default(),
            file: None,
        }))
    }

    fn read(file: &Path) -> Result<Self, Error> {
        let explain = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
        let content = fs::read(file).map_err(|error| explain(&error))?;
        let config = Config::parse(&content).map_err(|error| explain(&error))?;
        Ok(Self {
            config,
            // An absolute path stays correct when it is passed on to the task.
            file: Some(std::path::absolute(file)?),
        })
    }

    /// `default.csv`, expected next to the settings.
    pub fn prefill_file(&self) -> Option<PathBuf> {
        let folder = self.file.as_deref()?.parent()?;
        Some(folder.join(PREFILL_FILE_NAME))
    }

    /// Whether a person may choose the output folder: only while nobody
    /// prepared one in a settings file next to the program.
    pub fn may_choose_output(&self) -> bool {
        let personal = platform::personal_data().ok();
        self.config.output_path.is_none()
            || self.file.as_deref().and_then(Path::parent) == personal.as_deref()
    }

    /// Saves the chosen output folder for this person, keeping all other
    /// settings.
    pub fn choose_output(&self, folder: &str) -> Result<(), Error> {
        let current = match &self.file {
            Some(file) => decode(&fs::read(file)?),
            None => String::new(),
        };
        let target = platform::personal_data()?.join(FILE_NAME);
        fs::write(target, set_output_path(&current, folder))?;
        Ok(())
    }
}
