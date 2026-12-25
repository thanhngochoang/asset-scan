//! Asks a device for its name: NetBIOS for Windows, mDNS for Macs and
//! printers, and reverse DNS for everything the name server knows.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_millis(500);

/// A Windows name and the MAC address that comes with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetBios {
    pub name: String,
    pub mac: String,
}

pub fn netbios(ip: Ipv4Addr) -> Option<NetBios> {
    let mut query = vec![0x4C, 0x49, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0x20];
    // The name "*" in the encoding of NetBIOS.
    query.extend(b"CK");
    query.extend([b'A'; 30]);
    query.extend([0, 0, 0x21, 0, 1]);
    parse_netbios(&ask(SocketAddr::from((ip, 137)), &query)?)
}

fn parse_netbios(reply: &[u8]) -> Option<NetBios> {
    // Header, repeated name, type, class, lifetime and length.
    const NAMES: usize = 12 + 34 + 10;
    let count = usize::from(*reply.get(NAMES)?);
    let names = reply.get(NAMES + 1..)?.get(..count * 18)?;
    let mac = reply.get(NAMES + 1 + count * 18..)?.get(..6)?;
    let own = names.as_chunks::<18>().0.iter().find(|entry| {
        let is_group = entry[16] & 0x80 != 0;
        entry[15] == 0 && !is_group
    })?;
    Some(NetBios {
        name: clean(&String::from_utf8_lossy(&own[..15]))?,
        mac: mac.iter().map(|byte| format!("{byte:02X}")).collect(),
    })
}

pub fn mdns(ip: Ipv4Addr) -> Option<String> {
    let mut query = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    let [a, b, c, d] = ip.octets();
    for label in [d, c, b, a].map(|byte| byte.to_string()) {
        push_label(&mut query, &label);
    }
    push_label(&mut query, "in-addr");
    push_label(&mut query, "arpa");
    // A PTR record; the answer shall come back directly.
    query.extend([0, 0, 12, 0x80, 1]);
    parse_pointer(&ask(SocketAddr::from((ip, 5353)), &query)?)
}

fn push_label(query: &mut Vec<u8>, label: &str) {
    query.push(label.len() as u8);
    query.extend(label.as_bytes());
}

/// First name that a DNS reply points to.
fn parse_pointer(reply: &[u8]) -> Option<String> {
    let number = |at: usize| Some(u16::from_be_bytes([*reply.get(at)?, *reply.get(at + 1)?]));
    let (questions, answers) = (number(4)?, number(6)?);
    let mut at = 12;
    for _ in 0..questions {
        at = read_name(reply, at)?.1 + 4;
    }
    for _ in 0..answers {
        at = read_name(reply, at)?.1;
        let kind = number(at)?;
        let length = usize::from(number(at + 8)?);
        at += 10;
        if kind == 12 {
            return first_label(&read_name(reply, at)?.0);
        }
        at += length;
    }
    None
}

/// Returns the name and the position behind it.
fn read_name(reply: &[u8], start: usize) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut at = start;
    let mut end = None;
    // Bounded, because references could form a circle.
    for _ in 0..128 {
        let length = *reply.get(at)?;
        match length {
            0 => return Some((name, end.unwrap_or(at + 1))),
            1..=63 => {
                let label = reply.get(at + 1..at + 1 + usize::from(length))?;
                if !name.is_empty() {
                    name.push('.');
                }
                name.push_str(&String::from_utf8_lossy(label));
                at += 1 + usize::from(length);
            }
            192.. => {
                end = end.or(Some(at + 2));
                at = usize::from(length & 0x3F) << 8 | usize::from(*reply.get(at + 1)?);
            }
            _ => return None,
        }
    }
    None
}

pub fn dns(ip: Ipv4Addr) -> Option<String> {
    let name = dns_lookup::lookup_addr(&IpAddr::V4(ip)).ok()?;
    // Without a name the address itself comes back.
    if name.parse::<IpAddr>().is_ok() {
        return None;
    }
    first_label(&name)
}

fn first_label(name: &str) -> Option<String> {
    clean(name.split('.').next()?)
}

/// Names come from unknown devices and are shown to people.
fn clean(name: &str) -> Option<String> {
    let name: String = name.chars().filter(|c| !c.is_control()).take(63).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn ask(address: SocketAddr, query: &[u8]) -> Option<Vec<u8>> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(TIMEOUT)).ok()?;
    // Only accepts replies from the asked device.
    socket.connect(address).ok()?;
    socket.send(query).ok()?;
    let mut reply = [0; 2048];
    let length = socket.recv(&mut reply).ok()?;
    Some(reply[..length].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_windows_reply() {
        let mut reply = vec![0; 56];
        reply.push(2);
        reply.extend(b"WORKGROUP      \x00\x84\x00");
        reply.extend(b"DESKTOP-1      \x00\x04\x00");
        reply.extend([0, 0x11, 0x22, 0x33, 0x44, 0xFF]);
        let found = parse_netbios(&reply).unwrap();
        assert_eq!(
            (found.name.as_str(), found.mac.as_str()),
            ("DESKTOP-1", "0011223344FF")
        );
        for length in 0..reply.len() {
            assert_eq!(parse_netbios(&reply[..length]), None);
        }
    }

    #[test]
    fn reads_the_reply_of_a_mac() {
        let mut reply = vec![0, 0, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0];
        for label in ["5", "1", "168", "192", "in-addr", "arpa"] {
            push_label(&mut reply, label);
        }
        reply.extend([0, 0, 12, 0, 1]);
        // The answer refers to the question and to "arpa".
        reply.extend([0xC0, 12, 0, 12, 0, 1, 0, 0, 0, 10, 0, 14]);
        push_label(&mut reply, "Lans-Mac");
        push_label(&mut reply, "local");
        reply.push(0);
        assert_eq!(parse_pointer(&reply).as_deref(), Some("Lans-Mac"));
        for length in 0..reply.len() {
            parse_pointer(&reply[..length]);
        }
        let circle = [0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0xC0, 12];
        assert_eq!(parse_pointer(&circle), None);
    }
}
