//! Facts that only WMI provides.

use assetscan_core::hardware::Processor;
use assetscan_core::model::Patch;
use assetscan_core::software::windows_hotfixes;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use wmi::{WMIConnection, WMIResult};

pub struct Wmi(WMIConnection);

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ProductRow {
    identifying_number: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ComputerRow {
    total_physical_memory: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ProcessorRow {
    name: Option<String>,
    max_clock_speed: Option<u32>,
    number_of_cores: Option<u32>,
    number_of_logical_processors: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DiskRow {
    size: Option<u64>,
    interface_type: Option<String>,
    media_type: Option<String>,
}

#[derive(Deserialize)]
struct HotfixRow {
    #[serde(rename = "HotFixID")]
    id: Option<String>,
    #[serde(rename = "ServicePackInEffect")]
    service_pack: Option<String>,
}

impl Wmi {
    /// Connects to this computer.
    pub fn connect() -> WMIResult<Self> {
        WMIConnection::new().map(Self)
    }

    fn rows<T: DeserializeOwned>(&self, query: &str) -> WMIResult<Vec<T>> {
        self.0.raw_query(query)
    }

    pub fn serial(&self) -> WMIResult<String> {
        let rows: Vec<ProductRow> =
            self.rows("SELECT IdentifyingNumber FROM Win32_ComputerSystemProduct")?;
        let serial = rows.into_iter().find_map(|row| row.identifying_number);
        Ok(serial.unwrap_or_default().trim().to_owned())
    }

    pub fn memory_bytes(&self) -> WMIResult<Option<u64>> {
        let rows: Vec<ComputerRow> =
            self.rows("SELECT TotalPhysicalMemory FROM Win32_ComputerSystem")?;
        Ok(rows.into_iter().find_map(|row| row.total_physical_memory))
    }

    pub fn processors(&self) -> WMIResult<Vec<Processor>> {
        let rows: Vec<ProcessorRow> = self.rows(
            "SELECT Name, MaxClockSpeed, NumberOfCores, NumberOfLogicalProcessors \
             FROM Win32_Processor",
        )?;
        let processor = |row: ProcessorRow| Processor {
            name: row.name.unwrap_or_default(),
            max_clock_mhz: row.max_clock_speed,
            cores: row.number_of_cores,
            logical_processors: row.number_of_logical_processors,
        };
        Ok(rows.into_iter().map(processor).collect())
    }

    /// Total capacity of the built-in disks.
    pub fn disk_bytes(&self) -> WMIResult<u64> {
        let rows: Vec<DiskRow> =
            self.rows("SELECT Size, InterfaceType, MediaType FROM Win32_DiskDrive")?;
        let is_built_in = |row: &DiskRow| {
            row.interface_type.as_deref() != Some("USB")
                && row
                    .media_type
                    .as_deref()
                    .is_some_and(|media| media.starts_with("Fixed"))
        };
        Ok(rows
            .iter()
            .filter(|row| is_built_in(row))
            .filter_map(|row| row.size)
            .sum())
    }

    pub fn hotfixes(&self) -> WMIResult<Vec<Patch>> {
        let rows: Vec<HotfixRow> =
            self.rows("SELECT HotFixID, ServicePackInEffect FROM Win32_QuickFixEngineering")?;
        Ok(windows_hotfixes(rows.iter().map(|row| {
            (
                row.id.as_deref().unwrap_or_default(),
                row.service_pack.as_deref().unwrap_or_default(),
            )
        })))
    }
}
