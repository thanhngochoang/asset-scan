//! The files of a run: one Excel workbook, or two CSV files laid out the way
//! existing importers expect.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use rust_xlsxwriter::{Format, IgnoreError, Workbook, Worksheet, XlsxError};

use crate::config::{Config, Field, HeaderLanguage, OutputFormat};
use crate::model::Inventory;

pub const HARDWARE_SHEET: &str = "Hardware";
pub const SOFTWARE_SHEET: &str = "Software";
const BOM: &str = "\u{feff}";
/// What a cell of Excel can hold.
const MAX_CELL_CHARS: usize = 32_767;
const MAX_COLUMN_PIXELS: u32 = 500;
/// The columns of the software that differ between rows. The others repeat the
/// hardware.
const OWN_SOFTWARE_COLUMNS: [usize; 6] = [6, 7, 8, 9, 10, 12];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    pub name: String,
    pub content: Vec<u8>,
}

/// Creates the files of a run, named after the computer.
pub fn files(inventory: &Inventory, config: &Config) -> io::Result<Vec<OutputFile>> {
    let labels = Labels::new(config);
    let hardware = hardware_columns(inventory, config, &labels);
    let software = software_rows(inventory, &labels);
    let computer = file_name_part(&inventory.hardware.computer_name);
    let time = inventory.collected_at.compact();
    Ok(match config.format {
        OutputFormat::Excel => vec![OutputFile {
            name: format!("{computer}_{time}.xlsx"),
            content: workbook(&hardware, &software).map_err(io::Error::other)?,
        }],
        OutputFormat::Csv => vec![
            OutputFile {
                name: format!("{computer}_HW_{time}.csv"),
                content: hardware_csv(&hardware).into_bytes(),
            },
            OutputFile {
                name: format!("{computer}_SW_{time}.csv"),
                content: software_csv(&software).into_bytes(),
            },
        ],
    })
}

/// Hardware as a list of names and values, software as a table.
fn workbook(
    hardware: &[(String, String)],
    software: &[SoftwareCells],
) -> Result<Vec<u8>, XlsxError> {
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet().set_name(HARDWARE_SHEET)?;
    let title = ["Item", "Value"];
    let items = hardware.iter().map(|(name, value)| [name, value]);
    fill(sheet, title, items)?;

    let sheet = workbook.add_worksheet().set_name(SOFTWARE_SHEET)?;
    let mut rows = software
        .iter()
        .map(|cells| OWN_SOFTWARE_COLUMNS.map(|column| &cells[column]));
    if let Some(headers) = rows.next() {
        let last_row = fill(sheet, headers, rows)?;
        sheet.autofilter(0, 0, last_row, OWN_SOFTWARE_COLUMNS.len() as u16 - 1)?;
    }
    workbook.save_to_buffer()
}

/// Returns the last row.
fn fill<const N: usize>(
    sheet: &mut Worksheet,
    headers: [impl AsRef<str>; N],
    rows: impl Iterator<Item = [impl AsRef<str>; N]>,
) -> Result<u32, XlsxError> {
    let bold = Format::new().set_bold();
    for (header, column) in headers.iter().zip(0..) {
        sheet.write_string_with_format(0, column, one_line(header.as_ref()), &bold)?;
    }
    let mut last_row = 0;
    for cells in rows {
        last_row += 1;
        for (cell, column) in cells.iter().zip(0..) {
            // Always text: a version 24.10 is no number, and a program name
            // never runs as a formula.
            if !cell.as_ref().is_empty() {
                sheet.write_string(last_row, column, one_line(cell.as_ref()))?;
            }
        }
    }
    sheet.ignore_error_range(
        0,
        0,
        last_row,
        N as u16 - 1,
        IgnoreError::NumberStoredAsText,
    )?;
    sheet.set_freeze_panes(1, 0)?;
    sheet.set_autofit_max_width(MAX_COLUMN_PIXELS);
    sheet.autofit();
    Ok(last_row)
}

