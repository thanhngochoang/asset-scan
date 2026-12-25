//! Hardware, network and the clock.

use std::net::Ipv4Addr;
use std::ptr;

use assetscan_core::hardware::Adapter;
use assetscan_core::model::Timestamp;
use serde::Deserialize;

use super::{output, text};
use crate::Error;

pub fn now() -> Timestamp {
    // SAFETY: both results are plain data owned by this function.
    let time = unsafe {
        let seconds = libc::time(ptr::null_mut());
        let mut time: libc::tm = std::mem::zeroed();
        libc::localtime_r(&seconds, &mut time);
        time
    };
    Timestamp {
        year: (time.tm_year + 1900) as u16,
        month: (time.tm_mon + 1) as u8,
        day: time.tm_mday as u8,
        hour: time.tm_hour as u8,
        minute: time.tm_min as u8,
        second: time.tm_sec as u8,
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Overview {
    machine_name: String,
    machine_model: String,
    pub serial_number: String,
}

impl Overview {
    /// `MacBook Pro (MacBookPro18,3)`
    pub fn model(&self) -> String {
        match (self.machine_name.as_str(), self.machine_model.as_str()) {
            (name, "") => name.to_owned(),
            ("", model) => model.to_owned(),
            (name, model) => format!("{name} ({model})"),
        }
    }
}

pub fn overview() -> Result<Overview, Error> {
    #[derive(Deserialize)]
    struct Profile {
        #[serde(rename = "SPHardwareDataType")]
        hardware: Vec<Overview>,
    }
    let json = output(
        "/usr/sbin/system_profiler",
        &["SPHardwareDataType", "-json"],
    )?;
    let profile: Profile = serde_json::from_slice(&json)?;
    let overview = profile.hardware.into_iter().next();
    overview.ok_or_else(|| "system_profiler returned nothing".into())
}

/// One value of the kernel, such as `hw.memsize`.
pub fn kernel(name: &str) -> Result<String, Error> {
    text("/usr/sbin/sysctl", &["-n", name])
}

pub fn clock_mhz() -> Option<String> {
    let hertz: u64 = kernel("hw.cpufrequency_max").ok()?.parse().ok()?;
    Some((hertz / 1_000_000).to_string())
}

/// `macOS 14.4 (arm64)`
pub fn os_name() -> Result<String, Error> {
    let version = text("/usr/bin/sw_vers", &["-productVersion"])?;
    // An Intel program on Apple silicon would otherwise see an Intel Mac.
    let is_arm = kernel("hw.optional.arm64").is_ok_and(|value| value == "1");
    let processor = if is_arm { "arm64" } else { "x86_64" };
    Ok(format!("macOS {version} ({processor})"))
}

pub fn computer_name() -> Result<String, Error> {
    text("/usr/sbin/scutil", &["--get", "LocalHostName"])
        .or_else(|_| text("/bin/hostname", &["-s"]))
}

pub fn user_name() -> Result<String, Error> {
    text("/usr/bin/id", &["-un"])
}

/// Capacity of all built-in disks.
pub fn disk_bytes() -> Result<String, Error> {
    #[derive(Deserialize)]
    struct List {
        #[serde(rename = "AllDisksAndPartitions")]
        disks: Vec<Disk>,
    }
    #[derive(Deserialize)]
    struct Disk {
        #[serde(rename = "Size")]
        size: u64,
    }
    let list = output(
        "/usr/sbin/diskutil",
        &["list", "-plist", "internal", "physical"],
    )?;
    let list: List = plist::from_bytes(&list)?;
    let total: u64 = list.disks.iter().map(|disk| disk.size).sum();
    Ok(match total {
        0 => String::new(),
        total => total.to_string(),
    })
}

pub fn adapters() -> Result<Vec<Adapter>, Error> {
    // Fails when there is no default route.
    let route = text("/sbin/route", &["-n", "get", "default"]).unwrap_or_default();
    let gateway = route
        .lines()
        .find_map(|line| line.trim().strip_prefix("interface: "));
    let all: [&str; 0] = [];
    Ok(parse_adapters(&text("/sbin/ifconfig", &all)?, gateway))
}

fn parse_adapters(ifconfig: &str, gateway: Option<&str>) -> Vec<Adapter> {
    let mut found = Vec::new();
    let mut name = "";
    let mut mac = Vec::new();
    for line in ifconfig.lines() {
        if !line.starts_with(char::is_whitespace) {
            name = line.split(':').next().unwrap_or_default();
            mac.clear();
            continue;
        }
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("ether"), Some(address)) => {
                mac = address
                    .split(':')
                    .filter_map(|byte| u8::from_str_radix(byte, 16).ok())
                    .collect();
            }
            (Some("inet"), Some(address)) => {
                if let Ok(ipv4) = address.parse::<Ipv4Addr>() {
                    found.push(Adapter {
                        ipv4,
                        mac: mac.clone(),
                        has_gateway: gateway == Some(name),
                        // Ethernet and Wi-Fi; bridges and tunnels have other names.
                        is_lan: name.starts_with("en"),
                        metric: 0,
                        index: found.len() as u32,
                    });
                }
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use assetscan_core::hardware::main_adapter;

    use super::*;

    const IFCONFIG: &str = "\
lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST> mtu 16384
\tinet 127.0.0.1 netmask 0xff000000
en0: flags=8863<UP,BROADCAST,SMART,RUNNING> mtu 1500
\tether 0a:1b:2c:3d:4e:5f
\tinet6 fe80::1%en0 prefixlen 64 secured scopeid 0xb
\tinet 192.168.1.20 netmask 0xffffff00 broadcast 192.168.1.255
en7: flags=8863<UP,BROADCAST,SMART,RUNNING> mtu 1500
\tether 0a:1b:2c:3d:4e:60
\tinet 192.168.1.21 netmask 0xffffff00 broadcast 192.168.1.255
utun3: flags=8051<UP,POINTOPOINT,RUNNING,MULTICAST> mtu 1380
\tinet 10.8.0.2 --> 10.8.0.1 netmask 0xffffffff
";

    #[test]
    fn finds_the_adapter_of_the_network() {
        let main = |gateway| main_adapter(parse_adapters(IFCONFIG, gateway)).unwrap();
        assert_eq!(main(Some("en7")).mac_text(), "0A1B2C3D4E60");
        // A VPN takes over the default route but not the identity.
        assert_eq!(main(Some("utun3")).ipv4.to_string(), "192.168.1.20");
    }
}
