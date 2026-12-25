//! Compares the devices on the network with the received inventories.

use std::collections::BTreeSet;

use assetscan_core::model::Timestamp;

use crate::discover::Device;
use crate::inbox::Computer;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// On the network, but it never sent an inventory.
    NoAgent,
    /// On the network, but its inventory is old.
    Stale,
    Covered,
    /// Marked by the administrator as something without software.
    Ignored,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoAgent => "No agent",
            Self::Stale => "Stale",
            Self::Covered => "Covered",
            Self::Ignored => "Ignored",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub device: Device,
    pub status: Status,
    /// Index of the matching computer.
    pub computer: Option<usize>,
    /// Only the IP address matches, which another device may have had before.
    pub is_uncertain: bool,
}

/// How a device is remembered in the list of ignored ones.
pub fn identity(device: &Device) -> String {
    if device.mac.is_empty() {
        device.ip.to_string()
    } else {
        device.mac.clone()
    }
}

pub fn reconcile(
    devices: &[Device],
    computers: &[Computer],
    ignored: &BTreeSet<String>,
    is_stale: impl Fn(&Computer) -> bool,
) -> Vec<Row> {
    let rows = devices.iter().map(|device| {
        let position = |matches: &dyn Fn(&Computer) -> bool| {
            let found = computers.iter().enumerate().filter(|(_, c)| matches(c));
            // Several can share an address over time; the newest is right.
            found
                .max_by_key(|(_, c)| c.file.collected_at)
                .map(|(index, _)| index)
        };
        let by_mac = || {
            let mac = &device.mac;
            position(&|c| !mac.is_empty() && c.file.hardware.mac_address.eq_ignore_ascii_case(mac))
        };
        let by_name = || position(&|c| same_name(&device.name, c.name()));
        let by_ip = || {
            let ip = device.ip.to_string();
            position(&|c| c.file.hardware.ip_address == ip)
        };
        let certain = by_mac().or_else(by_name);
        // A device with a name of its own is not the computer of another name.
        let computer = certain.or_else(|| device.name.is_empty().then(by_ip).flatten());
        let status = match computer {
            _ if ignored.contains(&identity(device)) => Status::Ignored,
            None => Status::NoAgent,
            Some(index) if is_stale(&computers[index]) => Status::Stale,
            Some(_) => Status::Covered,
        };
        Row {
            device: device.clone(),
            status,
            computer,
            is_uncertain: certain.is_none() && computer.is_some(),
        }
    });
    let mut rows: Vec<Row> = rows.collect();
    rows.sort_by_key(|row| (row.status, row.device.ip));
    rows
}

/// NetBIOS names end after 15 characters.
fn same_name(found: &str, reported: &str) -> bool {
    let found = found.to_lowercase();
    let reported = reported.to_lowercase();
    !found.is_empty()
        && (found == reported || (found.chars().count() == 15 && reported.starts_with(&found)))
}

/// Days between a report and today, judged by the calendar.
pub fn age_in_days(collected_at: Timestamp, today: Timestamp) -> i64 {
    day_number(today) - day_number(collected_at)
}

/// Days since the start of the year 0 in the Gregorian calendar.
fn day_number(time: Timestamp) -> i64 {
    // The year starts in March, so that leap days come last.
    let (year, month) = (i64::from(time.year), i64::from(time.month));
    let (year, month) = if month < 3 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + i64::from(time.day)
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;
    use crate::inbox;

    fn device(last: u8, mac: &str, name: &str) -> Device {
        Device {
            ip: Ipv4Addr::new(192, 168, 1, last),
            mac: mac.into(),
            name: name.into(),
            open_ports: Vec::new(),
            kind: "Unknown",
        }
    }

    #[test]
    fn matches_by_mac_then_name_then_address() {
        let folder = tempfile::tempdir().unwrap();
        inbox::tests::report(folder.path(), "1", "DESKTOP-LONGNAME-7", 1, &[]);
        let computers = inbox::load(folder.path()).unwrap().computers;
        let ignored = BTreeSet::from(["AABBCCDDEEFF".to_owned()]);
        let check = |device: Device| {
            let row = &reconcile(&[device], &computers, &ignored, |_| false)[0];
            (row.status, row.is_uncertain)
        };
        assert_eq!(
            check(device(9, "001122334455", "")),
            (Status::Covered, false)
        );
        assert_eq!(
            check(device(9, "0A", "desktop-longnam")),
            (Status::Covered, false)
        );
        assert_eq!(check(device(5, "0A", "")), (Status::Covered, true));
        assert_eq!(check(device(5, "0A", "printer")), (Status::NoAgent, false));
        assert_eq!(check(device(9, "0A", "")), (Status::NoAgent, false));
        assert_eq!(
            check(device(9, "AABBCCDDEEFF", "")),
            (Status::Ignored, false)
        );

        let row = &reconcile(
            &[device(9, "001122334455", "")],
            &computers,
            &ignored,
            |_| true,
        )[0];
        assert_eq!(row.status, Status::Stale);
    }

    #[test]
    fn counts_days_across_months_and_leap_years() {
        let day = |text: &str| Timestamp::parse(&format!("{text} 23:00:00")).unwrap();
        assert_eq!(age_in_days(day("2026/12/31"), day("2027/01/01")), 1);
        assert_eq!(age_in_days(day("2028/02/28"), day("2028/03/01")), 2);
        assert_eq!(age_in_days(day("2026/02/28"), day("2026/03/01")), 1);
        assert_eq!(age_in_days(day("2025/12/25"), day("2026/12/25")), 365);
    }
}
