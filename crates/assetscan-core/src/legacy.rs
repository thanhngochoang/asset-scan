//! Reads the registration from `.dat` files of an earlier inventory tool, so that
//! nobody has to type it again.
//!
//! The file is a sequence of strings. Each has a marker, its length including
//! the final zero, and that many UTF-16 units. Names and values alternate.

use crate::model::Registration;

const MARKER: u32 = 116;

/// Returns `None` when the file holds no registration.
pub fn registration(file: &[u8]) -> Option<Registration> {
    let mut found = Registration::default();
    let mut strings = Strings(file);
    while let Some(name) = strings.next() {
        // "++sw" and "++hf" end an entry and have no value.
        if name.starts_with("++") {
            continue;
        }
        let Some(value) = strings.next() else {
            break;
        };
        if name == "hw.HardwareNoValue" {
            found.hardware_no = value;
        } else if let Some(input) = name
            .strip_prefix("hw.Value")
            .and_then(|number| number.parse::<usize>().ok())
            .and_then(|number| found.inputs.get_mut(number.checked_sub(1)?))
        {
            *input = value;
        }
    }
    (found != Registration::default()).then_some(found)
}

struct Strings<'a>(&'a [u8]);

impl Strings<'_> {
    fn number(&mut self) -> Option<u32> {
        let (number, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*number))
    }
}

impl Iterator for Strings<'_> {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        if self.number()? != MARKER {
            return None;
        }
        let bytes = (self.number()? as usize).checked_mul(2)?;
        let (text, rest) = self.0.split_at_checked(bytes)?;
        self.0 = rest;
        let units: Vec<u16> = text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(strings: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for text in strings {
            let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
            bytes.extend(MARKER.to_le_bytes());
            bytes.extend((units.len() as u32).to_le_bytes());
            bytes.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        }
        bytes
    }

    #[test]
    fn finds_the_registration_behind_the_software() {
        let bytes = file(&[
            "sw.Name",
            "hw.Value1",
            "++sw",
            "hw.HardwareNoTitle",
            "番号",
            "hw.HardwareNoValue",
            "PC-7",
            "hw.Value1",
            "営業",
            "hw.Value6",
            "x",
            "hw.Value9",
            "ignored",
        ]);
        let found = registration(&bytes).unwrap();
        assert_eq!(found.hardware_no, "PC-7");
        assert_eq!(found.inputs[0], "営業");
        assert_eq!(found.inputs[5], "x");
    }

    #[test]
    fn survives_damaged_files() {
        let bytes = file(&["hw.HardwareNoValue", "PC-7"]);
        assert_eq!(registration(&bytes[..bytes.len() - 3]), None);
        assert_eq!(registration(b"garbage"), None);
        assert_eq!(registration(&[116, 0, 0, 0, 255, 255, 255, 255]), None);
    }
}
