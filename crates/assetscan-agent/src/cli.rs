//! Command line, with Windows style and plain options.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::task::TimeOfDay;

pub const VERSION: &str = concat!("AssetScan agent ", env!("CARGO_PKG_VERSION"));

pub const USAGE: &str = "\
AssetScan agent - collects the hardware and software of this computer

  assetscan-agent /silent [/ini <file>]
      Collect once and write the Excel file.

  assetscan-agent install [/ini <file>] [/time <HH:MM>]
      Collect every day, up to two hours after the given time (default
      12:00). Windows: copies the agent to Program Files and runs it as
      SYSTEM; needs administrator rights. Mac: runs for the current user and
      also after signing in.

  assetscan-agent uninstall
      Remove the daily task and the program. Settings and data are kept.

  assetscan-agent --version

Without /ini, AssetScan.ini is read from the current folder, from the folder of the
program or from the data folder of the agent.

Exit codes: 0 done, 1 failed, 2 wrong usage, 3 collected but not delivered yet";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Silent {
        ini: Option<PathBuf>,
    },
    Install {
        ini: Option<PathBuf>,
        time: TimeOfDay,
    },
    Uninstall,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum UsageError {
    #[error("Unknown argument: {0}")]
    Unknown(String),
    #[error("{0} needs a value")]
    MissingValue(&'static str),
    #[error("Use only one of /silent, install and uninstall")]
    SeveralCommands,
    #[error("{0} cannot be used here")]
    NotAllowed(&'static str),
    #[error("\"{0}\" is not a time such as 12:00")]
    InvalidTime(String),
}

#[derive(Clone, Copy)]
enum Action {
    Help,
    Version,
    Silent,
    Install,
    Uninstall,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut args = args.into_iter();
    let mut action = None;
    let mut ini = None;
    let mut time = None;
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().to_lowercase();
        let found = match text.as_str() {
            "/silent" => Action::Silent,
            "install" => Action::Install,
            "uninstall" => Action::Uninstall,
            "help" | "/?" | "-h" | "--help" => Action::Help,
            "version" | "-v" | "--version" => Action::Version,
            "/ini" => {
                let value = args.next().ok_or(UsageError::MissingValue("/ini"))?;
                ini = Some(PathBuf::from(value));
                continue;
            }
            "/time" => {
                let value = args.next().ok_or(UsageError::MissingValue("/time"))?;
                let value = value.to_string_lossy();
                let parsed = TimeOfDay::parse(&value)
                    .ok_or_else(|| UsageError::InvalidTime(value.into_owned()))?;
                time = Some(parsed);
                continue;
            }
            _ => return Err(UsageError::Unknown(arg.to_string_lossy().into_owned())),
        };
        if action.replace(found).is_some() {
            return Err(UsageError::SeveralCommands);
        }
    }

    let action = action.unwrap_or(Action::Help);
    if time.is_some() && !matches!(action, Action::Install) {
        return Err(UsageError::NotAllowed("/time"));
    }
    if ini.is_some() && !matches!(action, Action::Silent | Action::Install) {
        return Err(UsageError::NotAllowed("/ini"));
    }
    Ok(match action {
        Action::Help => Command::Help,
        Action::Version => Command::Version,
        Action::Silent => Command::Silent { ini },
        Action::Install => Command::Install {
            ini,
            time: time.unwrap_or(TimeOfDay::NOON),
        },
        Action::Uninstall => Command::Uninstall,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_text(line: &str) -> Result<Command, UsageError> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn accepts_windows_style_options() {
        let ini = Some(PathBuf::from("C:\\AssetScan.ini"));
        assert_eq!(parse_text("/silent"), Ok(Command::Silent { ini: None }));
        assert_eq!(
            parse_text("/INI C:\\AssetScan.ini /Silent"),
            Ok(Command::Silent { ini })
        );
    }

    #[test]
    fn reads_the_installation_time() {
        let time = TimeOfDay::parse("07:30").unwrap();
        assert_eq!(
            parse_text("install /time 07:30"),
            Ok(Command::Install { ini: None, time })
        );
        assert_eq!(
            parse_text("install /time 25:00"),
            Err(UsageError::InvalidTime("25:00".into()))
        );
    }

    #[test]
    fn rejects_mistakes() {
        assert_eq!(parse_text(""), Ok(Command::Help));
        assert_eq!(
            parse_text("/silnet"),
            Err(UsageError::Unknown("/silnet".into()))
        );
        assert_eq!(
            parse_text("/silent /ini"),
            Err(UsageError::MissingValue("/ini"))
        );
        assert_eq!(
            parse_text("install uninstall"),
            Err(UsageError::SeveralCommands)
        );
        assert_eq!(
            parse_text("/silent /time 07:30"),
            Err(UsageError::NotAllowed("/time"))
        );
        assert_eq!(
            parse_text("uninstall /ini x"),
            Err(UsageError::NotAllowed("/ini"))
        );
    }
}