fn one_line(text: &str) -> String {
    text.chars()
        .take(MAX_CELL_CHARS)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// Writes next to the target and renames, so readers never see a partial file.
pub fn write_atomically(target: &Path, content: &[u8]) -> io::Result<()> {
    let mut partial = target.as_os_str().to_owned();
    partial.push(".tmp");
    // Clears the rest of an interrupted run. Together with `create_new` this
    // also refuses to write through a link placed there by someone else.
    let _ = fs::remove_file(&partial);
    let write = || {
        let mut file = File::create_new(&partial)?;
        file.write_all(content)?;
        sync(&file)?;
        drop(file);
        fs::rename(&partial, target)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&partial);
    })
}

/// Makes sure that the content has arrived. Some shared folders do not offer
/// this, which is no reason to give up a complete file.
fn sync(file: &File) -> io::Result<()> {
    // EINVAL, ENOTTY and ENOTSUP
    const NOT_OFFERED: [i32; 3] = [22, 25, 45];
    match file.sync_all() {
        Err(error)
            if cfg!(target_os = "macos")
                && error
                    .raw_os_error()
                    .is_some_and(|code| NOT_OFFERED.contains(&code)) =>
        {
            Ok(())
        }
        result => result,
    }
}

struct Labels {
    language: HeaderLanguage,
    hardware_no: String,
    inputs: Vec<String>,
}

impl Labels {
    fn new(config: &Config) -> Self {
        let label = |field: &Field, built_in: String| field.label.clone().unwrap_or(built_in);
        let language = config.headers;
        let (hardware_no, input) = match language {
            HeaderLanguage::Japanese => ("ハードウェア管理番号", "入力項目"),
            HeaderLanguage::English => ("Management number", "Input "),
        };
        Self {
            language,
            hardware_no: label(&config.hardware_no, hardware_no.to_owned()),
            inputs: config
                .inputs
                .iter()
                .zip(1..)
                .map(|(field, number)| label(field, format!("{input}{number}")))
                .collect(),
        }
    }

    fn pick(&self, japanese: &'static str, english: &'static str) -> &'static str {
        match self.language {
            HeaderLanguage::Japanese => japanese,
            HeaderLanguage::English => english,
        }
    }
}

