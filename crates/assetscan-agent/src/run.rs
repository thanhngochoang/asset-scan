//! One collection run, shared by the command line and the window.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use assetscan_core::config::{Config, OracleCheck};
use assetscan_core::model::{Inventory, Registration};
use assetscan_core::publish::publish;
use assetscan_core::state::State;
use assetscan_core::{legacy, prefill};

use crate::platform::{self, Account};
use crate::settings::Settings;
use crate::{Error, LOG_NAME};

/// Larger files are not registrations of an earlier tool.
const MAX_LEGACY_BYTES: u64 = 16 * 1024 * 1024;

/// What was found on this computer, before it is written anywhere.
pub struct Run {
    pub settings: Settings,
    pub inventory: Inventory,
    /// Values that the administrator assigned in `default.csv`.
    pub assigned: Registration,
    account: Account,
    data_folder: PathBuf,
    may_start_programs: bool,
    log: Log,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub delivered: Vec<PathBuf>,
    /// Number of files that wait for the next run, and why.
    pub waiting: Option<(usize, String)>,
}

/// Messages of this run, kept for the administrator.
struct Log {
    text: String,
    show: fn(&str),
}

impl Log {
    fn write(&mut self, message: impl AsRef<str>) {
        let message = message.as_ref();
        (self.show)(message);
        self.text.push_str(message);
        self.text
            .push_str(if cfg!(windows) { "\r\n" } else { "\n" });
    }

    fn save(&self, data_folder: &Path) {
        if let Err(error) = fs::write(data_folder.join(LOG_NAME), &self.text) {
            (self.show)(&format!("Cannot write the log: {error}"));
        }
    }
}

/// Collects and delivers without asking anything. `show` receives every
/// message as it appears.
pub fn unattended(ini: Option<PathBuf>, show: fn(&str)) -> Result<Outcome, Error> {
    let run = Run::collect(ini, show)?;
    let values = run.inventory.registration.clone();
    run.deliver(values, false)
}

impl Run {
    pub fn collect(ini: Option<PathBuf>, show: fn(&str)) -> Result<Self, Error> {
        let account = Account::current()?;
        let data_folder = platform::data_folder(&account)?;
        let mut log = Log {
            text: String::new(),
            show,
        };
        log.write(format!(
            "AssetScan agent {}, started {}",
            env!("CARGO_PKG_VERSION"),
            platform::now().display()
        ));
        match find(ini, &account, &data_folder, &mut log) {
            Ok((settings, may_start_programs, assigned, inventory)) => Ok(Self {
                settings,
                inventory,
                assigned,
                account,
                data_folder,
                may_start_programs,
                log,
            }),
            Err(error) => {
                // The caller shows the error; the log needs it too.
                log.show = |_| ();
                log.write(format!("Error: {error}"));
                log.save(&data_folder);
                Err(error)
            }
        }
    }

    /// Writes the files with the given registration values. `may_ask` allows
    /// the system to ask for the password of the shared folder.
    pub fn deliver(mut self, values: Registration, may_ask: bool) -> Result<Outcome, Error> {
        let result = self.publish(values, may_ask);
        if let Err(error) = &result {
            self.log.show = |_| ();
            self.log.write(format!("Error: {error}"));
        }
        self.log.save(&self.data_folder);
        result
    }

    fn publish(&mut self, values: Registration, may_ask: bool) -> Result<Outcome, Error> {
        let config = &self.settings.config;
        let log = &mut self.log;
        let configured = config.output_path.as_deref().unwrap_or(".");
        if self.account.is_system() && !platform::is_full_path(configured) {
            return Err("[output] path must be a full path such as \\\\server\\inventory".into());
        }
        let mut inventory = self.inventory.clone();
        inventory.registration = complete(config, values, log);
        if !self.account.is_system() {
            platform::remember_registration(&inventory.registration)
                .unwrap_or_else(|error| log.write(format!("Warning: {error}")));
        }

        let (destination, unreachable) = match platform::open_destination(configured, may_ask) {
            Ok(folder) => (folder, None),
            // Does not exist, so that the files stay in the outbox.
            Err(error) => (
                self.data_folder.join("not-connected"),
                Some(error.to_string()),
            ),
        };
        let report = publish(inventory, config, &self.data_folder, &destination)?;
        if let Some(error) = &report.ignored_state {
            log.write(format!(
                "Warning: {error}. Changes are not reported this time."
            ));
        }
        for file in &report.delivered {
            log.write(format!("Delivered: {}", file.display()));
        }
        let waiting = report.delivery_error.map(|error| {
            let reason = unreachable.unwrap_or_else(|| explain(&error));
            (report.waiting.len(), reason)
        });
        match &waiting {
            Some((count, reason)) => log.write(format!(
                "Warning: cannot write to {configured}: {reason}. {count} file(s) wait for the next run."
            )),
            None => {
                if let Some(program) = config.program.as_ref().filter(|_| self.may_start_programs) {
                    match platform::start(program, &config.program_arguments) {
                        Ok(()) => log.write(format!("Started: {program}")),
                        Err(error) => {
                            log.write(format!("Warning: cannot start {program}: {error}"));
                        }
                    }
                }
            }
        }
        Ok(Outcome {
            delivered: report.delivered,
            waiting,
        })
    }
}

