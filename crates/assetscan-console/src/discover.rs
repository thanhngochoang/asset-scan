//! Finds the devices that are switched on.
//!
//! Opens a connection to a few common ports and closes it again. No data is
//! sent to them and nobody is logged in. Even a device that refuses every
//! connection has to answer the address request (ARP) of its own network.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::names;

/// Almost every device answers on one of these, even if only by refusing.
const FIRST_PORTS: [u16; 4] = [445, 22, 80, 443];
/// Tell what kind of device it is.
const MORE_PORTS: [u16; 6] = [135, 3389, 5900, 9100, 631, 62078];
const TIMEOUT: Duration = Duration::from_millis(400);
/// Below the limit of 256 open files that a Mac app has.
const WORKERS: usize = 96;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub ip: Ipv4Addr,
    /// Twelve upper-case hexadecimal digits, or empty beyond a router.
    pub mac: String,
    pub name: String,
    pub open_ports: Vec<u16>,
    /// Best guess from the open ports.
    pub kind: &'static str,
}

/// Shared with the window while a search is running.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub cancelled: AtomicBool,
}

#[derive(Default)]
struct Answer {
    answered: bool,
    /// The network says that there is no such device.
    absent: bool,
    open_ports: Vec<u16>,
}

/// Looks at every address once. Progress counts up to twice their number.
pub fn discover(addresses: &[Ipv4Addr], progress: &Progress) -> Vec<Device> {
    let answers = in_parallel(addresses, progress, |ip| {
        let mut answer = Answer::default();
        probe(*ip, &FIRST_PORTS, &mut answer);
        answer
    });
    let macs = known_macs();
    let mut present = Vec::new();
    for (ip, answer) in addresses.iter().zip(answers) {
        let Some(answer) = answer else { continue };
        let mac = macs.get(ip).cloned().unwrap_or_default();
        if answer.answered || !mac.is_empty() {
            present.push((*ip, mac, answer));
        }
    }
    let absent = addresses.len() - present.len();
    progress.done.fetch_add(absent, Ordering::Relaxed);

    let devices = in_parallel(&present, progress, |(ip, mac, answer)| {
        let mut more = Answer::default();
        probe(*ip, &MORE_PORTS, &mut more);
        let mut open_ports = [answer.open_ports.as_slice(), &more.open_ports].concat();
        open_ports.sort_unstable();
        let netbios = names::netbios(*ip);
        let mac = match &netbios {
            Some(found) if mac.is_empty() && found.mac != "000000000000" => found.mac.clone(),
            _ => mac.clone(),
        };
        let is_windows = netbios.is_some();
        let name = netbios
            .map(|found| found.name)
            .or_else(|| names::mdns(*ip))
            .or_else(|| names::dns(*ip))
            .unwrap_or_default();
        Device {
            ip: *ip,
            kind: kind(&open_ports, &name, &mac, is_windows),
            mac,
            name,
            open_ports,
        }
    });
    devices.into_iter().flatten().collect()
}

