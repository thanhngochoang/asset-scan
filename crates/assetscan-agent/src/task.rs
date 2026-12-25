//! The definition of the daily scheduled task.

use std::fmt;

pub const TASK_NAME: &str = "AssetScan Agent";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeOfDay {
    hour: u8,
    minute: u8,
}

impl TimeOfDay {
    pub const NOON: Self = Self {
        hour: 12,
        minute: 0,
    };

    /// Reads a 24-hour time such as `07:30`.
    pub fn parse(text: &str) -> Option<Self> {
        let (hour, minute) = text.split_once(':')?;
        let number = |part: &str, limit: u8| {
            let well_formed = part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
            part.parse()
                .ok()
                .filter(|value| well_formed && *value < limit)
        };
        Some(Self {
            hour: number(hour, 24)?,
            minute: number(minute, 60)?,
        })
    }

    /// Minutes since midnight.
    pub fn minutes(self) -> u32 {
        u32::from(self.hour) * 60 + u32::from(self.minute)
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

/// Task Scheduler XML: daily as SYSTEM, spread over two hours so that the
/// computers do not all write to the share at once, and caught up when the
/// computer was off.
pub fn definition(program: &str, ini: &str, time: TimeOfDay) -> String {
    let program = escape(program);
    let arguments = escape(&format!("/silent /ini \"{ini}\""));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Collects the hardware and software inventory of this computer.</Description>
  </RegistrationInfo>
  <Triggers>
    <CalendarTrigger>
      <StartBoundary>2026-01-01T{time}:00</StartBoundary>
      <Enabled>true</Enabled>
      <RandomDelay>PT2H</RandomDelay>
      <ScheduleByDay>
        <DaysInterval>1</DaysInterval>
      </ScheduleByDay>
    </CalendarTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-18</UserId>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT1H</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{program}</Command>
      <Arguments>{arguments}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_the_daily_run() {
        let time = TimeOfDay::parse("07:05").unwrap();
        let xml = definition(r"C:\R&D\assetscan-agent.exe", r"C:\R&D\AssetScan.ini", time);
        assert!(xml.contains("<StartBoundary>2026-01-01T07:05:00</StartBoundary>"));
        assert!(xml.contains(r"<Command>C:\R&amp;D\assetscan-agent.exe</Command>"));
        assert!(
            xml.contains(
                r"<Arguments>/silent /ini &quot;C:\R&amp;D\AssetScan.ini&quot;</Arguments>"
            )
        );
    }

    #[test]
    fn accepts_only_complete_times() {
        for wrong in ["", "7:30", "24:00", "12:60", "12", "+1:00", "12:00:00"] {
            assert_eq!(TimeOfDay::parse(wrong), None, "{wrong}");
        }
        assert_eq!(TimeOfDay::NOON.to_string(), "12:00");
    }
}
