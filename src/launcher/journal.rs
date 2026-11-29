use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Keep actionable status/command messages locally; never persist wire payloads.
pub fn append(directory: &Path, elapsed: u64, message: &str) {
    let _ = write(directory, elapsed, message);
}

fn write(directory: &Path, elapsed: u64, message: &str) -> std::io::Result<()> {
    let directory = directory.join("logs");
    fs::create_dir_all(&directory)?;
    let current = directory.join("hosting.log");
    if fs::metadata(&current).is_ok_and(|m| m.len() >= 2 * 1024 * 1024) {
        let previous = directory.join("hosting.previous.log");
        if previous.is_file() {
            fs::remove_file(&previous)?;
        }
        fs::rename(&current, previous)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(current)?;
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    writeln!(
        file,
        "{} unix={unix} elapsed={elapsed}s {}",
        clock(),
        message.replace(['\r', '\n'], " ")
    )
}

/// Local wall-clock time "HH:MM:SS" (the PC's time zone).
pub fn clock() -> String {
    let (h, m, s) = local_hms();
    format!("{h:02}:{m:02}:{s:02}")
}

#[cfg(windows)]
fn local_hms() -> (u16, u16, u16) {
    let mut now = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now) };
    (now.wHour, now.wMinute, now.wSecond)
}

#[cfg(not(windows))]
fn local_hms() -> (u16, u16, u16) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() % 86_400;
    ((secs / 3600) as u16, (secs % 3600 / 60) as u16, (secs % 60) as u16)
}

/// "1:02:03" or "2:03" for a running time in seconds.
pub fn duration(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod clock_tests {
    #[test]
    fn running_time_reads_naturally() {
        assert_eq!(super::duration(0), "0:00");
        assert_eq!(super::duration(125), "2:05");
        assert_eq!(super::duration(3 * 3600 + 62), "3:01:02");
        let clock = super::clock();
        assert_eq!(clock.len(), 8);
        assert_eq!(clock.as_bytes()[2], b':');
    }
}
