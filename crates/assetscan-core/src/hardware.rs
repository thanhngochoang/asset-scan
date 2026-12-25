//! Turns raw facts about a computer into the values that AssetScan reports.

/// Facts that decide the name of a Windows installation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsInfo {
    pub build: u32,
    pub is_server: bool,
    /// The `PRODUCT_*` number returned by `GetProductInfo`.
    pub product: u32,
    pub is_64bit: bool,
}

/// Names Windows 10/11 and Server 2016 or later the way existing importers expect.
///
/// Editions and releases without such a name get their official name.
pub fn os_name(info: WindowsInfo) -> String {
    const UNKNOWN: &str = " (Unknown Edition)";
    if info.is_server {
        let release = match info.build {
            26100.. => "2025",
            20348.. => "2022",
            17134.. => "2019",
            _ => "2016",
        };
        let edition = match info.product {
            0x08 | 0x0C => " Datacenter",
            0x07 | 0x0D => " Standard",
            0x21 => " Foundation",
            0x18 => " Essentials",
            0x50 => " Datacenter (evaluation installation)",
            0x4F => " Standard (evaluation installation)",
            0x197 | 0x198 => " Datacenter Azure Edition",
            _ => UNKNOWN,
        };
        return format!("Windows Server {release}{edition}");
    }

    let is_11 = info.build >= 22000;
    let release = if is_11 { "11" } else { "10" };
    // Importers expect "Home" to be left out for Windows 10 only.
    let home = if is_11 { " Home" } else { "" };
    let edition = match info.product {
        0x65 => home.to_owned(),
        0x62 => format!("{home} N"),
        0x63 => format!("{home} China"),
        0x64 => format!("{home} Single Language"),
        other => match other {
            0x30 => " Pro",
            0x31 => " Pro N",
            0xA4 => " Professional Education",
            0xA1 => " Pro for Workstations",
            0x04 => " Enterprise",
            0x1B => " Enterprise N",
            0x46 => " Enterprise E",
            0x48 => " Enterprise (evaluation installation)",
            0x54 => " Enterprise N (evaluation installation)",
            0x7D => " Enterprise LTSC",
            0xAF => " Enterprise multi-session",
            0xBC => " IoT Enterprise",
            0xBF => " IoT Enterprise LTSC",
            0x79 => " Education",
            0x7A => " Education N",
            _ => UNKNOWN,
        }
        .to_owned(),
    };
    let bits = if info.is_64bit { "64bit" } else { "32bit" };
    format!("Windows {release}{edition} ({bits})")
}

/// Recognises virtual machines by the manufacturer and model in the BIOS.
pub fn is_virtual_machine(manufacturer: &str, model: &str) -> bool {
    let manufacturer = manufacturer.to_lowercase();
    let model = model.to_lowercase();
    // Microsoft and Google also build physical computers, so their
    // manufacturer name alone says nothing.
    [
        "virtual machine",
        "virtual platform",
        "virtualbox",
        "virtual box",
        "hvm domu",
        "kvm",
        "bochs",
        "vmware",
        "google compute engine",
        "parallels",
        "standard pc (",
    ]
    .iter()
    .any(|hint| model.contains(hint))
        || [
            "qemu",
            "xen",
            "innotek",
            "vmware",
            "parallels",
            "amazon ec2",
            "nutanix",
        ]
        .iter()
        .any(|hint| manufacturer.contains(hint))
}

/// One row of `Win32_Processor`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Processor {
    pub name: String,
    pub max_clock_mhz: Option<u32>,
    pub cores: Option<u32>,
    pub logical_processors: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessorSummary {
    pub names: String,
    pub clocks_mhz: String,
    pub count: String,
    pub cores: String,
    pub logical_processors: String,
}

pub fn summarize_processors(processors: &[Processor]) -> ProcessorSummary {
    fn distinct(values: impl Iterator<Item = String>) -> String {
        let mut seen: Vec<String> = Vec::new();
        for value in values.filter(|value| !value.is_empty()) {
            if !seen.contains(&value) {
                seen.push(value);
            }
        }
        seen.join(";")
    }
    let total = |part: fn(&Processor) -> Option<u32>| {
        processors.iter().filter_map(part).sum::<u32>().to_string()
    };
    ProcessorSummary {
        names: distinct(processors.iter().map(|p| p.name.clone())),
        clocks_mhz: distinct(
            processors
                .iter()
                .filter_map(|p| p.max_clock_mhz.map(|clock| clock.to_string())),
        ),
        count: processors.len().to_string(),
        cores: total(|p| p.cores),
        logical_processors: total(|p| p.logical_processors),
    }
}

