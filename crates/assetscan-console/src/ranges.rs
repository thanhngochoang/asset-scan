//! Which addresses to look at.

use std::net::Ipv4Addr;

/// Keeps a typing mistake from flooding a large network.
pub const MAX_ADDRESSES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RangeError {
    #[error("Enter a range such as 192.168.1.0/24.")]
    Empty,
    #[error("\"{0}\" is not a range such as 192.168.1.0/24 or 192.168.1.10-50.")]
    Invalid(String),
    #[error("{0} is not a private address. Only the own network may be searched.")]
    NotPrivate(Ipv4Addr),
    #[error("At most {MAX_ADDRESSES} addresses can be searched at once.")]
    TooMany,
}

/// Reads `192.168.1.0/24`, `192.168.1.10-50`, `10.0.0.1-10.0.1.9` and single
/// addresses, separated by commas or spaces.
pub fn parse(text: &str) -> Result<Vec<Ipv4Addr>, RangeError> {
    let mut found = Vec::new();
    let parts = text.split(|c: char| c == ',' || c == ';' || c.is_whitespace());
    for part in parts.filter(|part| !part.is_empty()) {
        let (first, last) = bounds(part).ok_or_else(|| RangeError::Invalid(part.to_owned()))?;
        for end in [first, last] {
            let end = Ipv4Addr::from(end);
            if !end.is_private() && !end.is_loopback() {
                return Err(RangeError::NotPrivate(end));
            }
        }
        if (last - first) as usize >= MAX_ADDRESSES {
            return Err(RangeError::TooMany);
        }
        found.extend((first..=last).map(Ipv4Addr::from));
    }
    found.sort_unstable();
    found.dedup();
    match found.len() {
        0 => Err(RangeError::Empty),
        1..=MAX_ADDRESSES => Ok(found),
        _ => Err(RangeError::TooMany),
    }
}

/// First and last address; network and broadcast addresses are left out.
fn bounds(part: &str) -> Option<(u32, u32)> {
    if let Some((address, bits)) = part.split_once('/') {
        let address = u32::from(address.parse::<Ipv4Addr>().ok()?);
        let bits: u32 = bits.parse().ok().filter(|bits| (1..=32).contains(bits))?;
        let hosts = u32::MAX.checked_shr(bits).unwrap_or(0);
        let (first, last) = (address & !hosts, address | hosts);
        return Some(if bits >= 31 {
            (first, last)
        } else {
            (first + 1, last - 1)
        });
    }
    let (first, last) = part.split_once('-').unwrap_or((part, part));
    let start: Ipv4Addr = first.parse().ok()?;
    let end = match last.parse::<u8>() {
        Ok(number) => {
            let [a, b, c, _] = start.octets();
            Ipv4Addr::new(a, b, c, number)
        }
        Err(_) => last.parse().ok()?,
    };
    let (start, end) = (u32::from(start), u32::from(end));
    (start <= end).then_some((start, end))
}

/// The network of the main adapter, to suggest something sensible. Of a large
/// network only the part around this computer.
pub fn own_network() -> Option<String> {
    // Finds the address that leads outside; nothing is sent.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let local = socket.local_addr().ok()?.ip();
    let interfaces = if_addrs::get_if_addrs().ok()?;
    let lans = interfaces
        .iter()
        .filter_map(|interface| match &interface.addr {
            if_addrs::IfAddr::V4(address) if address.ip.is_private() => Some(address),
            _ => None,
        });
    // A VPN leads outside too, but has a network of a single address.
    let found = lans
        .filter(|address| u32::from(address.netmask).count_ones() < 31)
        .min_by_key(|address| address.ip != local)?;
    let bits = u32::from(found.netmask).count_ones().max(22);
    let network = u32::from(found.ip) & (u32::MAX << (32 - bits));
    Some(format!("{}/{bits}", Ipv4Addr::from(network)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_way_to_write_a_range() {
        let ends = |text: &str| {
            let all = parse(text).unwrap();
            (
                all.len(),
                all[0].to_string(),
                all[all.len() - 1].to_string(),
            )
        };
        assert_eq!(
            ends("192.168.1.77/24"),
            (254, "192.168.1.1".into(), "192.168.1.254".into())
        );
        assert_eq!(
            ends("192.168.1.10-12"),
            (3, "192.168.1.10".into(), "192.168.1.12".into())
        );
        assert_eq!(ends("10.0.0.250-10.0.1.5").0, 12);
        assert_eq!(ends("10.0.0.2, 10.0.0.1\n10.0.0.2").0, 2);
        assert_eq!(ends("10.0.0.0/31").0, 2);
        assert_eq!(ends("10.0.0.7/32").0, 1);
    }

    #[test]
    fn refuses_mistakes_and_foreign_networks() {
        assert_eq!(parse(" "), Err(RangeError::Empty));
        for bad in [
            "192.168.1",
            "192.168.1.0/33",
            "192.168.1.0/0",
            "192.168.1.9-3",
            "a-b",
        ] {
            assert_eq!(parse(bad), Err(RangeError::Invalid(bad.into())));
        }
        let google = Ipv4Addr::new(8, 8, 8, 8);
        assert_eq!(parse("8.8.8.8"), Err(RangeError::NotPrivate(google)));
        assert!(matches!(
            parse("192.168.0.1-193.0.0.1"),
            Err(RangeError::NotPrivate(_))
        ));
        assert_eq!(parse("10.0.0.0/8"), Err(RangeError::TooMany));
        assert_eq!(parse("10.0.0.0/20 10.1.0.0/24"), Err(RangeError::TooMany));
    }
}
