//! Reads the files back: workbooks, and CSV files of this or an earlier tool.
//!
//! The files come from a folder that every computer can write to. Limits keep
//! a harmful workbook from filling the memory.

use std::io::{self, Cursor, Read};

use calamine::{DataRef, Reader, Xlsx};

use crate::export::{HARDWARE_SHEET, SOFTWARE_SHEET};
use crate::model::{Hardware, Timestamp};
use crate::text::decode;

/// Size of a workbook after unpacking.
const MAX_UNPACKED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;
const MAX_COLUMNS: usize = 64;
/// Cells can share a text, so that a small file can hold a lot of it.
const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// Hardware and software together.
    Workbook,
    HardwareCsv,
    SoftwareCsv,
}

/// The parts of `<computer>_<time>.xlsx` or `<computer>_<kind>_<time>.csv`.
/// CSV files of other tools can have the management number in front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileName<'a> {
    /// Computer, in files of other tools with its number.
    pub owner: &'a str,
    pub kind: FileKind,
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
    #[error("not a valid file: {0}")]
    Malformed(String),
    #[error("the file has too much content")]
    TooLarge,
}

pub fn file_name(name: &str) -> Option<FileName<'_>> {
    // Excel puts such a file next to a workbook that is open.
    if name.starts_with("~$") {
        return None;
    }
    let (stem, extension) = name.rsplit_once('.')?;
    let (rest, time) = stem.rsplit_once('_')?;
    let (owner, kind) = if extension.eq_ignore_ascii_case("xlsx") {
        (rest, FileKind::Workbook)
    } else if extension.eq_ignore_ascii_case("csv") {
        match rest.rsplit_once('_')? {
            (owner, "HW") => (owner, FileKind::HardwareCsv),
            (owner, "SW") => (owner, FileKind::SoftwareCsv),
            _ => return None,
        }
    } else {
        return None;
    };
    let is_time = time.len() == 14 && time.bytes().all(|b| b.is_ascii_digit());
    is_time.then_some(FileName { owner, kind, time })
}

struct Table {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    fn read_csv(file: &[u8]) -> Result<Self, ImportError> {
        let text = decode(file);
        let mut records = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(text.as_bytes())
            .into_records()
            .map(|record| {
                let record = record.map_err(malformed)?;
                Ok(record.iter().map(str::to_owned).collect())
            });
        Ok(Self {
            headers: records.next().ok_or(ImportError::Empty)??,
            rows: records.collect::<Result<_, _>>()?,
        })
    }

    fn read_sheet(book: &mut Xlsx<Cursor<&[u8]>>, name: &str) -> Result<Self, ImportError> {
        let mut cells = book.worksheet_cells_reader(name).map_err(malformed)?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut text_bytes = 0;
        while let Some(cell) = cells.next_cell().map_err(malformed)? {
            let (row, column) = cell.get_position();
            let (row, column) = (row as usize, column as usize);
            if row >= MAX_ROWS || column >= MAX_COLUMNS {
                return Err(ImportError::TooLarge);
            }
            let value = match cell.get_value() {
                DataRef::SharedString(text) => (*text).to_owned(),
                DataRef::String(text) => text.clone(),
                // Excel turns text into numbers when someone edits a cell.
                DataRef::Int(number) => number.to_string(),
                DataRef::Float(number) => number.to_string(),
                _ => continue,
            };
            text_bytes += value.len();
            if text_bytes > MAX_TEXT_BYTES {
                return Err(ImportError::TooLarge);
            }
            if rows.len() <= row {
                rows.resize_with(row + 1, Vec::new);
            }
            let cells = &mut rows[row];
            if cells.len() <= column {
                cells.resize_with(column + 1, String::new);
            }
            cells[column] = value;
        }
        if rows.is_empty() {
            return Err(ImportError::Empty);
        }
        let headers = rows.remove(0);
        Ok(Self { headers, rows })
    }

    /// Turns a list of names and values into one row with headers.
    fn into_single_row(self) -> Self {
        let (headers, values) = self
            .rows
            .into_iter()
            .map(|cells| {
                let mut cells = cells.into_iter();
                (
                    cells.next().unwrap_or_default(),
                    cells.next().unwrap_or_default(),
                )
            })
            .unzip();
        Self {
            headers,
            rows: vec![values],
        }
    }

    fn column(&self, japanese: &str, english: &'static str) -> Result<usize, ImportError> {
        self.headers
            .iter()
            .position(|header| header == japanese || header == english)
            .ok_or(ImportError::MissingColumn(english))
    }
}

fn malformed(error: impl std::fmt::Display) -> ImportError {
    ImportError::Malformed(error.to_string())
}

