//! Tables for the window, the Excel file and the HTML report.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::Path;

use assetscan_core::export::write_atomically;
use assetscan_core::import::Category;
use assetscan_core::model::Timestamp;
use rust_xlsxwriter::{DocProperties, ExcelDateTime, Format, Workbook, Worksheet, XlsxError};

use crate::inbox::{Computer, Inbox, Product};
use crate::reconcile::{Row, Status, age_in_days};

pub const NOT_SEEN: &str = "Not seen";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub headers: &'static [&'static str],
    pub rows: Vec<Vec<String>>,
}

/// One row for each computer, in the same order.
pub fn computers(computers: &[Computer], today: Timestamp) -> Table {
    let row = |computer: &Computer| {
        let file = &computer.file;
        let hardware = &file.hardware;
        vec![
            file.hardware_no.clone(),
            hardware.computer_name.clone(),
            hardware.user_name.clone(),
            hardware.os_name.clone(),
            hardware.model.clone(),
            hardware.ip_address.clone(),
            computer.count(Category::Application).to_string(),
            file.collected_at.display(),
            age_in_days(file.collected_at, today).max(0).to_string(),
        ]
    };
    Table {
        headers: &[
            "Number",
            "Computer",
            "User",
            "System",
            "Model",
            "IP address",
            "Programs",
            "Last report",
            "Age (days)",
        ],
        rows: computers.iter().map(row).collect(),
    }
}

/// One row for each product, in the same order.
pub fn software(products: &[Product]) -> Table {
    let row = |product: &Product| {
        let versions: Vec<&str> = product
            .versions
            .keys()
            .map(String::as_str)
            .filter(|version| !version.is_empty())
            .collect();
        vec![
            product.name.clone(),
            product.vendor.clone(),
            versions.join(", "),
            product.computers.to_string(),
        ]
    };
    Table {
        headers: &["Program", "Vendor", "Versions", "Computers"],
        rows: products.iter().map(row).collect(),
    }
}

/// Every installation, for further work in a spreadsheet.
pub fn installations(computers: &[Computer]) -> Table {
    let rows = computers.iter().flat_map(|computer| {
        computer.software.iter().map(|row| {
            let category = match row.category {
                Category::Application => "Program",
                Category::Hotfix => "Update",
                Category::OperatingSystem => "Operating system",
            };
            vec![
                computer.file.hardware_no.clone(),
                computer.name().to_owned(),
                category.to_owned(),
                row.name.clone(),
                row.vendor.clone(),
                row.version.clone(),
                row.parent.clone(),
            ]
        })
    });
    Table {
        headers: &[
            "Number",
            "Computer",
            "Category",
            "Name",
            "Vendor",
            "Version",
            "Patched product",
        ],
        rows: rows.collect(),
    }
}

/// Computers with an inventory that did not answer.
pub fn not_seen(found: &[Row], computers: &[Computer]) -> Vec<usize> {
    let seen: BTreeSet<usize> = found.iter().filter_map(|row| row.computer).collect();
    (0..computers.len())
        .filter(|index| !seen.contains(index))
        .collect()
}

/// The devices in their order, then the computers from [`not_seen`].
pub fn network(found: &[Row], computers: &[Computer]) -> Table {
    let devices = found.iter().map(|row| {
        let computer = row.computer.map(|index| &computers[index]);
        let device = &row.device;
        let name = match computer {
            Some(computer) if device.name.is_empty() => computer.name(),
            _ => &device.name,
        };
        vec![
            row.status.as_str().to_owned(),
            device.ip.to_string(),
            name.to_owned(),
            device.kind.to_owned(),
            device.mac.clone(),
            computer
                .map(|c| c.file.hardware_no.clone())
                .unwrap_or_default(),
            computer
                .map(|c| c.file.collected_at.display())
                .unwrap_or_default(),
            if row.is_uncertain {
                "Only the IP address matches"
            } else {
                ""
            }
            .to_owned(),
        ]
    });
    let missing = not_seen(found, computers).into_iter().map(|index| {
        let file = &computers[index].file;
        vec![
            NOT_SEEN.to_owned(),
            file.hardware.ip_address.clone(),
            file.hardware.computer_name.clone(),
            String::new(),
            file.hardware.mac_address.clone(),
            file.hardware_no.clone(),
            file.collected_at.display(),
            "Switched off or elsewhere".to_owned(),
        ]
    });
    Table {
        headers: &[
            "Status",
            "IP address",
            "Name",
            "Kind",
            "MAC address",
            "Number",
            "Last report",
            "Note",
        ],
        rows: devices.chain(missing).collect(),
    }
}

