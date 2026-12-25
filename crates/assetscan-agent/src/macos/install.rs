//! The daily run on a Mac: a launch agent of the current user.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use plist::Value;

use super::{home, output, personal_data, text};
use crate::settings::{FILE_NAME, PREFILL_FILE_NAME, Settings};
use crate::task::TimeOfDay;
use crate::{Error, LOG_NAME};

const LABEL: &str = "assetscan-agent.daily";
const PROGRAM_NAME: &str = "assetscan-agent";
const LAUNCHCTL: &str = "/bin/launchctl";
/// The computers must not all write at the same time.
const SPREAD_MINUTES: u32 = 120;

pub fn install(ini: Option<PathBuf>, time: TimeOfDay, show: fn(&str)) -> Result<(), Error> {
    let settings = Settings::load(ini, false)?;
    install_with(&settings, time)?;
    show(&format!("Runs every day within two hours after {time}"));
    show(&format!(
        "The first run has started; see {}",
        personal_data()?.join(LOG_NAME).display()
    ));
    Ok(())
}

pub fn request_install(settings: &Settings) -> Result<(), Error> {
    install_with(settings, TimeOfDay::NOON)
}

fn install_with(settings: &Settings, time: TimeOfDay) -> Result<(), Error> {
    let ini = settings.file.as_deref().ok_or(
        "AssetScan.ini was not found. Create it with an [output] path, or pass /ini <file>.",
    )?;
    let path = settings.config.output_path.as_deref();
    let path = path
        .ok_or("Set the output folder in AssetScan.ini:\n[output]\npath=\\\\server\\inventory")?;
    if !super::is_full_path(path) {
        return Err(format!("[output] path must be a full path, not \"{path}\"").into());
    }

    let folder = personal_data()?;
    let program = folder.join(PROGRAM_NAME);
    let source = std::env::current_exe()?.with_file_name(PROGRAM_NAME);
    stop();
    copy(&source, &program)?;
    copy(ini, &folder.join(FILE_NAME))?;
    if let Some(prefill) = settings.prefill_file().filter(|file| file.is_file()) {
        copy(&prefill, &folder.join(PREFILL_FILE_NAME))?;
    }

    let delay = std::process::id() % SPREAD_MINUTES;
    let file = agent_file()?;
    fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
    plist::to_file_xml(
        &file,
        &definition(&program, &folder.join(FILE_NAME), time, delay),
    )?;
    let file = file.to_string_lossy();
    output(LAUNCHCTL, &["bootstrap", &domain()?, &file])?;
    Ok(())
}

pub fn uninstall(show: fn(&str)) -> Result<(), Error> {
    stop();
    for file in [agent_file()?, personal_data()?.join(PROGRAM_NAME)] {
        match fs::remove_file(&file) {
            Ok(()) => show(&format!("Deleted {}", file.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("{}: {error}", file.display()).into()),
        }
    }
    show(&format!(
        "Settings and data are kept in {}",
        personal_data()?.display()
    ));
    Ok(())
}

pub fn is_installed() -> bool {
    agent_file().is_ok_and(|file| file.is_file())
}

fn agent_file() -> Result<PathBuf, Error> {
    Ok(home()?.join(format!("Library/LaunchAgents/{LABEL}.plist")))
}

fn domain() -> Result<String, Error> {
    Ok(format!("gui/{}", text("/usr/bin/id", &["-u"])?))
}

/// Fails harmlessly when nothing is installed yet.
fn stop() {
    if let Ok(domain) = domain() {
        let _ = output(LAUNCHCTL, &["bootout", &format!("{domain}/{LABEL}")]);
    }
}

/// A Mac that sleeps at the given time catches up when it wakes; one that is
/// switched off, when its user signs in.
fn definition(program: &Path, ini: &Path, time: TimeOfDay, delay: u32) -> Value {
    let text = |path: &Path| Value::String(path.to_string_lossy().into_owned());
    let minutes = (time.minutes() + delay) % (24 * 60);
    let at = [("Hour", minutes / 60), ("Minute", minutes % 60)];
    let entries = BTreeMap::from([
        ("Label", Value::String(LABEL.into())),
        (
            "ProgramArguments",
            Value::Array(vec![
                text(program),
                Value::String("/silent".into()),
                Value::String("/ini".into()),
                text(ini),
            ]),
        ),
        (
            "StartCalendarInterval",
            Value::Dictionary(
                at.into_iter()
                    .map(|(key, value)| (key.to_owned(), Value::Integer(value.into())))
                    .collect(),
            ),
        ),
        ("RunAtLoad", Value::Boolean(true)),
        ("ProcessType", Value::String("Background".into())),
    ]);
    Value::Dictionary(
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// Copies a file unless it already is the target.
fn copy(from: &Path, to: &Path) -> Result<(), Error> {
    if from.canonicalize().ok() == to.canonicalize().ok() && from.exists() {
        return Ok(());
    }
    // Replacing a program in place would invalidate its signature.
    let _ = fs::remove_file(to);
    fs::copy(from, to).map(drop).map_err(|error| {
        format!(
            "Cannot copy {} to {}: {error}",
            from.display(),
            to.display()
        )
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_is_valid_and_starts_the_agent() {
        let time = TimeOfDay::parse("23:30").unwrap();
        let program = Path::new("/Users/a & b/assetscan-agent");
        let value = definition(program, Path::new("/x/AssetScan.ini"), time, 45);
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.plist");
        plist::to_file_xml(&file, &value).unwrap();
        output("/usr/bin/plutil", &["-lint".as_ref(), file.as_os_str()]).unwrap();

        let read = value.as_dictionary().unwrap();
        let arguments = read["ProgramArguments"].as_array().unwrap();
        assert_eq!(
            arguments[0].as_string(),
            Some("/Users/a & b/assetscan-agent")
        );
        assert_eq!(arguments[1].as_string(), Some("/silent"));
        let at = read["StartCalendarInterval"].as_dictionary().unwrap();
        assert_eq!(at["Hour"].as_signed_integer(), Some(0));
        assert_eq!(at["Minute"].as_signed_integer(), Some(15));
    }
}