/// Reads both sheets of a workbook.
pub fn workbook(file: &[u8]) -> Result<(HardwareFile, Vec<SoftwareRow>), ImportError> {
    check_unpacked_size(file)?;
    let mut book: Xlsx<_> = Xlsx::new(Cursor::new(file)).map_err(malformed)?;
    let hardware = Table::read_sheet(&mut book, HARDWARE_SHEET)?.into_single_row();
    let software = Table::read_sheet(&mut book, SOFTWARE_SHEET)?;
    Ok((read_hardware(&hardware)?, read_software(&software)?))
}

/// Unpacks the file without keeping it, because the sizes that it states can
/// be wrong.
fn check_unpacked_size(file: &[u8]) -> Result<(), ImportError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(file)).map_err(malformed)?;
    let mut left = MAX_UNPACKED_BYTES;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(malformed)?;
        let size = io::copy(&mut entry.take(left + 1), &mut io::sink()).map_err(malformed)?;
        left = left.checked_sub(size).ok_or(ImportError::TooLarge)?;
    }
    Ok(())
}

pub fn hardware_csv(file: &[u8]) -> Result<HardwareFile, ImportError> {
    read_hardware(&Table::read_csv(file)?)
}

pub fn software_csv(file: &[u8]) -> Result<Vec<SoftwareRow>, ImportError> {
    read_software(&Table::read_csv(file)?)
}

fn read_hardware(table: &Table) -> Result<HardwareFile, ImportError> {
    let row = table.rows.first().ok_or(ImportError::Empty)?;
    let get = |japanese: &str, english: &'static str| -> Result<String, ImportError> {
        let column = table.column(japanese, english)?;
        Ok(cell(row, column))
    };
    // The labels before the manufacturer are free text.
    let first_fixed = table.column("メーカー名", "Manufacturer")?;
    let inputs = (2..first_fixed)
        .map(|i| (cell(&table.headers, i), cell(row, i)))
        .collect();
    let time = get("実行日時", "Collected at")?;
    Ok(HardwareFile {
        hardware_no: cell(row, 0),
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

fn cell(row: &[String], column: usize) -> String {
    row.get(column).cloned().unwrap_or_default()
}

fn read_software(table: &Table) -> Result<Vec<SoftwareRow>, ImportError> {
    let name = table.column("インストール名称", "Name")?;
    let category = table.column("Hotfix区分", "Category")?;
    let parent = table.column("HotfixApp名称", "Patched product")?;
    let vendor = table.column("ベンダー", "Vendor")?;
    let version = table.column("バージョン", "Version")?;
    let change = table.column("更新フラグ", "Change")?;
    let rows = table.rows.iter().map(|row| {
        let cell = |column| cell(row, column);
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
        assert_eq!(
            (name.owner, name.kind),
            ("PC_1_DESK_TOP", FileKind::HardwareCsv)
        );
        assert_eq!(name.time, "20220913164611");
        let name = file_name("1_A_SW_20220913164611.csv").unwrap();
        assert_eq!(name.kind, FileKind::SoftwareCsv);
        let name = file_name("DESK_TOP_20220913164611.xlsx").unwrap();
        assert_eq!((name.owner, name.kind), ("DESK_TOP", FileKind::Workbook));
        for other in [
            "1_A_HF_20220913164611.csv",
            "report.csv",
            "report.xlsx",
            "~$DESK_20220913164611.xlsx",
            "1_A_HW_2022.csv",
            "x.txt",
        ] {
            assert_eq!(file_name(other), None, "{other}");
        }
    }

    #[test]
    fn explains_foreign_files() {
        assert_eq!(hardware_csv(b""), Err(ImportError::Empty));
        assert_eq!(
            hardware_csv(b"a,b\n1,2\n"),
            Err(ImportError::MissingColumn("Manufacturer"))
        );
    }

    #[test]
    fn refuses_harmful_workbooks() {
        assert!(matches!(workbook(b"x"), Err(ImportError::Malformed(_))));

        let mut far = rust_xlsxwriter::Workbook::new();
        let sheet = far.add_worksheet().set_name(HARDWARE_SHEET).unwrap();
        sheet.write_string(1_048_575, 16_383, "x").unwrap();
        let far = far.save_to_buffer().unwrap();
        assert_eq!(workbook(&far), Err(ImportError::TooLarge));

        let mut packed = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        packed.start_file("zeros", options).unwrap();
        io::copy(&mut io::repeat(0).take(MAX_UNPACKED_BYTES + 1), &mut packed).unwrap();
        let packed = packed.finish().unwrap().into_inner();
        assert!(packed.len() < 1024 * 1024);
        assert_eq!(workbook(&packed), Err(ImportError::TooLarge));
    }
}