/// Columns whose cells are numbers in Excel. Version numbers stay text, since
/// 24.10 would become 24.1.
const NUMBERS: [&str; 3] = ["Programs", "Computers", "Age (days)"];
const TIMES: [&str; 1] = ["Last report"];
/// What a cell of Excel can hold.
const MAX_CELL_CHARS: usize = 32_767;

/// One workbook with a sheet for each table.
fn workbook(tables: &[(&str, Table)]) -> Result<Vec<u8>, XlsxError> {
    let bold = Format::new().set_bold();
    let time = Format::new().set_num_format("yyyy-mm-dd hh:mm");
    let mut workbook = Workbook::new();
    let made_by = DocProperties::new().set_comment(crate::command::VERSION);
    workbook.set_properties(&made_by);
    for (name, table) in tables {
        let sheet = workbook.add_worksheet();
        sheet.set_name(*name)?;
        sheet.set_freeze_panes(1, 0)?;
        for (header, column) in table.headers.iter().zip(0..) {
            sheet.write_string_with_format(0, column, *header, &bold)?;
        }
        for (cells, row) in table.rows.iter().zip(1..) {
            for ((cell, header), column) in cells.iter().zip(table.headers).zip(0..) {
                write_cell(sheet, row, column, header, cell, &time)?;
            }
        }
        let last_row = table.rows.len().try_into().unwrap_or(u32::MAX);
        let last_column = table.headers.len().saturating_sub(1) as u16;
        sheet.autofilter(0, 0, last_row, last_column)?;
        sheet.set_autofit_max_width(400);
        sheet.autofit();
    }
    workbook.save_to_buffer()
}

fn write_cell(
    sheet: &mut Worksheet,
    row: u32,
    column: u16,
    header: &str,
    cell: &str,
    time: &Format,
) -> Result<(), XlsxError> {
    if cell.is_empty() {
        return Ok(());
    }
    if NUMBERS.contains(&header)
        && let Ok(number) = cell.parse::<u32>()
    {
        sheet.write_number(row, column, number)?;
    } else if TIMES.contains(&header)
        && let Ok(moment) = ExcelDateTime::parse_from_str(&cell.replace('/', "-"))
    {
        sheet.write_datetime_with_format(row, column, &moment, time)?;
    } else {
        // Written as text, a program name never runs as a formula.
        let text: String = cell.chars().take(MAX_CELL_CHARS).collect();
        sheet.write_string(row, column, text)?;
    }
    Ok(())
}

/// Writes `report.html` and `report.xlsx` into a folder.
pub fn write(
    folder: &Path,
    inbox: &Inbox,
    products: &[Product],
    found: Option<&[Row]>,
    today: Timestamp,
) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let mut tables = vec![
        ("Computers", computers(&inbox.computers, today)),
        ("Software", software(products)),
        ("Installations", installations(&inbox.computers)),
    ];
    if let Some(found) = found {
        tables.push(("Network", network(found, &inbox.computers)));
    }
    let excel = workbook(&tables).map_err(io::Error::other)?;
    write_atomically(&folder.join("report.xlsx"), &excel)?;
    let html = html(inbox, products, found, today);
    write_atomically(&folder.join("report.html"), html.as_bytes())
}

const STYLE: &str = "\
:root{color-scheme:light dark;--line:#d9dde3;--card:#fff;--back:#f5f6f8;--text:#1b1e23;--weak:#5a6472;--accent:#1f5fbf}\
@media(prefers-color-scheme:dark){:root{--line:#3b4149;--card:#262a30;--back:#1b1e23;--text:#e6e8eb;--weak:#a0a8b4;--accent:#7aaef5}}\
body{font:14px/1.5 system-ui,sans-serif;margin:0 auto;padding:32px 24px;max-width:1200px;background:var(--back);color:var(--text)}\
h1{font-size:24px;margin:0}h2{font-size:18px;margin:32px 0 8px}p{color:var(--weak);margin:4px 0}\
.scroll{overflow-x:auto;background:var(--card);border:1px solid var(--line);border-radius:8px}\
table{border-collapse:collapse;width:100%}th,td{text-align:left;padding:6px 12px;border-bottom:1px solid var(--line);vertical-align:top}\
th{white-space:nowrap}tr:last-child td{border-bottom:0}\
details{margin:8px 0;background:var(--card);border:1px solid var(--line);border-radius:8px}summary{padding:8px 12px;cursor:pointer}\
details .scroll{border:0;border-top:1px solid var(--line);border-radius:0}\
@media print{body{background:#fff}}";

