//! Installed apps and system updates.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use assetscan_core::model::{Patch, Software};
use serde::Deserialize;

use crate::Error;

const HISTORY: &str = "/Library/Receipts/InstallHistory.plist";
/// Folders inside `Applications` that group apps.
const MAX_DEPTH: usize = 3;

/// Apps for everyone and those of the user. Apps that belong to macOS itself
/// are left out, like the parts of Windows on a Windows computer.
pub fn installed(home: &Path) -> Vec<Software> {
    let places = [
        (PathBuf::from("/Applications"), "macOS/All users"),
        (home.join("Applications"), "macOS/User"),
    ];
    places
        .iter()
        .flat_map(|(folder, scope)| {
            let mut found = Vec::new();
            find(folder, MAX_DEPTH, &mut found);
            found.into_iter().map(|app| read(&app, scope))
        })
        .collect()
}

fn find(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    for path in paths {
        if path.extension().is_some_and(|end| end == "app") {
            found.push(path);
        } else if depth > 1 && path.is_dir() && !path.is_symlink() {
            find(&path, depth - 1, found);
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Info {
    #[serde(rename = "CFBundleIdentifier")]
    identifier: String,
    #[serde(rename = "CFBundleShortVersionString")]
    version: String,
    #[serde(rename = "CFBundleVersion")]
    build: String,
}

fn read(app: &Path, scope: &str) -> Software {
    // An app that cannot be read is installed nevertheless.
    let info = info(app).unwrap_or_default();
    let name = app.file_stem().unwrap_or_default().to_string_lossy();
    let vendor = if info.identifier.starts_with("com.apple.") {
        "Apple Inc.".to_owned()
    } else {
        signer(app).unwrap_or_default()
    };
    Software {
        name: name.into_owned(),
        vendor,
        version: if info.version.is_empty() {
            info.build
        } else {
            info.version
        },
        scope: scope.to_owned(),
        registry_key: info.identifier,
        ..Software::default()
    }
}

fn info(app: &Path) -> Option<Info> {
    let own = app.join("Contents/Info.plist");
    let file = if own.is_file() {
        own
    } else {
        // An iPhone or iPad app is wrapped into a second bundle.
        fs::read_dir(app.join("Wrapper"))
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.path().join("Info.plist")))
            .find(|file| file.is_file())?
    };
    plist::from_file(file).ok()
}

/// The company that signed the app. Apps from the App Store are signed by
/// Apple and do not reveal it.
fn signer(app: &Path) -> Option<String> {
    let output = Command::new("/usr/bin/codesign")
        .args(["--display", "--verbose=2"])
        .arg(app)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    signer_name(&String::from_utf8_lossy(&output.stderr))
}

fn signer_name(details: &str) -> Option<String> {
    let name = details
        .lines()
        .find_map(|line| line.strip_prefix("Authority=Developer ID Application: "))?;
    // The team identifier follows in brackets.
    let name = name.rsplit_once(" (").map_or(name, |(name, _)| name);
    Some(name.to_owned())
}

/// Updates that macOS installed itself, each in its newest version.
pub fn system_updates() -> Result<Vec<Patch>, Error> {
    updates(&fs::read(HISTORY)?)
}

fn updates(history: &[u8]) -> Result<Vec<Patch>, Error> {
    #[derive(Deserialize)]
    struct Entry {
        #[serde(rename = "displayName", default)]
        name: String,
        #[serde(rename = "displayVersion", default)]
        version: String,
        #[serde(rename = "processName", default)]
        process: String,
        /// Set for the frequent updates of protection data.
        #[serde(rename = "contentType")]
        content: Option<String>,
    }
    let entries: Vec<Entry> = plist::from_bytes(history)?;
    let mut found: Vec<Patch> = Vec::new();
    for entry in entries {
        if entry.process != "softwareupdated" || entry.content.is_some() || entry.name.is_empty() {
            continue;
        }
        // The history is in order of time.
        found.retain(|patch| patch.name != entry.name);
        found.push(Patch {
            name: entry.name,
            parent: "macOS".into(),
            vendor: "Apple Inc.".into(),
            version: entry.version,
            ..Patch::default()
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_company_from_the_signature() {
        let details = "Identifier=com.google.Chrome\n\
            Authority=Developer ID Application: Google LLC (EQHXZ8M8AV)\n\
            Authority=Developer ID Certification Authority\n";
        assert_eq!(signer_name(details).as_deref(), Some("Google LLC"));
        assert_eq!(
            signer_name("Authority=Apple Mac OS Application Signing"),
            None
        );
    }

    #[test]
    fn finds_apps_but_not_those_inside_apps() {
        let home = tempfile::tempdir().unwrap();
        let apps = home.path().join("Applications");
        for (path, version) in [
            ("A.app", "1.2"),
            ("Tools/B.app", ""),
            ("A.app/Helpers/C.app", "9"),
        ] {
            let contents = apps.join(path).join("Contents");
            fs::create_dir_all(&contents).unwrap();
            let info = format!(
                "<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>com.apple.x</string>\
                 <key>CFBundleShortVersionString</key><string>{version}</string>\
                 <key>CFBundleVersion</key><string>77</string></dict></plist>"
            );
            fs::write(contents.join("Info.plist"), info).unwrap();
        }
        let mut found = Vec::new();
        find(&apps, MAX_DEPTH, &mut found);
        let software: Vec<Software> = found.iter().map(|app| read(app, "x")).collect();
        let short: Vec<_> = software
            .iter()
            .map(|s| (s.name.as_str(), s.version.as_str()))
            .collect();
        assert_eq!(short, [("A", "1.2"), ("B", "77")]);
        assert_eq!(software[0].vendor, "Apple Inc.");
    }

    #[test]
    fn keeps_the_newest_of_each_update() {
        let entry = |name: &str, version: &str, process: &str, more: &str| {
            format!(
                "<dict><key>displayName</key><string>{name}</string><key>displayVersion</key>\
                 <string>{version}</string><key>processName</key><string>{process}</string>{more}</dict>"
            )
        };
        let data = "<key>contentType</key><string>config-data</string>";
        let history = format!(
            "<plist version=\"1.0\"><array>{}{}{}{}</array></plist>",
            entry("Tools", "15.1", "softwareupdated", ""),
            entry("XProtect", "5", "softwareupdated", data),
            entry("Driver", "3", "installer", ""),
            entry("Tools", "15.3", "softwareupdated", ""),
        );
        let found = updates(history.as_bytes()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].name.as_str(), found[0].version.as_str()),
            ("Tools", "15.3")
        );
    }
}
