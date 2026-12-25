//! Shared folders, written in `AssetScan.ini` as for Windows.

use std::path::{Path, PathBuf};
use std::ptr;

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::TCFType;
use core_foundation::dictionary::{CFMutableDictionary, CFMutableDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use core_foundation::url::{CFURL, CFURLCreateWithString, CFURLRef};

use super::text;
use crate::Error;

#[derive(Debug, PartialEq, Eq)]
struct Share {
    server: String,
    name: String,
    /// Path below the share.
    folder: PathBuf,
}

impl Share {
    /// Reads `\\server\share\folder` and `smb://server/share/folder`.
    fn parse(path: &str) -> Option<Self> {
        let path = path.replace('\\', "/");
        let rest = path
            .strip_prefix("smb://")
            .or_else(|| path.strip_prefix("//"))?;
        let mut parts = rest.split('/').filter(|part| !part.is_empty());
        Some(Self {
            server: parts.next()?.to_owned(),
            name: parts.next()?.to_owned(),
            folder: parts.collect(),
        })
    }

    /// Finds the share in the output of `mount`, whose lines look like
    /// `//user@server/share on /Volumes/share (smbfs, nodev)`.
    fn mount_point(&self, mounts: &str) -> Option<PathBuf> {
        let host_of = |address: &str| {
            let host = address.rsplit_once('@').map_or(address, |(_, host)| host);
            host.to_lowercase()
        };
        mounts.lines().find_map(|line| {
            let (source, rest) = line.strip_prefix("//")?.split_once(" on ")?;
            let (target, _) = rest.rsplit_once(" (")?;
            let (host, name) = source.split_once('/')?;
            let same = host_of(host) == host_of(&self.server)
                && decode(name).eq_ignore_ascii_case(&self.name);
            same.then(|| PathBuf::from(target))
        })
    }

    fn url(&self) -> String {
        format!("smb://{}/{}", self.server, encode(&self.name))
    }
}

pub fn is_full_path(path: &str) -> bool {
    Path::new(path).is_absolute() || Share::parse(path).is_some()
}

/// Connects to the shared folder if necessary. The password comes from the
/// keychain; only `may_ask` lets macOS ask for it.
pub fn open_destination(path: &str, may_ask: bool) -> Result<PathBuf, Error> {
    let Some(share) = Share::parse(path) else {
        return Ok(PathBuf::from(path));
    };
    let none: [&str; 0] = [];
    let mounted = share.mount_point(&text("/sbin/mount", &none)?);
    let root = match mounted {
        Some(root) => root,
        None => mount(&share.url(), may_ask)?,
    };
    Ok(root.join(share.folder))
}

#[link(name = "NetFS", kind = "framework")]
unsafe extern "C" {
    fn NetFSMountURLSync(
        url: CFURLRef,
        mount_path: CFURLRef,
        user: CFStringRef,
        password: CFStringRef,
        open_options: CFMutableDictionaryRef,
        mount_options: CFMutableDictionaryRef,
        mount_points: *mut CFArrayRef,
    ) -> i32;
}

fn mount(address: &str, may_ask: bool) -> Result<PathBuf, Error> {
    let text = CFString::new(address);
    // kNAUIOptionKey and its values, which the headers define as macros.
    let answer = if may_ask { "AllowUI" } else { "NoUI" };
    let options = CFMutableDictionary::from_CFType_pairs(&[(
        CFString::from_static_string("UIOption"),
        CFString::from_static_string(answer),
    )]);
    let mut points: CFArrayRef = ptr::null();
    // SAFETY: every argument is null or an object that outlives the call; the
    // returned objects are owned by this function.
    let (status, points) = unsafe {
        let url = CFURLCreateWithString(ptr::null(), text.as_concrete_TypeRef(), ptr::null());
        if url.is_null() {
            return Err(format!("{address} is not a valid address").into());
        }
        let url = CFURL::wrap_under_create_rule(url);
        let status = NetFSMountURLSync(
            url.as_concrete_TypeRef(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            options.as_concrete_TypeRef(),
            ptr::null_mut(),
            &mut points,
        );
        let points =
            (!points.is_null()).then(|| CFArray::<CFString>::wrap_under_create_rule(points));
        (status, points)
    };
    match points.as_ref().and_then(|points| points.get(0)) {
        Some(point) if status == 0 => Ok(PathBuf::from(point.to_string())),
        _ => Err(format!("cannot connect to {address}: {}", reason(status)).into()),
    }
}

fn reason(status: i32) -> String {
    match status {
        // ENETFSNOAUTHMECHSUPP and errAuthorizationInteractionNotAllowed
        -5997 | -60007 => "a password is needed; open AssetScan and send once".into(),
        // userCanceledErr
        -128 => "cancelled".into(),
        1.. => std::io::Error::from_raw_os_error(status).to_string(),
        other => format!("error {other}"),
    }
}

/// Resolves `%20` and the like.
fn decode(text: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, more)) = rest.split_first() {
        let code = more
            .get(..2)
            .filter(|_| *first == b'%')
            .and_then(|code| std::str::from_utf8(code).ok())
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &more[2..] } else { more };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'$' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_both_ways_to_write_a_share() {
        let share = Share::parse(r"\\Server\IT data\inventory\inbox").unwrap();
        assert_eq!(
            share,
            Share::parse("smb://Server/IT data/inventory/inbox/").unwrap()
        );
        assert_eq!(share.url(), "smb://Server/IT%20data");
        assert_eq!(share.folder, Path::new("inventory/inbox"));
        assert_eq!(Share::parse("/Volumes/inventory"), None);
        assert_eq!(Share::parse(r"\\server"), None);
        assert!(
            is_full_path("/Volumes/inventory")
                && is_full_path(r"\\a\b")
                && !is_full_path("inventory")
        );
    }

    #[test]
    fn finds_a_share_that_is_already_connected() {
        let mounts = "/dev/disk3s1 on / (apfs, sealed, local)\n\
            //GUEST:@server/IT%20data on /Volumes/IT data (smbfs, nodev, nosuid)\n\
            //me@other/inventory on /Volumes/inventory-1 (smbfs)\n";
        let point = |path| Share::parse(path).unwrap().mount_point(mounts);
        assert_eq!(
            point(r"\\SERVER\it data\x"),
            Some("/Volumes/IT data".into())
        );
        assert_eq!(
            point("//other/inventory"),
            Some("/Volumes/inventory-1".into())
        );
        assert_eq!(
            point("smb://you@other/inventory"),
            Some("/Volumes/inventory-1".into())
        );
        assert_eq!(point("//server/inventory"), None);
    }
}
