//! Reads the folder to which all computers send their files.
//!
//! Every computer can write there, so nothing in it is trusted: large files
//! are skipped and a damaged file never stops the others.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use assetscan_core::import::{self, Category, HardwareFile, SoftwareRow};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Two computers can have the same name and thereby the same file names. Among
/// this many of the newest reports, each of them appears.
const RECENT_REPORTS: usize = 6;

#[derive(Debug, Clone)]
pub struct Computer {
    pub file: HardwareFile,
    pub software: Vec<SoftwareRow>,
}

impl Computer {
    pub fn name(&self) -> &str {
        &self.file.hardware.computer_name
    }

    pub fn count(&self, category: Category) -> usize {
        let same = self.software.iter().filter(|row| row.category == category);
        same.count()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Inbox {
    /// Newest report of every computer, sorted by name.
    pub computers: Vec<Computer>,
    /// Files that could not be used, with the reason.
    pub problems: Vec<String>,
}

/// One product and the computers it is installed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub name: String,
    pub vendor: String,
    /// Each version with the indices of its computers.
    pub versions: BTreeMap<String, Vec<usize>>,
    /// Number of different computers.
    pub computers: usize,
}

#[derive(Default)]
struct Files {
    /// Path by time; the times sort like text.
    hardware: BTreeMap<String, PathBuf>,
    software: BTreeMap<String, PathBuf>,
}

pub fn load(folder: &Path) -> io::Result<Inbox> {
    let mut owners: BTreeMap<String, Files> = BTreeMap::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Some(parts) = import::file_name(name) {
            let files = owners.entry(parts.owner.to_owned()).or_default();
            let kind = if parts.is_hardware {
                &mut files.hardware
            } else {
                &mut files.software
            };
            kind.insert(parts.time.to_owned(), path);
        }
    }

    let mut problems = Vec::new();
    // A computer can appear under several file names, for example when an
    // earlier tool put a number in front that changed later.
    let mut newest: BTreeMap<String, Computer> = BTreeMap::new();
    for files in owners.into_values() {
        for (file, time) in recent_hardware(&files, &mut problems) {
            let hardware = &file.hardware;
            let key = format!(
                "{}\n{}",
                hardware.computer_name.to_lowercase(),
                hardware.serial
            );
            let is_newer = newest
                .get(&key)
                .is_none_or(|known| known.file.collected_at < file.collected_at);
            if is_newer {
                let software = read_software(&files, time, &mut problems);
                newest.insert(key, Computer { file, software });
            }
        }
    }
    Ok(Inbox {
        computers: newest.into_values().collect(),
        problems,
    })
}

/// Reads the newest hardware files, newest first, each with its time.
fn recent_hardware<'a>(
    files: &'a Files,
    problems: &mut Vec<String>,
) -> Vec<(HardwareFile, &'a str)> {
    let mut found = Vec::new();
    for (time, path) in files.hardware.iter().rev() {
        let file = read(path).and_then(|bytes| {
            import::hardware(&bytes).map_err(|error| describe(path, &error.to_string()))
        });
        match file {
            Ok(file) => found.push((file, time.as_str())),
            Err(problem) => problems.push(problem),
        }
        if found.len() == RECENT_REPORTS {
            break;
        }
    }
    found
}

/// Reads the software file of the same run, which has the same time.
fn read_software(files: &Files, time: &str, problems: &mut Vec<String>) -> Vec<SoftwareRow> {
    let Some(path) = files.software.get(time) else {
        if let Some(path) = files.hardware.get(time) {
            problems.push(describe(path, "its software file is missing"));
        }
        return Vec::new();
    };
    read(path)
        .and_then(|bytes| {
            import::software(&bytes).map_err(|error| describe(path, &error.to_string()))
        })
        .unwrap_or_else(|problem| {
            problems.push(problem);
            Vec::new()
        })
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = fs::symlink_metadata(path).map_err(|e| describe(path, &e.to_string()))?;
    if !metadata.is_file() {
        return Err(describe(path, "not a normal file"));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(describe(path, "too large"));
    }
    fs::read(path).map_err(|error| describe(path, &error.to_string()))
}

fn describe(path: &Path, problem: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("{name}: {problem}")
}

