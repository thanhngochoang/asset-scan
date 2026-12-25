//! Computer name, network adapters, Windows release and the clock.

use std::net::Ipv4Addr;

use assetscan_core::hardware::{Adapter, WindowsInfo};
use assetscan_core::model::Timestamp;
use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR, WIN32_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211,
    IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW, GetLocalTime, GetProductInfo,
    OS_PRODUCT_TYPE,
};
use windows::core::PWSTR;

use super::registry::WindowsRegistry;
use super::{Error, read};

const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

pub fn now() -> Timestamp {
    // SAFETY: takes no arguments.
    let time = unsafe { GetLocalTime() };
    Timestamp {
        year: time.wYear,
        month: time.wMonth as u8,
        day: time.wDay as u8,
        hour: time.wHour as u8,
        minute: time.wMinute as u8,
        second: time.wSecond as u8,
    }
}

pub fn computer_name() -> Result<String, Error> {
    let mut buffer = [0_u16; 256];
    let mut length = buffer.len() as u32;
    let text = PWSTR(buffer.as_mut_ptr());
    // SAFETY: `length` is the capacity of the buffer.
    unsafe {
        GetComputerNameExW(ComputerNamePhysicalDnsHostname, Some(text), &mut length)?;
        Ok(read(text))
    }
}

pub fn windows_info(registry: &WindowsRegistry) -> Option<WindowsInfo> {
    let build = registry
        .machine_text(CURRENT_VERSION, "CurrentBuild")?
        .parse()
        .ok()?;
    let kind = registry.machine_text(CURRENT_VERSION, "InstallationType");
    let mut product = OS_PRODUCT_TYPE::default();
    // SAFETY: `product` receives the result; on failure it stays "unknown".
    let _ = unsafe { GetProductInfo(10, 0, 0, 0, &mut product) };
    Some(WindowsInfo {
        build,
        is_server: kind.is_some_and(|kind| kind.starts_with("Server")),
        product: product.0,
        // This program is only built for 64-bit Windows.
        is_64bit: true,
    })
}

pub fn adapters() -> Result<Vec<Adapter>, Error> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS
        | GAA_FLAG_SKIP_ANYCAST
        | GAA_FLAG_SKIP_MULTICAST
        | GAA_FLAG_SKIP_DNS_SERVER;
    let mut bytes = 32 * 1024_u32;
    // Adapters can appear between two calls, so the size can grow again.
    for _ in 0..4 {
        let mut buffer = vec![0_u64; (bytes as usize).div_ceil(8)];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the buffer is aligned and writable for `bytes` bytes.
        let status =
            unsafe { GetAdaptersAddresses(AF_INET.0.into(), flags, None, Some(first), &mut bytes) };
        match WIN32_ERROR(status) {
            // SAFETY: Windows filled the buffer, which is still alive.
            NO_ERROR => return Ok(unsafe { read_adapters(first) }),
            ERROR_BUFFER_OVERFLOW => {}
            error => return Err(windows::core::Error::from(error.to_hresult()).into()),
        }
    }
    Err("the list of network adapters keeps changing".into())
}

/// # Safety
/// `next` must be null or the start of a valid list from
/// `GetAdaptersAddresses` for IPv4.
unsafe fn read_adapters(mut next: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<Adapter> {
    let mut found = Vec::new();
    // SAFETY: every pointer comes from the valid list, and the addresses are
    // IPv4 because only those were asked for.
    unsafe {
        while let Some(adapter) = next.as_ref() {
            next = adapter.Next;
            let Some(address) = adapter.FirstUnicastAddress.as_ref() else {
                continue;
            };
            let socket = address.Address.lpSockaddr.cast::<SOCKADDR_IN>();
            if adapter.OperStatus != IfOperStatusUp || socket.is_null() {
                continue;
            }
            let ip = (*socket).sin_addr.S_un.S_addr;
            let mac_length = (adapter.PhysicalAddressLength as usize).min(8);
            found.push(Adapter {
                ipv4: Ipv4Addr::from(ip.to_ne_bytes()),
                mac: adapter.PhysicalAddress[..mac_length].to_vec(),
                has_gateway: !adapter.FirstGatewayAddress.is_null(),
                is_lan: [IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211].contains(&adapter.IfType),
                metric: adapter.Ipv4Metric,
                index: adapter.Anonymous1.Anonymous.IfIndex,
            });
        }
    }
    found
}
