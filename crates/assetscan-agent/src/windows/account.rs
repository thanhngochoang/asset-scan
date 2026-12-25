//! Who runs the agent and who uses the computer.

use std::ptr;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSActive, WTSEnumerateSessionsW, WTSFreeMemory,
    WTSGetActiveConsoleSessionId, WTSQuerySessionInformationW, WTSUserName,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::core::PWSTR;
use winreg::RegKey;
use winreg::enums::HKEY_USERS;

use super::{Error, read};

const SYSTEM_SID: &str = "S-1-5-18";

pub struct Account {
    sid: String,
}

impl Account {
    pub fn current() -> Result<Self, Error> {
        Ok(Self {
            sid: process_sid()?,
        })
    }

    pub fn is_system(&self) -> bool {
        self.sid == SYSTEM_SID
    }

    /// The users whose software belongs to this inventory: everyone whose
    /// registry is loaded when running as SYSTEM, otherwise the own user.
    pub fn inventoried_users(&self) -> Vec<String> {
        if !self.is_system() {
            return vec![self.sid.clone()];
        }
        RegKey::predef(HKEY_USERS)
            .enum_keys()
            .filter_map(Result::ok)
            .filter(|name| is_person(name))
            .collect()
    }

    /// Name of the person at the computer, if anyone is signed in.
    pub fn person(&self) -> Option<String> {
        let name = if self.is_system() {
            signed_in_user()
        } else {
            own_name()
        };
        name.filter(|name| !name.is_empty())
    }
}

/// Local, domain and Microsoft Entra accounts, without their `_Classes` twin.
fn is_person(sid: &str) -> bool {
    (sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-")) && !sid.ends_with("_Classes")
}

fn process_sid() -> Result<String, Error> {
    let mut token = HANDLE::default();
    // SAFETY: the pseudo handle is always valid; `token` receives the result.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)? };
    let sid = token_sid(token);
    // SAFETY: opened above and not used afterwards.
    let _ = unsafe { CloseHandle(token) };
    sid
}

fn token_sid(token: HANDLE) -> Result<String, Error> {
    // u64 elements give the alignment that TOKEN_USER needs. A SID has at most
    // 68 bytes.
    let mut buffer = [0_u64; 32];
    let mut length = 0;
    // SAFETY: the buffer is writable for the given size and outlives the SID
    // pointer read from it; the returned string is copied before it is freed.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut length,
        )?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let sid = read(text);
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sid)
    }
}

fn own_name() -> Option<String> {
    let mut buffer = [0_u16; 257];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` is the capacity of the buffer.
    unsafe {
        GetUserNameW(Some(PWSTR(buffer.as_mut_ptr())), &mut length).ok()?;
        Some(read(PWSTR(buffer.as_mut_ptr())))
    }
}

/// Prefers the person at the screen to those connected remotely.
fn signed_in_user() -> Option<String> {
    let mut sessions: *mut WTS_SESSION_INFOW = ptr::null_mut();
    let mut count = 0;
    // SAFETY: on success `sessions` points to `count` entries until it is
    // freed; only plain numbers are copied out of it.
    let mut active: Vec<u32> = unsafe {
        WTSEnumerateSessionsW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            0,
            1,
            &mut sessions,
            &mut count,
        )
        .ok()?;
        let ids = std::slice::from_raw_parts(sessions, count as usize)
            .iter()
            .filter(|session| session.State == WTSActive)
            .map(|session| session.SessionId)
            .collect();
        WTSFreeMemory(sessions.cast());
        ids
    };
    // SAFETY: takes no arguments.
    let console = unsafe { WTSGetActiveConsoleSessionId() };
    active.sort_by_key(|id| *id != console);
    active
        .into_iter()
        .filter_map(session_user)
        .find(|name| !name.is_empty())
}

fn session_user(session: u32) -> Option<String> {
    let mut name = PWSTR::null();
    let mut bytes = 0;
    // SAFETY: on success `name` is a zero-terminated string until it is freed.
    unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            session,
            WTSUserName,
            &mut name,
            &mut bytes,
        )
        .ok()?;
        let user = read(name);
        WTSFreeMemory(name.0.cast());
        Some(user)
    }
}
