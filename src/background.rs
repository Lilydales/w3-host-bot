//! Launch and window ownership are isolated from the hosting state machine.

/// Set in Player mode (and while joining) so the game and launcher are neither hidden
/// nor muted, unless `RUN_IN_BACKGROUND` asks to hide the game between matches.
pub static KEEP_VISIBLE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// Player mode and joining: keep Warcraft III hidden (and muted) except while a match
/// is on screen. Set by the launcher and changeable at any time; turning it off shows
/// the game on the next controller tick.
pub static RUN_IN_BACKGROUND: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// A match is loading or running (not the results screen). Set every tick by the
/// hosting or joining worker.
pub static SHOW_GAME: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Whether the game window should be visible now.
pub fn keep_visible() -> bool {
    use std::sync::atomic::Ordering::SeqCst;
    KEEP_VISIBLE.load(SeqCst) && (!RUN_IN_BACKGROUND.load(SeqCst) || SHOW_GAME.load(SeqCst))
}
#[cfg(windows)]
mod native {
    use std::{
        mem::{size_of, zeroed},
        path::PathBuf,
        ptr::null,
        sync::atomic::AtomicBool,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::Threading::{
            CreateMutexW, CreateProcessW, OpenProcess, PROCESS_INFORMATION,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
            QueryFullProcessImageNameW, ReleaseMutex, STARTF_USESHOWWINDOW, STARTUPINFOW,
            TerminateProcess, WaitForSingleObject,
        },
        UI::WindowsAndMessaging::SW_HIDE,
    };

    pub struct Background {
        pid: u32,
        guard: Option<crate::background_window::Guard>,
        audio: Option<crate::background_audio::Guard>,
        process: HANDLE,
        /// When the game was last shown (guard dropped) and last checked for leftovers.
        revealed_at: Option<Instant>,
        checked_at: Option<Instant>,
    }

