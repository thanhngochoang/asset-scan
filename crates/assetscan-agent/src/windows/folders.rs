//! Folders of the agent.
//!
//! As SYSTEM the agent copies and deletes files in its data folder. If users
//! could write there, links placed in it would let them read or overwrite any
//! file. The folder therefore only admits administrators, and the agent
//! refuses one that was prepared by somebody else.

use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SDDL_REVISION_1,
    SE_FILE_OBJECT,
};
use windows::Win32::Security::{
    DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    SECURITY_ATTRIBUTES,
};
use windows::Win32::Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_System,
    KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use super::{Error, read, wide};

const NAME: &str = "AssetScan Agent";
/// Full control for SYSTEM and administrators, nothing inherited.
const PRIVATE_ACCESS: &str = "(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

fn known(id: &GUID) -> Result<PathBuf, Error> {
    // SAFETY: the returned string is copied before it is freed.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let text = read(path);
        CoTaskMemFree(Some(path.0.cast()));
        Ok(text.into())
    }
}

pub fn program() -> Result<PathBuf, Error> {
    Ok(known(&FOLDERID_ProgramFiles)?.join(NAME))
}

pub fn system32() -> Result<PathBuf, Error> {
    known(&FOLDERID_System)
}

/// Whether only administrators can change the file, judged by its place.
pub fn is_protected(file: &Path) -> bool {
    let Ok(programs) = known(&FOLDERID_ProgramFiles).and_then(|path| Ok(path.canonicalize()?))
    else {
        return false;
    };
    file.canonicalize()
        .is_ok_and(|file| file.starts_with(programs))
}

/// Data folder of a run started by a person.
pub fn personal_data() -> Result<PathBuf, Error> {
    let folder = known(&FOLDERID_LocalAppData)?.join(NAME);
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// Data folder of the scheduled task, created on first use.
pub fn system_data() -> Result<PathBuf, Error> {
    let folder = known(&FOLDERID_ProgramData)?.join(NAME);
    match create_private(&folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let metadata = fs::symlink_metadata(&folder)?;
    let is_link = metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
    let sddl = owner_and_access(&folder)?;
    if metadata.is_dir() && !is_link && is_private(&sddl) {
        Ok(folder)
    } else {
        Err(format!(
            "{} may be open to people other than administrators ({sddl}). \
             Check its content, delete it and run the installation again.",
            folder.display()
        )
        .into())
    }
}

fn create_private(folder: &Path) -> io::Result<()> {
    let sddl = wide(format!("O:BAD:P{PRIVATE_ACCESS}"));
    let path = wide(folder);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: both strings are zero-terminated; the descriptor lives until it
    // is freed at the end.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let created = CreateDirectoryW(PCWSTR(path.as_ptr()), Some(&attributes));
        LocalFree(Some(HLOCAL(descriptor.0)));
        // Keeps the Windows error code, which the caller looks at.
        created.map_err(|error| io::Error::from_raw_os_error(error.code().0 & 0xFFFF))
    }
}

/// Whether owner and access are those that [`create_private`] sets.
fn is_private(sddl: &str) -> bool {
    let Some((owner, access)) = sddl.split_once("D:") else {
        return false;
    };
    let (flags, entries) = access.split_at(access.find('(').unwrap_or(access.len()));
    matches!(owner, "O:BA" | "O:SY") && flags.contains('P') && entries == PRIVATE_ACCESS
}

fn owner_and_access(folder: &Path) -> Result<String, Error> {
    let path = wide(folder);
    let information = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let mut text = PWSTR::null();
    // SAFETY: the path is zero-terminated; both results are copied before they
    // are freed.
    unsafe {
        GetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            information,
            None,
            None,
            None,
            None,
            &mut descriptor,
        )
        .ok()?;
        let converted = ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            SDDL_REVISION_1,
            information,
            &mut text,
            None,
        );
        LocalFree(Some(HLOCAL(descriptor.0)));
        converted?;
        let sddl = read(text);
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sddl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_private_access_list() {
        let private = |head: &str| is_private(&format!("{head}{PRIVATE_ACCESS}"));
        assert!(private("O:BAD:P"));
        assert!(private("O:SYD:PAI"));
        assert!(!private("O:BAD:AI"), "inherits from ProgramData");
        assert!(!private("O:S-1-5-21-1-2-3-1001D:P"), "owned by a user");
        assert!(!is_private(&format!(
            "O:BAD:P{PRIVATE_ACCESS}(A;;0x1200a9;;;BU)"
        )));
        assert!(!is_private("O:BA"));
    }
}
