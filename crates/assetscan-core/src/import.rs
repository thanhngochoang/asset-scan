//! Reads the CSV files back, whether written by this version or by an
//! earlier tool with the same layout.

use crate::model::{Hardware, Timestamp};
use crate::text::decode;

/// Category of an entry in the software file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Application,
    Hotfix,
    OperatingSystem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareFile {
    pub hardware_no: String,
    /// Label and value of the free-form fields.
    pub inputs: Vec<(String, String)>,
    pub hardware: Hardware,
    pub collected_at: Timestamp,
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftwareRow {
    pub name: String,
    pub category: Category,
    /// The product a hotfix belongs to.
    pub parent: String,
    pub vendor: String,
    pub version: String,
    pub change: String,
}

/// The parts of `<computer>_<kind>_<time>.csv`. Files of other tools can
/// have the management number in front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileName<'a> {
    /// Computer, in files of other tools with its number.
    pub owner: &'a str,
    pub is_hardware: bool,
    /// Sorts by time.
    pub time: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("the file has no data")]
    Empty,
    #[error("the column \"{0}\" is missing")]
    MissingColumn(&'static str),
    #[error("\"{0}\" is not a collection time")]
    InvalidTime(String),
    #[error("not a valid CSV file: {0}")]
    Malformed(String),
}

pub fn file_name(name: &str) -> Option<FileName<'_>> {
    let stem = name
        .strip_suffix(".csv")
        .or_else(|| name.strip_suffix(".CSV"))?;
    let (rest, time) = stem.rsplit_once('_')?;
    let (owner, kind) = rest.rsplit_once('_')?;
    let is_hardware = match kind {
        "HW" => true,
        "SW" => false,
        _ => return None,
    };
    let is_time = time.len() == 14 && time.bytes().all(|b| b.is_ascii_digit());
    is_time.then_some(FileName {
        owner,
        is_hardware,
        time,
    })
}

struct Table {
    headers: csv::StringRecord,
    rows: Vec<csv::StringRecord>,
}

impl Table {
    fn read(file: &[u8]) -> Result<Self, ImportError> {
        let text = decode(file);
        let mut records = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(text.as_bytes())
            .into_records()
            .map(|record| record.map_err(|error| ImportError::Malformed(error.to_string())));
        Ok(Self {
            headers: records.next().ok_or(ImportError::Empty)??,
            rows: records.collect::<Result<_, _>>()?,
        })
    }

    fn column(&self, japanese: &str, english: &'static str) -> Result<usize, ImportError> {
        self.headers
            .iter()
            .position(|header| header == japanese || header == english)
            .ok_or(ImportError::MissingColumn(english))
    }
}

pub fn hardware(file: &[u8]) -> Result<HardwareFile, ImportError> {
    let table = Table::read(file)?;
    let row = table.rows.first().ok_or(ImportError::Empty)?;
    let get = |japanese: &str, english: &'static str| -> Result<String, ImportError> {
        let column = table.column(japanese, english)?;
        Ok(row.get(column).unwrap_or_default().to_owned())
    };
    // The labels before the manufacturer are free text.
    let first_fixed = table.column("メーカー名", "Manufacturer")?;
    let inputs = (2..first_fixed)
        .map(|i| {
            let cell = |record: &csv::StringRecord| record.get(i).unwrap_or_default().to_owned();
            (cell(&table.headers), cell(row))
        })
        .collect();
    let time = get("実行日時", "Collected at")?;
    Ok(HardwareFile {
        hardware_no: row.get(0).unwrap_or_default().to_owned(),
        inputs,
        hardware: Hardware {
            manufacturer: get("メーカー名", "Manufacturer")?,
            model: get("型番", "Model")?,
            serial: get("シリアル", "Serial")?,
            computer_name: get("コンピュータ名", "Computer name")?,
            cpu: get("CPU", "CPU")?,
            cpu_count: get("CPU物理数", "CPU count")?,
            core_count: get("CPUコア数", "CPU cores")?,
            logical_processor_count: get("CPU論理プロセッサ数", "CPU logical processors")?,
            cpu_clock_mhz: get("CPUクロック数", "CPU clock (MHz)")?,
            cpu_sockets: get("CPUソケット数", "CPU sockets")?,
            memory_bytes: get("実装メモリ", "Memory (bytes)")?,
            disk_bytes: get("ディスク容量", "Disk capacity (bytes)")?,
            ip_address: get("IPアドレス", "IP address")?,
            mac_address: get("MACアドレス", "MAC address")?,
            os_name: get("OS", "OS")?,
            user_name: get("ログインID", "Login ID")?,
            is_virtual: get("仮想環境", "Virtual machine")? == "1",
        },
        collected_at: Timestamp::parse(&time).ok_or(ImportError::InvalidTime(time))?,
        changed: !get("更新フラグ", "Change")?.is_empty(),
    })
}

pub fn software(file: &[u8]) -> Result<Vec<SoftwareRow>, ImportError> {
    let table = Table::read(file)?;
    let name = table.column("インストール名称", "Name")?;
    let category = table.column("Hotfix区分", "Category")?;
    let parent = table.column("HotfixApp名称", "Patched product")?;
    let vendor = table.column("ベンダー", "Vendor")?;
    let version = table.column("バージョン", "Version")?;
    let change = table.column("更新フラグ", "Change")?;
    let rows = table.rows.iter().map(|row| {
        let cell = |column: usize| row.get(column).unwrap_or_default().to_owned();
        SoftwareRow {
            name: cell(name),
            category: match cell(category).as_str() {
                "HOTFIX" => Category::Hotfix,
                "OS" => Category::OperatingSystem,
                _ => Category::Application,
            },
            parent: cell(parent),
            vendor: cell(vendor),
            version: cell(version),
            change: cell(change),
        }
    });
    Ok(rows.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_file_names_apart() {
        let name = file_name("PC_1_DESK_TOP_HW_20220913164611.csv").unwrap();
        assert_eq!((name.owner, name.is_hardware), ("PC_1_DESK_TOP", true));
        assert_eq!(name.time, "20220913164611");
        assert!(!file_name("1_A_SW_20220913164611.csv").unwrap().is_hardware);
        for other in [
            "1_A_HF_20220913164611.csv",
            "report.csv",
            "1_A_HW_2022.csv",
            "x.txt",
        ] {
            assert_eq!(file_name(other), None, "{other}");
        }
    }

    #[test]
    fn explains_foreign_files() {
        assert_eq!(hardware(b""), Err(ImportError::Empty));
        assert_eq!(
            hardware(b"a,b\n1,2\n"),
            Err(ImportError::MissingColumn("Manufacturer"))
        );
    }
}