fn find(
    ini: Option<PathBuf>,
    account: &Account,
    data_folder: &Path,
    log: &mut Log,
) -> Result<(Settings, bool, Registration, Inventory), Error> {
    let settings = Settings::load(ini, account.is_system())?;
    let config = &settings.config;
    match &settings.file {
        Some(file) => log.write(format!("Settings: {}", file.display())),
        None => log.write("Settings: none found, using the defaults"),
    }

    // As SYSTEM, a settings file that users can edit must not start programs.
    let may_start_programs =
        !account.is_system() || settings.file.as_deref().is_some_and(platform::is_protected);
    let wants_programs = config.program.is_some() || config.oracle_check != OracleCheck::Off;
    if wants_programs && !may_start_programs {
        log.write("Warning: ignoring program and opatch_check, because the settings are not in Program Files.");
    }
    let oracle_check = if may_start_programs {
        config.oracle_check
    } else {
        OracleCheck::Off
    };

    // Publishing reports a damaged state; here it only means "no old values".
    let previous = State::load(data_folder).ok().flatten();
    let mut inventory = platform::inventory(
        account,
        previous.as_ref(),
        oracle_check,
        data_folder,
        |warning| log.write(format!("Warning: {warning}")),
    )?;
    let assigned = match settings.prefill_file().map(fs::read) {
        Some(Ok(file)) => prefill::find(&file, &inventory.hardware),
        Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => {
            log.write(format!("Warning: cannot read default.csv: {error}"));
            None
        }
        _ => None,
    };
    let assigned = assigned.unwrap_or_default();
    // From the most to the least authoritative source.
    let sources = [
        // Typed values replace the previous ones even where a field was emptied.
        platform::remembered_registration(account)
            .or_else(|| previous.map(|state| state.registration)),
        config
            .previous_data
            .as_ref()
            .and_then(|folder| legacy_registration(Path::new(folder))),
    ];
    inventory.registration = sources
        .into_iter()
        .fold(assigned.clone(), |values, source| {
            prefill::merge(Some(values), source)
        });
    log.write(format!(
        "Found {} programs and {} updates",
        inventory.software.len(),
        inventory.patches.len()
    ));
    Ok((settings, may_start_programs, assigned, inventory))
}

fn explain(error: &io::Error) -> String {
    /// EPERM, with which macOS protects shared folders from new programs.
    const NOT_PERMITTED: i32 = 1;
    if cfg!(target_os = "macos") && error.raw_os_error() == Some(NOT_PERMITTED) {
        "macOS does not allow it yet; turn on Network Volumes for AssetScan and assetscan-agent in \
         System Settings > Privacy & Security > Files and Folders"
            .into()
    } else {
        error.to_string()
    }
}

/// Applies prefix and padding to the number.
fn complete(config: &Config, mut values: Registration, log: &mut Log) -> Registration {
    if values.hardware_no.is_empty() {
        log.write("Note: this computer has no management number yet.");
        return values;
    }
    match config.complete_hardware_no(&values.hardware_no) {
        Ok(number) => values.hardware_no = number,
        Err(error) => log.write(format!("Warning: \"{}\": {error}", values.hardware_no)),
    }
    values
}

/// Values from the newest file that an earlier tool left on this computer. The files
/// are named after their time.
fn legacy_registration(folder: &Path) -> Option<Registration> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|end| end == "dat"))
        .collect();
    files.sort();
    files.iter().rev().find_map(|file| {
        let metadata = fs::symlink_metadata(file).ok()?;
        if !metadata.is_file() || metadata.len() > MAX_LEGACY_BYTES {
            return None;
        }
        legacy::registration(&fs::read(file).ok()?)
    })
}
