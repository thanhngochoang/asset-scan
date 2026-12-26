//! `AssetScan.ini`, the settings file.

use std::collections::HashMap;

use crate::model::INPUT_COUNT;
use crate::text::decode;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OutputFormat {
    /// One workbook for each run.
    #[default]
    Excel,
    /// Two files for each run, for existing importers.
    Csv,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HeaderLanguage {
    #[default]
    English,
    /// Column names and categories that some existing importers expect.
    Japanese,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// Label from the settings file; `None` means the built-in one.
    pub label: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OracleCheck {
    #[default]
    Off,
    On,
    /// Also keeps the raw `opatch` output for inspection.
    KeepOutput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub hardware_no: Field,
    pub inputs: [Field; INPUT_COUNT],
    pub hardware_no_prefix: String,
    /// Zero means that the number is not padded or checked.
    pub hardware_no_digits: usize,
    /// Folder with `.dat` files of an earlier tool, to take the number from.
    pub previous_data: Option<String>,
    /// Folder that receives the files; `None` means the current one.
    pub output_path: Option<String>,
    pub format: OutputFormat,
    pub headers: HeaderLanguage,
    /// Program to start after a successful run.
    pub program: Option<String>,
    pub program_arguments: String,
    pub oracle_check: OracleCheck,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("[{section}] {key}: \"{value}\" is not valid; expected {expected}")]
    Invalid {
        section: &'static str,
        key: &'static str,
        value: String,
        expected: &'static str,
    },
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HardwareNoError {
    #[error("Enter a management number.")]
    Empty,
    #[error("The management number must contain digits only.")]
    NotNumeric,
    #[error("The management number can have at most {0} digits.")]
    TooLong(usize),
}

impl Default for Config {
    fn default() -> Self {
        Self::parse(b"").expect("an empty file is valid")
    }
}

impl Config {
    pub fn parse(bytes: &[u8]) -> Result<Self, ConfigError> {
        let ini = Ini::parse(&decode(bytes));
        let field = |label_key: &str, input_key: &str| Field {
            label: ini.get("form", label_key).map(|label| match label {
                "[none]" => String::new(),
                other => other.to_owned(),
            }),
            enabled: ini.get("form", input_key) != Some("[invalid]"),
        };
        Ok(Self {
            hardware_no: field("label_hardware_no", "input_hardware_no"),
            inputs: std::array::from_fn(|i| {
                field(&format!("label{}", i + 1), &format!("input{}", i + 1))
            }),
            hardware_no_prefix: ini.owned("input", "hardware_no_prefix"),
            hardware_no_digits: match ini.get("input", "hardware_no_digits") {
                None => 0,
                Some(value) => value
                    .parse()
                    .ok()
                    .filter(|digits| *digits <= 64)
                    .ok_or_else(|| ConfigError::Invalid {
                        section: "input",
                        key: "hardware_no_digits",
                        value: value.to_owned(),
                        expected: "a number from 0 to 64",
                    })?,
            },
            previous_data: ini.get("input", "previous_data").map(str::to_owned),
            output_path: ini.get("output", "path").map(str::to_owned),
            format: match ini.get("output", "format") {
                None => OutputFormat::default(),
                Some(value) if value.eq_ignore_ascii_case("excel") => OutputFormat::Excel,
                Some(value) if value.eq_ignore_ascii_case("csv") => OutputFormat::Csv,
                Some(value) => {
                    return Err(ConfigError::Invalid {
                        section: "output",
                        key: "format",
                        value: value.to_owned(),
                        expected: "excel or csv",
                    });
                }
            },
            headers: match ini.get("output", "headers") {
                None => HeaderLanguage::default(),
                Some(value) if value.eq_ignore_ascii_case("japanese") => HeaderLanguage::Japanese,
                Some(value) if value.eq_ignore_ascii_case("english") => HeaderLanguage::English,
                Some(value) => {
                    return Err(ConfigError::Invalid {
                        section: "output",
                        key: "headers",
                        value: value.to_owned(),
                        expected: "english or japanese",
                    });
                }
            },
            program: ini.get("output", "program").map(str::to_owned),
            program_arguments: ini.owned("output", "arguments"),
            oracle_check: match ini.get("output", "opatch_check") {
                None | Some("0") => OracleCheck::Off,
                Some("1") => OracleCheck::On,
                Some("2") => OracleCheck::KeepOutput,
                Some(value) => {
                    return Err(ConfigError::Invalid {
                        section: "output",
                        key: "opatch_check",
                        value: value.to_owned(),
                        expected: "0, 1 or 2",
                    });
                }
            },
        })
    }

    /// Applies the configured prefix and zero padding to a typed number.
    pub fn complete_hardware_no(&self, typed: &str) -> Result<String, HardwareNoError> {
        let typed = typed.trim();
        if typed.is_empty() {
            return Err(HardwareNoError::Empty);
        }
        let prefix = &self.hardware_no_prefix;
        let number = typed.strip_prefix(prefix.as_str()).unwrap_or(typed);
        let digits = self.hardware_no_digits;
        if digits > 0 {
            if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HardwareNoError::NotNumeric);
            }
            if number.len() > digits {
                return Err(HardwareNoError::TooLong(digits));
            }
        }
        Ok(format!("{prefix}{number:0>digits$}"))
    }
}