/// Results in the order of `items`; `None` for those after a cancellation.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    progress: &Progress,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<Option<R>> {
    let next = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    thread::scope(|scope| {
        for _ in 0..WORKERS.min(items.len()) {
            scope.spawn(|| {
                while !progress.cancelled.load(Ordering::Relaxed) {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else { break };
                    let result = work(item);
                    if let Ok(mut slot) = results[index].lock() {
                        *slot = Some(result);
                    }
                    progress.done.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    results
        .into_iter()
        .map(|slot| slot.into_inner().ok().flatten())
        .collect()
}

fn probe(ip: Ipv4Addr, ports: &[u16], answer: &mut Answer) {
    for port in ports {
        match TcpStream::connect_timeout(&SocketAddr::from((ip, *port)), TIMEOUT) {
            Ok(_) => {
                answer.answered = true;
                answer.open_ports.push(*port);
            }
            Err(error) => match error.kind() {
                ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset => answer.answered = true,
                ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => answer.absent = true,
                _ => {}
            },
        }
        if answer.absent {
            return;
        }
    }
}

fn kind(open_ports: &[u16], name: &str, mac: &str, is_windows: bool) -> &'static str {
    let open = |port| open_ports.contains(&port);
    let name = name.to_lowercase();
    // Phones invent an address, which has this bit set.
    let is_random = mac
        .get(..2)
        .and_then(|byte| u8::from_str_radix(byte, 16).ok())
        .is_some_and(|byte| byte & 2 != 0);
    if open(9100) || (open(631) && !open(22) && !open(445)) {
        "Printer"
    } else if open(62078) || name.contains("iphone") || name.contains("ipad") {
        "iPhone or iPad"
    } else if open(135) || open(3389) {
        "Windows"
    } else if ["macbook", "imac", "mac-", "-mac", "macmini"]
        .iter()
        .any(|hint| name.contains(hint))
        || open(5900)
    {
        "Mac"
    } else if is_windows {
        "Windows or file server"
    } else if open(22) {
        "Linux or network device"
    } else if is_random && open_ports.is_empty() {
        "Phone or private address"
    } else {
        "Unknown"
    }
}

/// The addresses that the operating system has just looked up.
fn known_macs() -> HashMap<Ipv4Addr, String> {
    #[cfg(windows)]
    let output = {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let folder = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Command::new(std::path::Path::new(&folder).join(r"System32\arp.exe"))
            .arg("-a")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .output()
    };
    #[cfg(not(windows))]
    let output = Command::new("/usr/sbin/arp")
        .arg("-an")
        .stdin(Stdio::null())
        .output();
    match output {
        Ok(output) => parse_macs(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => HashMap::new(),
    }
}

/// Reads lines such as `? (192.168.1.1) at 0:11:22:33:44:55 on en0` and
/// `192.168.1.1   00-11-22-33-44-55   dynamic`, in any language.
fn parse_macs(output: &str) -> HashMap<Ipv4Addr, String> {
    let read = |line: &str| {
        let words = || line.split_whitespace();
        let ip = words().find_map(|word| word.trim_matches(['(', ')']).parse::<Ipv4Addr>().ok())?;
        let mac = words().find_map(parse_mac)?;
        // Entries for groups of devices.
        let is_group = u8::from_str_radix(&mac[..2], 16).is_ok_and(|byte| byte & 1 != 0);
        (!is_group && mac != "000000000000").then_some((ip, mac))
    };
    output.lines().filter_map(read).collect()
}

fn parse_mac(word: &str) -> Option<String> {
    let bytes: Vec<u8> = word
        .split([':', '-'])
        .map(|part| {
            let is_short = (1..=2).contains(&part.len());
            is_short
                .then(|| u8::from_str_radix(part, 16).ok())
                .flatten()
        })
        .collect::<Option<_>>()?;
    (bytes.len() == 6).then(|| bytes.iter().map(|byte| format!("{byte:02X}")).collect())
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn reads_the_address_tables_of_both_systems() {
        let mac = "? (192.168.1.1) at 0:11:22:a:44:55 on en0 ifscope [ethernet]\n\
            ? (192.168.1.9) at (incomplete) on en0 ifscope [ethernet]\n\
            ? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]\n";
        let windows = "\r\nInterface: 192.168.1.20 --- 0x5\r\n\
            \x20 192.168.1.1           00-11-22-0a-44-55     dynamic\r\n\
            \x20 192.168.1.255         ff-ff-ff-ff-ff-ff     static\r\n";
        let expected = HashMap::from([(Ipv4Addr::new(192, 168, 1, 1), "0011220A4455".to_owned())]);
        assert_eq!(parse_macs(mac), expected);
        assert_eq!(parse_macs(windows), expected);
    }

    #[test]
    fn notices_open_and_refused_ports() {
        let ip = Ipv4Addr::LOCALHOST;
        let listener = TcpListener::bind((ip, 0)).unwrap();
        let open = listener.local_addr().unwrap().port();
        let mut answer = Answer::default();
        probe(ip, &[open], &mut answer);
        assert!(answer.answered);
        assert_eq!(answer.open_ports, [open]);

        drop(listener);
        let mut answer = Answer::default();
        probe(ip, &[open], &mut answer);
        assert!(answer.answered && answer.open_ports.is_empty());
    }

    #[test]
    fn stops_when_cancelled() {
        let progress = Progress::default();
        progress.cancelled.store(true, Ordering::Relaxed);
        assert!(discover(&[Ipv4Addr::LOCALHOST], &progress).is_empty());
    }

    #[test]
    fn guesses_the_kind() {
        assert_eq!(kind(&[80, 9100], "HP", "00", false), "Printer");
        assert_eq!(kind(&[135, 445], "DESKTOP-1", "00", true), "Windows");
        assert_eq!(kind(&[22], "Annas-MacBook-Pro", "00", false), "Mac");
        assert_eq!(
            kind(&[22], "server", "00", false),
            "Linux or network device"
        );
        assert_eq!(
            kind(&[], "", "DA1122334455", false),
            "Phone or private address"
        );
        assert_eq!(kind(&[], "", "", false), "Unknown");
    }
}
