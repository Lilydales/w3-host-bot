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

/// Local date "YYYY-MM-DD" (the PC's time zone).
pub fn today() -> String {
    let (y, m, d) = local_ymd();
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(windows)]
fn local_ymd() -> (u16, u16, u16) {
    let mut now = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now) };
    (now.wYear, now.wMonth, now.wDay)
}

#[cfg(not(windows))]
fn local_ymd() -> (u16, u16, u16) {
    // UTC civil date; only used off Windows (tests).
    let days = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y as u16, m as u16, d as u16)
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
        let today = super::today();
        assert_eq!(today.len(), 10);
        assert_eq!(today.as_bytes()[4], b'-');
        let clock = super::clock();
        assert_eq!(clock.len(), 8);
        assert_eq!(clock.as_bytes()[2], b':');
    }
}