/// Sets `[output] path` in the text of a settings file and keeps the rest.
pub fn set_output_path(ini: &str, path: &str) -> String {
    let setting = format!("path={path}\r\n");
    let mut in_output = false;
    let mut written = false;
    let mut result = String::new();
    for line in ini.lines() {
        let trimmed = line.trim();
        let is_path = trimmed
            .split_once('=')
            .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case("path"));
        if in_output && is_path {
            continue;
        }
        result.push_str(line);
        result.push_str("\r\n");
        if let Some(name) = trimmed.strip_prefix('[') {
            let name = name.split(']').next().unwrap_or(name).trim();
            in_output = name.eq_ignore_ascii_case("output");
            if in_output && !written {
                result.push_str(&setting);
                written = true;
            }
        }
    }
    if !written {
        result.push_str("[output]\r\n");
        result.push_str(&setting);
    }
    result
}

/// Reads values the way `GetPrivateProfileString` does.
struct Ini(HashMap<(String, String), String>);

impl Ini {
    fn parse(text: &str) -> Self {
        let mut values = HashMap::new();
        let mut section = String::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[') {
                section = name.split(']').next().unwrap_or(name).trim().to_lowercase();
            } else if let Some((key, value)) = line.split_once('=') {
                let value = value.trim();
                let unquoted = ['"', '\'']
                    .iter()
                    .find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote))
                    .unwrap_or(value);
                values
                    .entry((section.clone(), key.trim().to_lowercase()))
                    .or_insert_with(|| unquoted.to_owned());
            }
        }
        Self(values)
    }

    /// An empty value counts as missing.
    fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.0
            .get(&(section.to_owned(), key.to_owned()))
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    fn owned(&self, section: &str, key: &str) -> String {
        self.get(section, key).unwrap_or_default().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_only_the_output_path() {
        let ini = "[form]\nlabel1=Floor\npath=x\n[Output]\nPath =\nheaders=japanese\nformat=CSV\n";
        let changed = set_output_path(ini, r"\\server\inventory");
        let config = Config::parse(changed.as_bytes()).unwrap();
        assert_eq!(config.output_path.as_deref(), Some(r"\\server\inventory"));
        assert_eq!(config.headers, HeaderLanguage::Japanese);
        assert_eq!(config.format, OutputFormat::Csv);
        assert_eq!(config.inputs[0].label.as_deref(), Some("Floor"));
        assert_eq!(set_output_path(&changed, r"\\server\inventory"), changed);
    }

    #[test]
    fn an_empty_file_gives_the_defaults() {
        let config = Config::default();
        assert!(config.hardware_no.enabled);
        assert_eq!(config.output_path, None);
        assert_eq!(config.headers, HeaderLanguage::English);
        assert_eq!(config.format, OutputFormat::Excel);
        assert_eq!(config.oracle_check, OracleCheck::Off);
    }

    #[test]
    fn reads_an_existing_shift_jis_file() {
        let text = "; comment\r\n[Form]\r\nLabel1=部署\r\nlabel2=[none]\r\ninput3=[invalid]\r\n\
                    [output]\r\npath = \"\\\\server\\inventory\"\r\nprogram=\r\nopatch_check=2\r\nheaders=English\r\n";
        let config = Config::parse(&encoding_rs::SHIFT_JIS.encode(text).0).unwrap();
        assert_eq!(config.inputs[0].label.as_deref(), Some("部署"));
        assert_eq!(config.inputs[1].label.as_deref(), Some(""));
        assert_eq!(config.inputs[3].label, None);
        assert!(!config.inputs[2].enabled);
        assert_eq!(config.output_path.as_deref(), Some(r"\\server\inventory"));
        assert_eq!(config.program, None);
        assert_eq!(config.oracle_check, OracleCheck::KeepOutput);
        assert_eq!(config.headers, HeaderLanguage::English);
    }

    #[test]
    fn explains_an_invalid_setting() {
        let error = Config::parse(b"[output]\nheaders=french").unwrap_err();
        assert_eq!(
            error.to_string(),
            "[output] headers: \"french\" is not valid; expected english or japanese"
        );
        assert!(Config::parse(b"[input]\nhardware_no_digits=x").is_err());
    }

    #[test]
    fn completes_the_management_number() {
        let config =
            Config::parse(b"[input]\nhardware_no_prefix=PC-\nhardware_no_digits=5").unwrap();
        assert_eq!(config.complete_hardware_no("42").unwrap(), "PC-00042");
        assert_eq!(config.complete_hardware_no(" PC-42 ").unwrap(), "PC-00042");
        assert_eq!(
            config.complete_hardware_no(" "),
            Err(HardwareNoError::Empty)
        );
        assert_eq!(
            config.complete_hardware_no("4x"),
            Err(HardwareNoError::NotNumeric)
        );
        assert_eq!(
            config.complete_hardware_no("123456"),
            Err(HardwareNoError::TooLong(5))
        );
        assert_eq!(
            Config::default().complete_hardware_no("abc").unwrap(),
            "abc"
        );
    }
}
