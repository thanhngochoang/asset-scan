//! Runs Oracle's own inventory command.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::Error;

const TIMEOUT: Duration = Duration::from_secs(300);

/// Returns the raw output, or `None` when Oracle is not installed.
pub fn list_inventory() -> Result<Option<Vec<u8>>, Error> {
    let Some(home) = std::env::var_os("ORACLE_HOME").filter(|home| !home.is_empty()) else {
        return Ok(None);
    };
    let program = PathBuf::from(home).join("OPatch").join("opatch.bat");
    let mut child = Command::new(&program)
        .arg("lsinventory")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("cannot start {}: {error}", program.display()))?;
    let mut stdout = child.stdout.take().ok_or("opatch has no output")?;

    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout.read_to_end(&mut output).map(|_| output);
        let _ = sender.send(result);
    });
    match receiver.recv_timeout(TIMEOUT) {
        Ok(output) => {
            let output = output?;
            let status = child.wait()?;
            if status.success() {
                Ok(Some(output))
            } else {
                Err(format!("opatch failed ({status})").into())
            }
        }
        Err(_) => {
            let _ = child.kill();
            Err("opatch did not finish within five minutes".into())
        }
    }
}
