//! `default.csv`: registration values prepared centrally for known computers.
//!
//! Columns: serial, computer name, IP address, MAC address, management number
//! and the six inputs. An empty identifier matches any computer, but at least
//! one has to be filled in.

use crate::model::{Hardware, Registration};
use crate::text::decode;

/// Returns the values of the first row that describes this computer.
pub fn find(file: &[u8], hardware: &Hardware) -> Option<Registration> {
    let text = decode(file);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    reader.records().filter_map(Result::ok).find_map(|record| {
        let cell = |index: usize| record.get(index).unwrap_or_default();
        let identifiers = [
            (cell(0).to_owned(), hardware.serial.clone()),
            (
                cell(1).to_lowercase(),
                hardware.computer_name.to_lowercase(),
            ),
            (cell(2).to_owned(), hardware.ip_address.clone()),
            (normal_mac(cell(3)), normal_mac(&hardware.mac_address)),
        ];
        let mut wanted = identifiers
            .iter()
            .filter(|(row, _)| !row.is_empty())
            .peekable();
        let matches = wanted.peek().is_some() && wanted.all(|(row, actual)| row == actual);
        matches.then(|| Registration {
            hardware_no: cell(4).to_owned(),
            inputs: std::array::from_fn(|i| cell(5 + i).to_owned()),
        })
    })
}

/// Fills the gaps of the prepared values with those of the previous run.
pub fn merge(prepared: Option<Registration>, previous: Option<Registration>) -> Registration {
    let prepared = prepared.unwrap_or_default();
    let previous = previous.unwrap_or_default();
    let pick = |new: String, old: String| if new.is_empty() { old } else { new };
    let mut old_inputs = previous.inputs.into_iter();
    Registration {
        hardware_no: pick(prepared.hardware_no, previous.hardware_no),
        inputs: prepared
            .inputs
            .map(|new| pick(new, old_inputs.next().unwrap_or_default())),
    }
}

fn normal_mac(mac: &str) -> String {
    mac.replace([':', '-'], "").to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
serial,computer,ip,mac,no,1,2,3,4,5,6
SERIAL01,PC01,192.0.2.1,FFFFFFFFFFF1,10001,a,b,c,d,e,f
SERIAL02,,,,10002
,pc04,,,10004,,,,,,
,,,ff:ff:ff:ff:ff:f6,10006,,,,,,
,,,,99999,,,,,,
";

    fn number(serial: &str, name: &str, ip: &str, mac: &str) -> Option<String> {
        let hardware = Hardware {
            serial: serial.into(),
            computer_name: name.into(),
            ip_address: ip.into(),
            mac_address: mac.into(),
            ..Hardware::default()
        };
        find(FILE.as_bytes(), &hardware).map(|found| found.hardware_no)
    }

    #[test]
    fn matches_on_the_filled_identifiers() {
        let all = number("SERIAL01", "pc01", "192.0.2.1", "FFFFFFFFFFF1");
        assert_eq!(all.as_deref(), Some("10001"));
        assert_eq!(number("SERIAL02", "X", "", "").as_deref(), Some("10002"));
        assert_eq!(number("X", "PC04", "", "").as_deref(), Some("10004"));
        assert_eq!(
            number("X", "Y", "", "FFFFFFFFFFF6").as_deref(),
            Some("10006")
        );
    }

    #[test]
    fn one_wrong_identifier_rules_a_row_out() {
        assert_eq!(
            number("SERIAL01", "pc01", "192.0.2.9", "FFFFFFFFFFF1"),
            None
        );
    }

    #[test]
    fn a_row_without_identifiers_never_matches() {
        assert_eq!(number("X", "Y", "Z", "W"), None);
    }

    #[test]
    fn previous_values_fill_the_gaps() {
        let mut prepared = Registration::default();
        prepared.inputs[0] = "new".into();
        let mut previous = Registration {
            hardware_no: "1".into(),
            ..Registration::default()
        };
        previous.inputs[0] = "old".into();
        previous.inputs[5] = "kept".into();
        let merged = merge(Some(prepared), Some(previous));
        assert_eq!(merged.hardware_no, "1");
        assert_eq!(merged.inputs[0], "new");
        assert_eq!(merged.inputs[5], "kept");
    }
}
