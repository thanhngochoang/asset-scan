//! Delivers a run to the shared folder.
//!
//! Files go to a local outbox first. An unreachable share therefore loses
//! neither the files nor the change flags; the next run delivers them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::changes;
use crate::config::Config;
use crate::export::{files, write_atomically};
use crate::model::Inventory;
use crate::software::{sort_patches, sort_software};
use crate::state::{State, StateError};

const OUTBOX: &str = "outbox";

#[derive(Debug)]
pub struct Report {
    pub delivered: Vec<PathBuf>,
    /// Files that stay in the outbox until the next run.
    pub waiting: Vec<PathBuf>,
    /// Why the first waiting file could not be delivered.
    pub delivery_error: Option<io::Error>,
    /// The earlier state could not be used, so no changes were reported.
    pub ignored_state: Option<StateError>,
}

/// Marks changes, writes the files, remembers the state and delivers.
///
/// An error means that nothing was recorded and the run can be repeated.
pub fn publish(
    mut inventory: Inventory,
    config: &Config,
    data_folder: &Path,
    destination: &Path,
) -> Result<Report, StateError> {
    let (previous, ignored_state) = match State::load(data_folder) {
        Ok(previous) => (previous, None),
        Err(error) => (None, Some(error)),
    };
    sort_software(&mut inventory.software);
    sort_patches(&mut inventory.patches);
    changes::mark(&mut inventory, previous.as_ref());

    let outbox = data_folder.join(OUTBOX);
    fs::create_dir_all(&outbox)?;
    let files = files(&inventory, config)?;
    if files.iter().any(|file| outbox.join(&file.name).exists()) {
        // Overwriting would lose changes that nobody has received yet.
        let error = io::Error::new(
            io::ErrorKind::AlreadyExists,
            "files of another run in the same second are still waiting",
        );
        return Err(error.into());
    }
    for file in files {
        write_atomically(&outbox.join(&file.name), &file.content)?;
    }
    State::of(&inventory).save(data_folder)?;

    let mut report = Report {
        delivered: Vec::new(),
        waiting: Vec::new(),
        delivery_error: None,
        ignored_state,
    };
    deliver(&outbox, destination, &mut report)?;
    Ok(report)
}

fn deliver(outbox: &Path, destination: &Path, report: &mut Report) -> io::Result<()> {
    let mut files: Vec<PathBuf> = fs::read_dir(outbox)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()?;
    files.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "xlsx" || extension == "csv")
    });
    files.sort();

    for source in files {
        let Some(name) = source.file_name() else {
            continue;
        };
        let target = destination.join(name);
        // After one failure the share is taken to be unreachable.
        let result = if report.delivery_error.is_none() {
            fs::read(&source).and_then(|content| write_atomically(&target, &content))
        } else {
            report.waiting.push(source);
            continue;
        };
        match result {
            Ok(()) => {
                // A copy that stays behind is only delivered once more.
                let _ = fs::remove_file(&source);
                report.delivered.push(target);
            }
            Err(error) => {
                report.delivery_error = Some(error);
                report.waiting.push(source);
            }
        }
    }
    Ok(())
}