/// A connected network adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    pub ipv4: std::net::Ipv4Addr,
    pub mac: Vec<u8>,
    pub has_gateway: bool,
    /// Ethernet or Wi-Fi, as opposed to a tunnel or dial-up connection.
    pub is_lan: bool,
    pub metric: u32,
    pub index: u32,
}

impl Adapter {
    pub fn mac_text(&self) -> String {
        self.mac.iter().map(|byte| format!("{byte:02X}")).collect()
    }
}

/// Chooses the adapter that connects the computer to its network.
pub fn main_adapter(adapters: Vec<Adapter>) -> Option<Adapter> {
    adapters
        .into_iter()
        .filter(|a| !a.ipv4.is_loopback() && !a.ipv4.is_unspecified() && !a.ipv4.is_link_local())
        .min_by_key(|a| (!a.is_lan, !a.has_gateway, a.metric, a.index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(build: u32, is_server: bool, product: u32) -> String {
        os_name(WindowsInfo {
            build,
            is_server,
            product,
            is_64bit: true,
        })
    }

    #[test]
    fn windows_names_match_the_expected_ones() {
        assert_eq!(name(19044, false, 0x30), "Windows 10 Pro (64bit)");
        assert_eq!(name(19044, false, 0x65), "Windows 10 (64bit)");
        assert_eq!(name(22631, false, 0x65), "Windows 11 Home (64bit)");
        assert_eq!(name(22631, false, 0x04), "Windows 11 Enterprise (64bit)");
        assert_eq!(
            name(19044, false, 0xFFFF),
            "Windows 10 (Unknown Edition) (64bit)"
        );
        assert_eq!(name(14393, true, 0x07), "Windows Server 2016 Standard");
        assert_eq!(name(17763, true, 0x0C), "Windows Server 2019 Datacenter");
        assert_eq!(name(20348, true, 0x07), "Windows Server 2022 Standard");
    }

    #[test]
    fn recognises_virtual_machines() {
        for (manufacturer, model) in [
            ("Microsoft Corporation", "Virtual Machine"),
            ("VMware, Inc.", "VMware Virtual Platform"),
            ("VMware, Inc.", "VMware7,1"),
            ("innotek GmbH", "VirtualBox"),
            ("QEMU", "Standard PC (Q35 + ICH9, 2009)"),
            ("Xen", "HVM domU"),
        ] {
            assert!(is_virtual_machine(manufacturer, model), "{model}");
        }
        assert!(!is_virtual_machine("Dell Inc.", "OptiPlex 7040"));
        assert!(!is_virtual_machine(
            "Microsoft Corporation",
            "Surface Pro 9"
        ));
        assert!(!is_virtual_machine("", ""));
    }

    #[test]
    fn adds_up_processors() {
        let cpu = Processor {
            name: "Xeon".into(),
            max_clock_mhz: Some(3000),
            cores: Some(8),
            logical_processors: Some(16),
        };
        let summary = summarize_processors(&[cpu.clone(), cpu]);
        assert_eq!(summary.names, "Xeon");
        assert_eq!(summary.clocks_mhz, "3000");
        assert_eq!(
            (
                summary.count.as_str(),
                summary.cores.as_str(),
                summary.logical_processors.as_str()
            ),
            ("2", "16", "32")
        );
    }

    #[test]
    fn prefers_the_lan_adapter_with_a_gateway() {
        let adapter = |ip: [u8; 4], has_gateway, is_lan, metric, index| Adapter {
            ipv4: ip.into(),
            mac: vec![0, 0x5E, 0xAB],
            has_gateway,
            is_lan,
            metric,
            index,
        };
        let vpn = adapter([10, 8, 0, 2], true, false, 1, 1);
        let host_only = adapter([192, 168, 56, 1], false, true, 5, 2);
        let wifi = adapter([192, 0, 2, 7], true, true, 50, 9);
        let unconfigured = adapter([169, 254, 1, 1], true, true, 1, 3);
        let chosen = main_adapter(vec![
            vpn.clone(),
            host_only,
            wifi.clone(),
            unconfigured.clone(),
        ]);
        assert_eq!(chosen, Some(wifi));
        assert_eq!(main_adapter(vec![vpn.clone()]), Some(vpn.clone()));
        assert_eq!(main_adapter(vec![unconfigured]), None);
        assert_eq!(vpn.mac_text(), "005EAB");
    }
}
