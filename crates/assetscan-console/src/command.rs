//! Reports without the window, for scheduled tasks.

use std::path::{Path, PathBuf};

use assetscan_agent::platform;

use crate::discover::{Progress, discover};
use crate::reconcile::{age_in_days, reconcile};
use crate::settings::Settings;
use crate::{inbox, ranges, report};

pub const VERSION: &str = concat!("AssetScan Console ", env!("CARGO_PKG_VERSION"));

pub const USAGE: &str = "\
AssetScan Console - inventory of the network

  report --out <folder> [--inbox <folder>]
      Write report.xlsx and report.html.

  scan --out <folder> [--inbox <folder>] [--range <network>]
      Also search the network, for example --range 192.168.1.0/24.

Without --inbox and --range, the settings of the window apply.
--version shows the version.";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Command {
    scan: bool,
    out: PathBuf,
    inbox: Option<String>,
    range: Option<String>,
}

pub fn parse(arguments: &[String]) -> Result<Command, String> {
    let mut arguments = arguments.iter();
    let mut command = Command {
        scan: match arguments.next().map(String::as_str) {
            Some("report") => false,
            Some("scan") => true,
            _ => return Err(USAGE.into()),
        },
        ..Command::default()
    };
    while let Some(name) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| format!("{name} needs a value"))?
            .clone();
        match name.as_str() {
            "--out" => command.out = value.into(),
            "--inbox" => command.inbox = Some(value),
            "--range" if command.scan => command.range = Some(value),
            _ => return Err(format!("Unknown option: {name}")),
        }
    }
    if command.out == Path::new("") {
        return Err("--out is missing".into());
    }
    Ok(command)
}

/// Returns a short summary.
pub fn run(command: Command) -> Result<String, String> {
    let settings = Settings::load()?;
    let folder = command.inbox.unwrap_or(settings.inbox);
    if folder.is_empty() {
        return Err("--inbox is missing".into());
    }
    let explain = |error: &dyn std::fmt::Display| format!("{folder}: {error}");
    let path = platform::open_destination(&folder, false).map_err(|e| explain(&e))?;
    let inbox = inbox::load(&path).map_err(|error| explain(&error))?;
    let products = inbox::products(&inbox.computers);
    let today = platform::now();

    let found = if command.scan {
        let ranges = command.range.unwrap_or(settings.ranges);
        let addresses = ranges::parse(&ranges).map_err(|error| error.to_string())?;
        let devices = discover(&addresses, &Progress::default());
        let stale_days = i64::from(settings.stale_days);
        Some(reconcile(
            &devices,
            &inbox.computers,
            &settings.ignored,
            |computer| age_in_days(computer.file.collected_at, today) > stale_days,
        ))
    } else {
        None
    };
    report::write(&command.out, &inbox, &products, found.as_deref(), today)
        .map_err(|error| format!("{}: {error}", command.out.display()))?;
    Ok(match found {
        Some(found) => report::summary(&found, &inbox.computers),
        None => format!("{} computers", inbox.computers.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_options() {
        let parse_text = |line: &str| {
            let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            parse(&words)
        };
        let command = parse_text("scan --range 10.0.0.0/24 --out x --inbox y").unwrap();
        assert!(command.scan);
        assert_eq!(command.range.as_deref(), Some("10.0.0.0/24"));
        for bad in [
            "",
            "x",
            "report",
            "report --out",
            "report --out x --range y",
        ] {
            assert!(parse_text(bad).is_err(), "{bad}");
        }
    }
}