/// Name and value of every column.
fn hardware_columns(
    inventory: &Inventory,
    config: &Config,
    labels: &Labels,
) -> Vec<(String, String)> {
    let hw = &inventory.hardware;
    let registration = &inventory.registration;
    let collected_at = inventory.collected_at.display();
    let mut columns: Vec<(&str, &str)> = vec![
        (&labels.hardware_no, &registration.hardware_no),
        (
            labels.pick("インベントリーツールID", "Inventory tool ID"),
            "",
        ),
    ];
    for ((field, label), value) in config
        .inputs
        .iter()
        .zip(&labels.inputs)
        .zip(&registration.inputs)
    {
        if field.enabled {
            columns.push((label, value));
        }
    }
    let is_virtual = if hw.is_virtual { "1" } else { "0" };
    let values: [(&str, &str, &str); 20] = [
        ("メーカー名", "Manufacturer", &hw.manufacturer),
        ("型番", "Model", &hw.model),
        ("ハードウェア種別", "Hardware type", ""),
        ("シリアル", "Serial", &hw.serial),
        ("コンピュータ名", "Computer name", &hw.computer_name),
        ("CPU", "CPU", &hw.cpu),
        ("CPU物理数", "CPU count", &hw.cpu_count),
        ("CPUコア数", "CPU cores", &hw.core_count),
        (
            "CPU論理プロセッサ数",
            "CPU logical processors",
            &hw.logical_processor_count,
        ),
        ("CPUクロック数", "CPU clock (MHz)", &hw.cpu_clock_mhz),
        ("CPUソケット数", "CPU sockets", &hw.cpu_sockets),
        ("実装メモリ", "Memory (bytes)", &hw.memory_bytes),
        ("ディスク容量", "Disk capacity (bytes)", &hw.disk_bytes),
        ("IPアドレス", "IP address", &hw.ip_address),
        ("MACアドレス", "MAC address", &hw.mac_address),
        ("OS", "OS", &hw.os_name),
        ("ログインID", "Login ID", &hw.user_name),
        ("仮想環境", "Virtual machine", is_virtual),
        ("実行日時", "Collected at", &collected_at),
        ("更新フラグ", "Change", inventory.hardware_change.as_str()),
    ];
    for (japanese, english, value) in values {
        let header = match labels.language {
            HeaderLanguage::Japanese => japanese,
            HeaderLanguage::English => english,
        };
        columns.push((header, value));
    }

    columns
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

fn hardware_csv(columns: &[(String, String)]) -> String {
    let mut csv = String::from(BOM);
    push_row(
        &mut csv,
        columns.iter().map(|(name, _)| name.as_str()),
        true,
    );
    push_row(
        &mut csv,
        columns.iter().map(|(_, value)| value.as_str()),
        true,
    );
    csv
}

type SoftwareCells = [String; 13];

/// Column names, followed by every program, update and the operating system.
fn software_rows(inventory: &Inventory, labels: &Labels) -> Vec<SoftwareCells> {
    let headers = [
        labels.hardware_no.as_str(),
        labels.pick("インベントリーツールID", "Inventory tool ID"),
        labels.pick("シリアル", "Serial"),
        labels.pick("コンピュータ名", "Computer name"),
        labels.pick("IPアドレス", "IP address"),
        labels.pick("MACアドレス", "MAC address"),
        labels.pick("インストール名称", "Name"),
        labels.pick("Hotfix区分", "Category"),
        labels.pick("HotfixApp名称", "Patched product"),
        labels.pick("ベンダー", "Vendor"),
        labels.pick("バージョン", "Version"),
        labels.pick("実行日時", "Collected at"),
        labels.pick("更新フラグ", "Change"),
    ];
    let application = labels.pick("アプリケーション", "Application");
    let hw = &inventory.hardware;
    let collected_at = inventory.collected_at.display();

    let mut rows = vec![headers.map(str::to_owned)];
    let mut row = |[name, category, parent, vendor, version, change]: [&str; 6]| {
        let cells = [
            inventory.registration.hardware_no.as_str(),
            "",
            &hw.serial,
            &hw.computer_name,
            &hw.ip_address,
            &hw.mac_address,
            name,
            category,
            parent,
            vendor,
            version,
            &collected_at,
            change,
        ];
        rows.push(cells.map(str::to_owned));
    };
    for item in &inventory.software {
        let change = item.change.as_str();
        row([
            &item.name,
            application,
            "",
            &item.vendor,
            &item.version,
            change,
        ]);
    }
    for patch in &inventory.patches {
        let change = patch.change.as_str();
        row([
            &patch.name,
            "HOTFIX",
            &patch.parent,
            &patch.vendor,
            &patch.version,
            change,
        ]);
    }
    row([&hw.os_name, "OS", "", "", "", ""]);
    rows
}

fn software_csv(rows: &[SoftwareCells]) -> String {
    let mut csv = String::from(BOM);
    for (index, cells) in rows.iter().enumerate() {
        // Importers expect data rows, but not the header, to end with a comma.
        push_row(&mut csv, cells.iter().map(String::as_str), index > 0);
    }
    csv
}

fn push_row<'a>(csv: &mut String, cells: impl IntoIterator<Item = &'a str>, end_with_comma: bool) {
    for (index, cell) in cells.into_iter().enumerate() {
        if index > 0 {
            csv.push(',');
        }
        csv.push('"');
        for c in cell.chars() {
            match c {
                '"' => csv.push_str("\"\""),
                // Importers read line by line.
                '\r' | '\n' | '\0' => csv.push(' '),
                _ => csv.push(c),
            }
        }
        csv.push('"');
    }
    if end_with_comma {
        csv.push(',');
    }
    csv.push_str("\r\n");
}

/// Keeps typed text from producing an invalid name or leaving the folder.
fn file_name_part(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect()
}
