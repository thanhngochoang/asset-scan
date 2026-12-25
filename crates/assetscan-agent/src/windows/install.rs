//! `assetscan-agent install` and `uninstall`.

use std::fs;
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Command, Stdio};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::System::WindowsProgramming::DRIVE_REMOTE;
use windows::Win32::UI::Shell::{
    IsUserAnAdmin, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::PCWSTR;

use super::{CREATE_NO_WINDOW, Error, folders, wide};
use crate::settings::{FILE_NAME, PREFILL_FILE_NAME, Settings};
use crate::task::{TASK_NAME, TimeOfDay, definition};

const PROGRAM_NAME: &str = "assetscan-agent.exe";
/// The window, installed along when it is there.
const WINDOW_NAME: &str = "AssetScan.exe";

pub fn install(ini: Option<PathBuf>, time: TimeOfDay, show: fn(&str)) -> Result<(), Error> {
    require_administrator()?;
    let settings = Settings::load(ini, false)?;
    let ini = settings.file.as_deref().ok_or(
        "AssetScan.ini was not found. Create it with an [output] path, or pass /ini <file>.",
    )?;
    check_output(settings.config.output_path.as_deref())?;

    let data_folder = folders::system_data()?;
    let folder = folders::program()?;
    fs::create_dir_all(&folder)?;
    let program = folder.join(PROGRAM_NAME);
    let installed_ini = folder.join(FILE_NAME);
    // A running agent would lock its program file. Fails harmlessly when
    // there is no task yet.
    let _ = schtasks(&["/End", "/TN", TASK_NAME]);
    let source = std::env::current_exe()?;
    copy(&source, &program)?;
    let window = source.with_file_name(WINDOW_NAME);
    if window.is_file() {
        copy(&window, &folder.join(WINDOW_NAME))?;
    }
    copy(ini, &installed_ini)?;
    if let Some(prefill) = settings.prefill_file().filter(|file| file.is_file()) {
        copy(&prefill, &folder.join(PREFILL_FILE_NAME))?;
    }

    let xml = definition(
        &program.to_string_lossy(),
        &installed_ini.to_string_lossy(),
        time,
    );
    let xml_file = data_folder.join("task.xml");
    let utf16: Vec<u8> = format!("\u{feff}{xml}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(&xml_file, utf16)?;
    let xml_path = xml_file.to_string_lossy();
    let created = schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &xml_path, "/F"]);
    let _ = fs::remove_file(&xml_file);
    created?;

    show(&format!("Installed in {}", folder.display()));
    show(&format!("Runs every day within two hours after {time}"));
    match schtasks(&["/Run", "/TN", TASK_NAME]) {
        Ok(()) => show(&format!(
            "The first run has started; see {}",
            data_folder.join(crate::LOG_NAME).display()
        )),
        Err(error) => show(&format!(
            "Warning: the first run could not be started: {error}"
        )),
    }
    Ok(())
}

pub fn uninstall(show: fn(&str)) -> Result<(), Error> {
    require_administrator()?;
    if schtasks(&["/Query", "/TN", TASK_NAME]).is_ok() {
        let _ = schtasks(&["/End", "/TN", TASK_NAME]);
        schtasks(&["/Delete", "/TN", TASK_NAME, "/F"])?;
        show("The daily task was removed.");
    } else {
        show("There is no daily task.");
    }

    let folder = folders::program()?;
    for name in [PROGRAM_NAME, WINDOW_NAME] {
        let program = folder.join(name);
        match fs::remove_file(&program) {
            Ok(()) => show(&format!("Deleted {}", program.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            // Windows does not let a program delete itself.
            Err(error) => show(&format!(
                "Please delete {} yourself: {error}",
                program.display()
            )),
        }
    }
    // Succeeds only when no settings are left.
    if fs::remove_dir(&folder).is_err() && folder.exists() {
        show(&format!("Settings are kept in {}", folder.display()));
    }
    show("Collected data is kept in the AssetScan Agent folder of ProgramData.");
    Ok(())
}

/// Whether the daily task was installed. The task itself is only visible to
/// administrators.
pub fn is_installed() -> bool {
    folders::program().is_ok_and(|folder| folder.join(PROGRAM_NAME).is_file())
}

/// Installs from the window: Windows asks for an administrator, who runs the
/// command line program next to it.
pub fn request_install(settings: &Settings) -> Result<(), Error> {
    let ini = settings
        .file
        .as_deref()
        .ok_or("Choose the shared folder first.")?;
    check_output(settings.config.output_path.as_deref())?;
    let program = std::env::current_exe()?.with_file_name(PROGRAM_NAME);
    if !program.is_file() {
        return Err(format!("{PROGRAM_NAME} is missing next to this program.").into());
    }
    let verb = wide("runas");
    let file = wide(&program);
    let parameters = wide(format!("install /ini \"{}\"", ini.display()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the call; the process handle is closed once.
    let exit_code = unsafe {
        ShellExecuteExW(&mut info).map_err(|_| "The installation was cancelled.")?;
        let mut exit_code = 1;
        WaitForSingleObject(info.hProcess, INFINITE);
        let result = GetExitCodeProcess(info.hProcess, &mut exit_code);
        let _ = CloseHandle(info.hProcess);
        result?;
        exit_code
    };
    if exit_code == 0 {
        Ok(())
    } else {
        Err(
            "The installation failed. Run \"assetscan-agent install\" as administrator to see why."
                .into(),
        )
    }
}

fn require_administrator() -> Result<(), Error> {
    // SAFETY: takes no arguments.
    if unsafe { IsUserAnAdmin() }.as_bool() {
        Ok(())
    } else {
        Err("Run this command as administrator.".into())
    }
}

/// The task runs as SYSTEM, which has neither a current folder of its own nor
/// the network drives of a user.
fn check_output(path: Option<&str>) -> Result<(), Error> {
    let path = path
        .ok_or("Set the output folder in AssetScan.ini:\n[output]\npath=\\\\server\\inventory")?;
    if !Path::new(path).is_absolute() {
        return Err(format!("[output] path must be a full path, not \"{path}\"").into());
    }
    if let Some(Component::Prefix(prefix)) = Path::new(path).components().next()
        && let Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) = prefix.kind()
    {
        let root = wide(format!("{}:\\", letter as char));
        // SAFETY: the string is zero-terminated.
        if unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) } == DRIVE_REMOTE {
            return Err(format!(
                "\"{path}\" is on a network drive that the task cannot see. \
                 Use the \\\\server\\share form."
            )
            .into());
        }
    }
    Ok(())
}

/// Copies a file unless it already is the target.
fn copy(from: &Path, to: &Path) -> Result<(), Error> {
    let same = match (from.canonicalize(), to.canonicalize()) {
        (Ok(from), Ok(to)) => from == to,
        _ => false,
    };
    if !same {
        fs::copy(from, to).map_err(|error| {
            format!(
                "Cannot copy {} to {}: {error}",
                from.display(),
                to.display()
            )
        })?;
    }
    Ok(())
}

fn schtasks(arguments: &[&str]) -> Result<(), Error> {
    let program = folders::system32()?.join("schtasks.exe");
    let output = Command::new(program)
        .args(arguments)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(format!("schtasks {}: {message}", arguments[0]).into())
    }
}