    pub struct HostLease(HANDLE);
    impl HostLease {
        pub fn acquire() -> Result<Self, String> {
            Self::named("Local\\GHostReborn.Hosting")
        }
        fn named(name: &str) -> Result<Self, String> {
            let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            let mutex = unsafe { CreateMutexW(null(), 1, name.as_ptr()) };
            if mutex.is_null() {
                return Err("Cannot acquire the local hosting lock.".into());
            }
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe {
                    CloseHandle(mutex);
                }
                return Err("Another GHost Reforged controller is already running.".into());
            }
            Ok(Self(mutex))
        }
    }
    impl Drop for HostLease {
        fn drop(&mut self) {
            unsafe {
                ReleaseMutex(self.0);
                CloseHandle(self.0);
            }
        }
    }

    pub(crate) fn launch(
        quiet: &mut crate::background_launcher::Launch,
        stop: &AtomicBool,
        deadline: Instant,
    ) -> Result<Option<Background>, String> {
        // Battle.net and the game are often installed outside C:\Program Files (x86).
        if let Some(launcher) = crate::battlenet::find_launcher() {
            // The sign-in state read from Battle.net's log is only a hint (the log can
            // rotate or miss the sign-in line), so it never blocks the launch: Battle.net
            // shows its own login screen if it really is signed out.
            quiet.prepare(&launcher, stop, deadline)?;
            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(None);
            }
            spawn(&launcher, "--exec=\"launch W3\"")?;
            quiet.requested();
            return Ok(None);
        }
        let Some(path) = crate::battlenet::find_game() else {
            return Err("Battle.net and Warcraft III were not found. Start Warcraft III, then click Host.".into());
        };
        Ok(Some(Background::attach(spawn(
            &path,
            "-launch -windowmode windowed",
        )?)?))
    }

    pub(crate) fn spawn(path: &std::path::Path, arguments: &str) -> Result<u32, String> {
        let mut command: Vec<u16> = format!("\"{}\" {arguments}", path.display())
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let executable: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let directory: Vec<u16> = path
            .parent()
            .unwrap()
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut startup: STARTUPINFOW = unsafe { zeroed() };
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        startup.dwFlags = STARTF_USESHOWWINDOW;
        startup.wShowWindow = SW_HIDE as u16;
        let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
        if unsafe {
            CreateProcessW(
                executable.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                directory.as_ptr(),
                &startup,
                &mut info,
            )
        } == 0
        {
            return Err("The game launcher could not be started.".into());
        }
        unsafe {
            CloseHandle(info.hThread);
            CloseHandle(info.hProcess);
        }
        Ok(info.dwProcessId)
    }

    impl Background {
        pub fn attach(pid: u32) -> Result<Self, String> {
            let process = unsafe {
                OpenProcess(
                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    0,
                    pid,
                )
            };
            if process.is_null() {
                return Err("Cannot retain the Warcraft III process handle.".into());
            }
            Ok(Self {
                pid,
                guard: None,
                audio: None,
                process,
                revealed_at: None,
                checked_at: None,
            })
        }
        pub fn terminate(&mut self) -> Result<(), String> {
            // The retained handle identifies this client even if Windows reuses its PID.
            if unsafe { WaitForSingleObject(self.process, 0) } == 0 {
                self.audio = None;
                self.guard = None;
                return Ok(());
            }
            let mut path = [0u16; 32768];
            let mut length = path.len() as u32;
            if unsafe {
                QueryFullProcessImageNameW(self.process, 0, path.as_mut_ptr(), &mut length)
            } == 0
            {
                return Err("Cannot verify the client before restarting it.".into());
            }
            let path = PathBuf::from(String::from_utf16_lossy(&path[..length as usize]));
            if !path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("Warcraft III.exe"))
            {
                return Err("The retained process is not Warcraft III.".into());
            }
            if unsafe { TerminateProcess(self.process, 0) } == 0
                || unsafe { WaitForSingleObject(self.process, 5000) } != 0
            {
                return Err("Warcraft III did not close; restart was stopped.".into());
            }
            self.guard = None;
            self.audio = None;
            Ok(())
        }
        pub(crate) fn running(&self) -> bool {
            unsafe { WaitForSingleObject(self.process, 0) != 0 }
        }
        pub fn pid(&self) -> u32 {
            self.pid
        }
        pub fn reveal(&mut self) {
            self.audio = None;
            if self.guard.take().is_some() {
                self.revealed_at = Some(Instant::now());
            }
        }
        /// While the game should be visible, checks every 2 s (after giving the guard's
        /// own restore a moment) that the window really came back and can take input.
        fn keep_shown(&mut self) {
            let now = Instant::now();
            if self.revealed_at.is_some_and(|at| now - at < Duration::from_millis(1500))
                || self.checked_at.is_some_and(|at| now - at < Duration::from_secs(2))
                || !self.running()
            {
                return;
            }
            self.checked_at = Some(now);
            crate::background_window::ensure_shown(self.pid);
        }
        pub fn hide(&mut self) -> Result<(), String> {
            self.hide_until(
                &AtomicBool::new(false),
                Instant::now() + Duration::from_secs(2),
            )
        }
        pub(crate) fn hide_until(
            &mut self,
            stop: &AtomicBool,
            deadline: Instant,
        ) -> Result<(), String> {
            if super::keep_visible() {
                // Shown again (and unmuted) when hiding is not wanted any more, e.g. a
                // player-mode match started or "W3 in background" was switched off.
                self.reveal();
                self.keep_shown();
                return Ok(());
            }
            if self.audio.is_none() {
                self.audio = Some(crate::background_audio::Guard::start(self.pid)?);
            }
            if self
                .guard
                .as_ref()
                .is_some_and(|guard| guard.check().is_err())
            {
                self.guard = None;
            }
            if let Some(guard) = &self.guard {
                guard.check()?;
            } else {
                self.guard = Some(
                    crate::background_window::Guard::start_until(self.pid, stop, deadline)
                        .map_err(|error| format!("Warcraft III: {error}"))?,
                );
            }
            Ok(())
        }
    }

    impl Drop for Background {
        fn drop(&mut self) {
            self.reveal();
            if self.running() {
                // Nobody ticks this game any more (e.g. the join watcher stopped), so
                // check once the guard's own restore has finished that it really is back.
                let pid = self.pid;
                let _ = std::thread::Builder::new()
                    .name("ghost-reveal-check".into())
                    .spawn(move || {
                        for wait in [1500, 2500] {
                            std::thread::sleep(Duration::from_millis(wait));
                            crate::background_window::ensure_shown(pid);
                        }
                    });
            }
            unsafe {
                CloseHandle(self.process);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn background_play_shows_the_game_only_during_a_match() {
            use std::sync::atomic::Ordering::SeqCst;
            let _test = crate::background_window::TEST_PRESENTATION.lock().unwrap();
            let saved = (
                super::super::KEEP_VISIBLE.load(SeqCst),
                super::super::RUN_IN_BACKGROUND.load(SeqCst),
                super::super::SHOW_GAME.load(SeqCst),
            );
            super::super::KEEP_VISIBLE.store(false, SeqCst);
            assert!(!super::super::keep_visible(), "the observer bot always hides");
            super::super::KEEP_VISIBLE.store(true, SeqCst);
            super::super::RUN_IN_BACKGROUND.store(false, SeqCst);
            assert!(super::super::keep_visible());
            super::super::RUN_IN_BACKGROUND.store(true, SeqCst);
            super::super::SHOW_GAME.store(false, SeqCst);
            assert!(!super::super::keep_visible());
            super::super::SHOW_GAME.store(true, SeqCst);
            assert!(super::super::keep_visible());
            super::super::KEEP_VISIBLE.store(saved.0, SeqCst);
            super::super::RUN_IN_BACKGROUND.store(saved.1, SeqCst);
            super::super::SHOW_GAME.store(saved.2, SeqCst);
        }
        #[test]
        fn capture_cannot_block_the_hosting_loop() {
            let _test = crate::background_window::TEST_PRESENTATION.lock().unwrap();
            let mut background = Background::attach(std::process::id()).unwrap();
            background.hide().unwrap();
            let held = crate::window_capture::window_access();
            let started = std::time::Instant::now();
            background.hide().unwrap();
            assert!(started.elapsed() < std::time::Duration::from_millis(100));
            drop(held);
        }
        #[test]
        fn windows_host_lock_excludes_a_second_controller_and_releases() {
            let name = format!("Local\\GHostReborn.Test.{}", std::process::id());
            let first = HostLease::named(&name).unwrap();
            assert!(HostLease::named(&name).is_err());
            drop(first);
            assert!(HostLease::named(&name).is_ok());
        }
    }
}

#[cfg(windows)]
pub use crate::background_audio::Silence;
#[cfg(windows)]
pub use native::*;

#[cfg(not(windows))]
#[derive(Default)]
pub struct Silence;
#[cfg(not(windows))]
impl Silence {
    pub fn target(&mut self, _: Option<u32>) {}
    pub fn error(&self) -> Option<String> {
        None
    }
}

#[cfg(not(windows))]
pub struct Background;
#[cfg(not(windows))]
pub struct HostLease;
#[cfg(not(windows))]
impl HostLease {
    pub fn acquire() -> Result<Self, String> {
        Err("Hosting requires Windows.".into())
    }
}
#[cfg(not(windows))]
impl Background {
    pub fn attach(_: u32) -> Result<Self, String> {
        Ok(Self)
    }
    pub(crate) fn running(&self) -> bool {
        false
    }
    pub fn pid(&self) -> u32 {
        0
    }
    pub fn hide(&mut self) -> Result<(), String> {
        Ok(())
    }
    pub(crate) fn hide_until(
        &mut self,
        _: &std::sync::atomic::AtomicBool,
        _: std::time::Instant,
    ) -> Result<(), String> {
        Ok(())
    }
    pub fn reveal(&mut self) {}
    pub fn terminate(&mut self) -> Result<(), String> {
        Err("Restarting Warcraft III requires Windows.".into())
    }
}
#[cfg(not(windows))]
pub(crate) fn launch(
    _: &mut LauncherLaunch,
    _: &std::sync::atomic::AtomicBool,
    _: std::time::Instant,
) -> Result<Option<Background>, String> {
    Err("Background hosting requires Windows.".into())
}

#[cfg(windows)]
pub(crate) use crate::background_launcher::Launch as LauncherLaunch;
#[cfg(not(windows))]
#[derive(Default)]
pub(crate) struct LauncherLaunch;
#[cfg(not(windows))]
impl LauncherLaunch {
    pub(crate) fn poll(
        &mut self,
        _: &std::sync::atomic::AtomicBool,
        _: std::time::Instant,
    ) -> Result<(), String> {
        Ok(())
    }
    pub(crate) fn retry_if_needed(
        &mut self,
        _: bool,
        _: &std::sync::atomic::AtomicBool,
        _: std::time::Instant,
    ) -> Result<(), String> {
        Ok(())
    }
    pub(crate) fn complete(&mut self) {}
    pub(crate) fn watch(
        &mut self,
        stop: &std::sync::atomic::AtomicBool,
        deadline: std::time::Instant,
    ) -> Result<(), String> {
        self.poll(stop, deadline)
    }
}
