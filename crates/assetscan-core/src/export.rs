//! The two CSV files of a run, laid out the way existing importers
//! expect.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use crate::config::{Config, Field, HeaderLanguage};
use crate::model::Inventory;

const BOM: &str = "\u{feff}";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvFile {
    pub name: String,
    pub content: String,
}

pub fn csv_files(inventory: &Inventory, config: &Config) -> [CsvFile; 2] {
    let labels = Labels::new(config);
    let file = |kind: &str, content: String| CsvFile {
        name: format!(
            "{}_{kind}_{}.csv",
            file_name_part(&inventory.hardware.computer_name),
            inventory.collected_at.compact(),
        ),
        content,
    };
    [
        file("HW", hardware_csv(inventory, config, &labels)),
        file("SW", software_csv(inventory, &labels)),
    ]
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

fn hardware_csv(inventory: &Inventory, config: &Config, labels: &Labels) -> String {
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

    let mut csv = String::from(BOM);
    push_row(&mut csv, columns.iter().map(|(header, _)| *header), true);
    push_row(&mut csv, columns.iter().map(|(_, value)| *value), true);
    csv
}

fn software_csv(inventory: &Inventory, labels: &Labels) -> String {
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

    let mut csv = String::from(BOM);
    // Importers expect data rows, but not this header, to end with a comma.
    push_row(&mut csv, headers, false);
    let mut row = |[name, category, parent, vendor, version, change]: [&str; 6]| {
        let cells = [
            &inventory.registration.hardware_no,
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
        push_row(&mut csv, cells, true);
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