/// Installed products, without updates and operating systems.
pub fn products(computers: &[Computer]) -> Vec<Product> {
    let mut products: BTreeMap<String, Product> = BTreeMap::new();
    for (index, computer) in computers.iter().enumerate() {
        for row in &computer.software {
            if row.category != Category::Application || row.name.is_empty() {
                continue;
            }
            let product = products
                .entry(row.name.to_lowercase())
                .or_insert_with(|| Product {
                    name: row.name.clone(),
                    vendor: String::new(),
                    versions: BTreeMap::new(),
                    computers: 0,
                });
            if product.vendor.is_empty() {
                product.vendor.clone_from(&row.vendor);
            }
            let users = product.versions.entry(row.version.clone()).or_default();
            // 32-bit and 64-bit editions share one name.
            if users.last() != Some(&index) {
                users.push(index);
            }
        }
    }
    let mut products: Vec<Product> = products.into_values().collect();
    for product in &mut products {
        let mut users: Vec<usize> = product.versions.values().flatten().copied().collect();
        users.sort_unstable();
        users.dedup();
        product.computers = users.len();
    }
    products
}

#[cfg(test)]
pub(crate) mod tests {
    use assetscan_core::config::Config;
    use assetscan_core::export::csv_files;
    use assetscan_core::model::{
        ChangeFlag, Hardware, Inventory, Registration, Software, Timestamp,
    };

    use super::*;

    /// Writes the files of one run, as the agent does.
    pub(crate) fn report(
        folder: &Path,
        number: &str,
        name: &str,
        day: u8,
        software: &[(&str, &str)],
    ) {
        let inventory = Inventory {
            registration: Registration {
                hardware_no: number.into(),
                ..Registration::default()
            },
            hardware: Hardware {
                computer_name: name.into(),
                serial: format!("S-{name}"),
                ip_address: "192.168.1.5".into(),
                mac_address: "001122334455".into(),
                os_name: "Windows 11 Pro (64bit)".into(),
                ..Hardware::default()
            },
            hardware_change: ChangeFlag::None,
            software: software
                .iter()
                .map(|(name, version)| Software {
                    name: (*name).into(),
                    version: (*version).into(),
                    vendor: "V".into(),
                    ..Software::default()
                })
                .collect(),
            patches: Vec::new(),
            collected_at: Timestamp {
                year: 2026,
                month: 12,
                day,
                hour: 9,
                minute: 0,
                second: 0,
            },
        };
        for file in csv_files(&inventory, &Config::default()) {
            fs::write(folder.join(file.name), file.content).unwrap();
        }
    }

    #[test]
    fn takes_the_newest_report_of_each_computer() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        report(folder, "", "DESK", 1, &[("Old", "1")]);
        report(
            folder,
            "PC-1",
            "DESK",
            3,
            &[("App", "2"), ("App", "2"), ("Zip", "1")],
        );
        report(folder, "PC-1", "DESK", 2, &[("Old", "1")]);
        report(folder, "PC-2", "LAPTOP", 1, &[("app", "1")]);
        // Damaged newest file, a foreign file and a missing partner.
        fs::write(folder.join("LAPTOP_HW_20261209090000.csv"), "x").unwrap();
        fs::write(folder.join("notes.txt"), "x").unwrap();

        let inbox = load(folder).unwrap();
        let names: Vec<_> = inbox.computers.iter().map(Computer::name).collect();
        assert_eq!(names, ["DESK", "LAPTOP"]);
        assert_eq!(inbox.computers[0].file.hardware_no, "PC-1");
        assert_eq!(inbox.computers[0].count(Category::Application), 3);
        assert_eq!(inbox.problems.len(), 1, "{:?}", inbox.problems);

        let products = products(&inbox.computers);
        let app = &products[0];
        assert_eq!((app.name.as_str(), app.computers), ("App", 2));
        assert_eq!(app.versions["2"], [0]);
        assert_eq!(app.versions["1"], [1]);
        assert_eq!(products.len(), 2);
    }

    #[test]
    fn tells_computers_with_the_same_name_apart() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        report(folder, "1", "MacBook-Pro", 1, &[("A", "1")]);
        report(folder, "2", "MacBook-Pro", 2, &[("B", "1")]);
        // The first one is another computer.
        for kind in ["HW", "SW"] {
            let file = folder.join(format!("MacBook-Pro_{kind}_20261201090000.csv"));
            let text = fs::read_to_string(&file).unwrap();
            fs::write(&file, text.replace("S-MacBook-Pro", "S-other")).unwrap();
        }
        let computers = load(folder).unwrap().computers;
        let mut found: Vec<_> = computers
            .iter()
            .map(|c| (c.file.hardware_no.as_str(), c.software[0].name.as_str()))
            .collect();
        found.sort_unstable();
        assert_eq!(found, [("1", "A"), ("2", "B")]);
    }
}