fn html(inbox: &Inbox, products: &[Product], found: Option<&[Row]>, today: Timestamp) -> String {
    let mut page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>Computer inventory</title>\
         <style>{STYLE}</style></head><body><h1>Computer inventory</h1>\
         <p>{} · {} computers · {} programs · {}</p>",
        today.display(),
        inbox.computers.len(),
        products.len(),
        crate::command::VERSION
    );
    if let Some(found) = found {
        section(&mut page, "Network", &network(found, &inbox.computers));
        let _ = write!(page, "<p>{}</p>", escape(&summary(found, &inbox.computers)));
    }
    section(&mut page, "Computers", &computers(&inbox.computers, today));
    section(&mut page, "Software", &software(products));
    page.push_str("<h2>Software of each computer</h2>");
    for computer in &inbox.computers {
        let _ = write!(
            page,
            "<details><summary>{} {}</summary>",
            escape(&computer.file.hardware_no),
            escape(computer.name())
        );
        let mut table = installations(std::slice::from_ref(computer));
        // The summary already names the computer.
        table.headers = &table.headers[2..];
        for row in &mut table.rows {
            row.drain(..2);
        }
        push_table(&mut page, &table);
        page.push_str("</details>");
    }
    if !inbox.problems.is_empty() {
        page.push_str("<h2>Files that could not be used</h2>");
        for problem in &inbox.problems {
            let _ = write!(page, "<p>{}</p>", escape(problem));
        }
    }
    page.push_str("</body></html>\n");
    page
}

/// `3 covered, 1 stale, 2 without agent, 4 not seen`
pub fn summary(found: &[Row], computers: &[Computer]) -> String {
    let count = |status| found.iter().filter(|row| row.status == status).count();
    format!(
        "{} covered, {} stale, {} without agent, {} not seen",
        count(Status::Covered),
        count(Status::Stale),
        count(Status::NoAgent),
        not_seen(found, computers).len()
    )
}

fn section(page: &mut String, title: &str, table: &Table) {
    let _ = write!(page, "<h2>{title}</h2>");
    push_table(page, table);
}

fn push_table(page: &mut String, table: &Table) {
    page.push_str("<div class=\"scroll\"><table><thead><tr>");
    for header in table.headers {
        let _ = write!(page, "<th>{header}</th>");
    }
    page.push_str("</tr></thead><tbody>");
    for row in &table.rows {
        page.push_str("<tr>");
        for cell in row {
            let _ = write!(page, "<td>{}</td>", escape(cell));
        }
        page.push_str("</tr>\n");
    }
    page.push_str("</tbody></table></div>");
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use calamine::{Data, Reader, Xlsx};

    use super::*;
    use crate::inbox::{self, tests::report};

    #[test]
    fn writes_harmless_files() {
        let folder = tempfile::tempdir().unwrap();
        let received = folder.path().join("in");
        fs::create_dir(&received).unwrap();
        report(
            &received,
            "PC-1",
            "DESK",
            1,
            &[("=cmd|x", "24.10"), ("<script>", "2")],
        );
        let inbox = inbox::load(&received).unwrap();
        let products = inbox::products(&inbox.computers);
        let today = Timestamp::parse("2026/12/04 08:00:00").unwrap();
        let out = folder.path().join("out");
        write(&out, &inbox, &products, Some(&[]), today).unwrap();

        let mut excel: Xlsx<_> = calamine::open_workbook(out.join("report.xlsx")).unwrap();
        assert_eq!(
            excel.sheet_names(),
            ["Computers", "Software", "Installations", "Network"]
        );
        let mut cell = |sheet: &str, row: u32, column: u32| {
            let range = excel.worksheet_range(sheet).unwrap();
            range.get_value((row, column)).cloned().unwrap_or_default()
        };
        // Text, not a formula, while counts can be added up.
        assert_eq!(cell("Software", 2, 0), Data::String("=cmd|x".into()));
        assert_eq!(cell("Software", 2, 2), Data::String("24.10".into()));
        assert_eq!(cell("Software", 2, 3), Data::Float(1.0));
        assert_eq!(cell("Computers", 1, 8), Data::Float(3.0));
        assert!(matches!(cell("Computers", 1, 7), Data::DateTime(_)));
        assert_eq!(cell("Network", 1, 0), Data::String("Not seen".into()));
        let html = fs::read_to_string(out.join("report.html")).unwrap();
        assert!(html.contains("&lt;script&gt;") && !html.contains("<script>"));
        assert!(html.contains("0 covered, 0 stale, 0 without agent, 1 not seen"));
    }
}
