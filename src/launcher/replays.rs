//! After each Play-as-host match: read `LastReplay.w3g`, list who left early and apply
//! the early-leave ban rule.
//!
//! The replay folder is found automatically (`Documents/Warcraft III/BattleNet/<n>/Replay`,
//! newest first). If it cannot be found the Hosting page asks for it, with a folder
//! picker; the choice is saved in `replay-folder.txt` in the data folder.
use super::{
    app::{App, Message},
    ban_list::EARLY_END_SECONDS,
    profile::EarlyLeaveRule,
};
use ghost_reforged::replay::{self, FILE_NAME, Summary};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, SystemTime},
};

/// Players recorded as leaving within this long of the end left with everyone else.
pub const END_GRACE_MS: u64 = 3_000;
const SAVED_FOLDER: &str = "replay-folder.txt";

#[derive(Debug, Clone, PartialEq)]
pub enum ReplayError {
    /// No replay folder could be found, or the replay was not written for this match.
    Missing(String),
    Unreadable(String),
}

/// Replay folder names used by different Warcraft III versions.
const FOLDERS: [&str; 2] = ["Replay", "Replays"];

/// Every place a `LastReplay.w3g` can be, under `Documents/Warcraft III`.
pub fn candidates(root: &Path) -> Vec<PathBuf> {
    let mut bases = vec![root.to_path_buf()];
    if let Ok(accounts) = std::fs::read_dir(root.join("BattleNet")) {
        bases.extend(accounts.flatten().map(|account| account.path()));
    }
    bases
        .into_iter()
        .flat_map(|base| FOLDERS.map(|folder| base.join(folder).join(FILE_NAME)))
        .collect()
}

/// Newest replay (`*.w3g`, any name) in the standard replay folders. Some setups save
/// matches under their own names (or into `Autosaved`) instead of `LastReplay.w3g`.
fn newest_any(root: &Path) -> Option<PathBuf> {
    let mut folders: Vec<PathBuf> = candidates(root)
        .into_iter()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .collect();
    let extra: Vec<PathBuf> = folders.iter().map(|f| f.join("Autosaved")).collect();
    folders.extend(extra);
    folders
        .into_iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flat_map(|entries| entries.flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("w3g")))
        .filter_map(|path| Some((std::fs::metadata(&path).ok()?.modified().ok()?, path)))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

/// Newest `LastReplay.w3g` under the standard Warcraft III folders.
pub fn auto_find() -> Option<PathBuf> {
    let root = super::maps::documents_directory()?.join("Warcraft III");
    candidates(&root)
        .into_iter()
        .filter_map(|path| Some((std::fs::metadata(&path).ok()?.modified().ok()?, path)))
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

pub fn load_folder(data: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(data.join(SAVED_FOLDER)).ok()?;
    let folder = PathBuf::from(text.trim());
    (!text.trim().is_empty()).then_some(folder)
}

fn save_folder(data: &Path, folder: Option<&Path>) -> Result<(), String> {
    let file = data.join(SAVED_FOLDER);
    match folder {
        Some(folder) => std::fs::write(file, folder.to_string_lossy().as_bytes()),
        None => match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
    .map_err(|e| format!("The replay folder could not be saved: {e}"))
}

/// When a leave counts as early, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Leaving before this is always early.
    pub limit_ms: u64,
    /// Leaving within this of the end is not early (unless before `limit_ms`).
    pub buffer_ms: u64,
}

impl Window {
    pub fn from_minutes(limit: u32, buffer: u32) -> Self {
        Self {
            limit_ms: u64::from(limit) * 60_000,
            buffer_ms: u64::from(buffer) * 60_000,
        }
    }

    /// Whether a leave at `at_ms` in a match of `length_ms` counts as leaving early.
    /// Everyone is recorded leaving at the very end; those never count.
    pub fn is_early(self, at_ms: u64, length_ms: u64) -> bool {
        at_ms + END_GRACE_MS < length_ms
            && (at_ms < self.limit_ms || at_ms + self.buffer_ms < length_ms)
    }
}

/// Leaves that count as early under `window`, in order.
pub fn early<'a>(summary: &'a Summary, window: Window) -> Vec<&'a replay::Leave> {
    summary
        .leaves
        .iter()
        .filter(|leave| window.is_early(leave.at_ms, summary.length_ms))
        .collect()
}

/// Leaves in the end buffer: not early, but before everyone left together.
pub fn near_end<'a>(summary: &'a Summary, window: Window) -> Vec<&'a replay::Leave> {
    summary
        .leaves
        .iter()
        .filter(|leave| {
            leave.at_ms + END_GRACE_MS < summary.length_ms
                && !window.is_early(leave.at_ms, summary.length_ms)
        })
        .collect()
}

/// Leaves at the same moment as the first one count as "first" too (simultaneous quits).
const SAME_MOMENT_MS: u64 = 2_000;

/// Before the limit, the first leave ends a Direct Strike match. Only whoever left first
/// (and anyone at the same moment) caused it; everyone who left after that was leaving a
/// match that was already ending. Returns the time of the first leave and whether it
/// counts (`false` when the host left first: then nobody is to blame).
fn first_leave(summary: &Summary, window: Window, own: Option<&str>) -> Option<(u64, bool)> {
    let first = early(summary, window)
        .into_iter()
        .filter(|leave| leave.at_ms < window.limit_ms)
        .find(|leave| leave.name.contains('#'))?;
    let host_first = own.is_some_and(|own| own.eq_ignore_ascii_case(&first.name));
    Some((first.at_ms, !host_first))
}

/// Leaves before the limit that came after the first leaver: not banned.
pub fn after_first<'a>(summary: &'a Summary, window: Window, own: Option<&str>) -> Vec<&'a replay::Leave> {
    let Some((first, _)) = first_leave(summary, window, own) else {
        return Vec::new();
    };
    early(summary, window)
        .into_iter()
        .filter(|leave| leave.at_ms < window.limit_ms && leave.at_ms > first + SAME_MOMENT_MS)
        .filter(|leave| own.is_none_or(|own| !own.eq_ignore_ascii_case(&leave.name)))
        .collect()
}

/// Who the rule bans: (player, leave time in ms). Never the host, never a name without a
/// BattleTag (observers such as FLO), never someone who left with everyone at the end or
/// inside the end buffer, and before the limit only the first leaver (see `first_leave`).
pub fn to_ban(
    summary: &Summary,
    rule: EarlyLeaveRule,
    window: Window,
    own: Option<&str>,
) -> Vec<(String, u64)> {
    let limit = match rule {
        EarlyLeaveRule::Off => return Vec::new(),
        EarlyLeaveRule::BeforeSevenMinutes => window.limit_ms,
        EarlyLeaveRule::AnyEarlyLeave => u64::MAX,
    };
    let first = first_leave(summary, window, own);
    early(summary, window)
        .into_iter()
        .filter(|leave| leave.at_ms < limit)
        .filter(|leave| match first {
            // Before the limit: only the first leaver (and the same moment), and nobody
            // if the host left first.
            Some((at, counts)) if leave.at_ms < window.limit_ms => {
                counts && leave.at_ms <= at + SAME_MOMENT_MS
            }
            _ => true,
        })
        .filter(|leave| leave.name.contains('#'))
        .filter(|leave| own.is_none_or(|own| !own.eq_ignore_ascii_case(&leave.name)))
        .map(|leave| (leave.name.clone(), leave.at_ms))
        .collect()
}

/// Identity of one written replay: path, save time and size. When Warcraft III
/// overwrites `LastReplay.w3g` for the next match, the time and size change.
/// Identity of a replay's contents ("sha256:…"): the same replay under another name or
/// in another folder has the same key.
pub(super) fn content_key(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).ok()?;
    let digest = Sha256::digest(&bytes);
    let mut key = String::from("sha256:");
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(key, "{byte:02x}");
    }
    Some(key)
}

pub(super) fn file_key(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{}|{modified}|{}", path.display(), meta.len()))
}

/// Waits for this match's replay, then reads it. Runs on its own thread. Replays in
/// `skip` were already read for another match and are never used again.
/// How long a replay's size and save time must stay unchanged before it is read.
/// Warcraft III (and OneDrive, when Documents is synced) can take several seconds to
/// finish writing a long match's replay.
const SETTLE: Duration = Duration::from_secs(3);
/// After a failed read of a settled file, wait this long before reading it again.
const REREAD_AFTER: Duration = Duration::from_secs(5);

/// Size and save time of a file, to see whether it is still being written.
type Signature = (u64, Option<SystemTime>);

fn signature(path: &Path) -> Option<Signature> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// Tracks one candidate file until it has stopped changing. Pure, for tests.
#[derive(Default)]
struct Settle {
    current: Option<(PathBuf, Signature, Duration)>,
}

impl Settle {
    /// Records what the file looks like at `now`; true once it has been unchanged
    /// (and not empty) for `SETTLE`.
    fn observe(&mut self, path: &Path, sig: Signature, now: Duration) -> bool {
        match &self.current {
            Some((p, s, since)) if p == path && *s == sig => sig.0 > 0 && now.saturating_sub(*since) >= SETTLE,
            _ => {
                self.current = Some((path.to_path_buf(), sig, now));
                false
            }
        }
    }
}

/// Shown on the Last game card while the worker waits (shared with the worker thread).
pub(super) type Progress = std::sync::Arc<std::sync::Mutex<Option<String>>>;

fn report(progress: &Progress, text: &str) {
    if let Ok(mut slot) = progress.lock()
        && slot.as_deref() != Some(text)
    {
        *slot = Some(text.to_owned());
    }
}

fn wait_and_read(
    folder: Option<PathBuf>,
    since: Option<SystemTime>,
    skip: std::collections::HashSet<String>,
    progress: Progress,
) -> Result<(Summary, String), ReplayError> {
    thread::sleep(Duration::from_secs(2));
    let started = std::time::Instant::now();
    let mut settle = Settle::default();
    let mut failed: Option<(String, Duration)> = None;
    let used = |path: &Path| file_key(path).is_some_and(|key| skip.contains(&key));
    let mut already = None;
    let fresh = |path: &Path| {
        if used(path) {
            return false;
        }
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        match (modified, since) {
            (Some(modified), Some(since)) => modified >= since,
            // Launcher opened mid-match: accept a replay written in the last two minutes.
            (Some(modified), None) => modified
                .elapsed()
                .is_ok_and(|age| age < Duration::from_secs(120)),
            (None, _) => false,
        }
    };
    let mut seen = None;
    let root = super::maps::documents_directory().map(|d| d.join("Warcraft III"));
    // Warcraft III writes the replay when it leaves the score screen, which can take a
    // while after the match ends (or until the game is closed). Keep looking for 3 minutes.
    for _ in 0..180 {
        let last = folder
            .as_ref()
            .map(|folder| folder.join(FILE_NAME))
            .filter(|path| path.is_file())
            .or_else(auto_find);
        // Any other fresh replay (custom name, Autosaved) counts too.
        let other = folder
            .as_ref()
            .and_then(|f| f.parent().and_then(|p| p.parent()).map(Path::to_path_buf))
            .or_else(|| root.clone())
            .and_then(|r| newest_any(&r))
            .or_else(|| root.as_deref().and_then(newest_any))
            .filter(|p| fresh(p));
        let path = match &last {
            Some(path) if fresh(path) => Some(path.clone()),
            _ => other.or(last),
        };
        if let Some(path) = &path
            && fresh(path)
            && let Some(sig) = signature(path)
        {
            let now = started.elapsed();
            // Only read once the file has stopped changing; a failed read is retried
            // (the file may still be locked or finishing) for the whole 3 minutes.
            let settled = settle.observe(path, sig, now);
            let due = failed.as_ref().is_none_or(|(_, at)| now.saturating_sub(*at) >= REREAD_AFTER);
            if settled && due {
                report(&progress, "Reading the replay…");
                match replay::read(path) {
                    Ok(summary) => return Ok((summary, file_key(path).unwrap_or_default())),
                    Err(reason) => {
                        failed = Some((reason, now));
                        // Wait for the next change (or REREAD_AFTER) before trying again.
                        settle = Settle::default();
                        report(&progress, "Replay not readable yet · trying again…");
                    }
                }
            } else if failed.is_none() {
                report(&progress, "Waiting for the replay to finish saving…");
            }
            seen = Some(path.clone());
            thread::sleep(Duration::from_secs(1));
            continue;
        }
        if let Some(path) = path.as_deref().filter(|p| used(p)) {
            already = Some(path.to_path_buf());
        }
        seen = path.or(seen);
        thread::sleep(Duration::from_secs(1));
    }
    if let Some((reason, _)) = failed {
        return Err(ReplayError::Unreadable(format!(
            "{reason} (tried for 3 minutes; the file may still be locked, e.g. by OneDrive)"
        )));
    }
    Err(ReplayError::Missing(match (already, seen) {
        (Some(path), _) => format!(
            "{} was already read for an earlier match and no newer replay was written.",
            path.display()
        ),
        (None, Some(path)) => format!("{} was not updated by this match.", path.display()),
        (None, None) => format!(
            "No replay was found under {} (looked for {FILE_NAME} and any .w3g in Replay/Replays).",
            root.map(|r| r.display().to_string())
                .unwrap_or_else(|| "Documents\\Warcraft III".into())
        ),
    }))
}

#[cfg(windows)]
unsafe extern "C" {
    fn ghost_pick_folder(start: *const u16, output: *mut u16, capacity: u32) -> i32;
    fn ghost_pick_replay(start: *const u16, output: *mut u16, capacity: u32) -> i32;
}

#[cfg(windows)]
fn native_pick_replay(start: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let start: Vec<u16> = start
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut output = vec![0u16; 32768];
    match unsafe { ghost_pick_replay(start.as_ptr(), output.as_mut_ptr(), output.len() as u32) } {
        0 => {
            let length = output.iter().position(|unit| *unit == 0).unwrap_or(0);
            Ok(Some(PathBuf::from(String::from_utf16_lossy(&output[..length]))))
        }
        1 => Ok(None),
        code => Err(format!("The file picker could not open ({code:#x}).")),
    }
}

#[cfg(not(windows))]
fn native_pick_replay(_: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    Err("Choosing a file requires Windows.".into())
}

pub async fn pick_replay(start: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    thread::Builder::new()
        .name("ghost-replay-file-picker".into())
        .spawn(move || {
            let _ = sender.send(native_pick_replay(start));
        })
        .map_err(|_| "The file picker could not open.")?;
    receiver.await.map_err(|_| "The file picker stopped.")?
}

#[cfg(windows)]
fn native_pick(start: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let start: Vec<u16> = start
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut output = vec![0u16; 32768];
    match unsafe { ghost_pick_folder(start.as_ptr(), output.as_mut_ptr(), output.len() as u32) } {
        0 => {
            let length = output.iter().position(|unit| *unit == 0).unwrap_or(0);
            Ok(Some(PathBuf::from(String::from_utf16_lossy(&output[..length]))))
        }
        1 => Ok(None),
        code => Err(format!("The folder picker could not open ({code:#x}).")),
    }
}

#[cfg(not(windows))]
fn native_pick(_: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    Err("Choosing a folder requires Windows.".into())
}

pub async fn pick(start: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    thread::Builder::new()
        .name("ghost-replay-picker".into())
        .spawn(move || {
            let _ = sender.send(native_pick(start));
        })
        .map_err(|_| "The folder picker could not open.")?;
    receiver.await.map_err(|_| "The folder picker stopped.")?
}

impl App {
    /// The folder shown in Options. Never touches the disk: it is called while drawing.
    pub(super) fn replay_folder_label(&self) -> String {
        match &self.replay_folder {
            Some(folder) => folder.display().to_string(),
            None => "found automatically (Documents\\Warcraft III\\BattleNet\\…\\Replays)".into(),
        }
    }

    /// Starts reading the replay of the match that just ended (Play-as-host only).
    pub(super) fn read_replay(&mut self) {
        if !self.form.profile.player_host {
            return;
        }
        let since = self.game_started_wall;
        let history_match = self.history.active_match();
        self.start_replay_read(since, history_match);
    }

    fn start_replay_read(&mut self, since: Option<SystemTime>, history_match: Option<i64>) {
        let (sender, receiver) = mpsc::channel();
        let folder = self.replay_folder.clone();
        let skip = self.history.read_replays(history_match);
        let progress = Progress::default();
        let shared = progress.clone();
        if thread::Builder::new()
            .name("ghost-replay".into())
            .spawn(move || {
                let _ = sender.send(wait_and_read(folder, since, skip, shared));
            })
            .is_ok()
        {
            self.replay_progress = Some(progress);
            self.history.replay_match = history_match;
            self.replay_since = since;
            self.replay_last = Some((since, history_match));
            self.replay_status = Some(("Reading the replay…".into(), false));
            self.replay_job = Some(receiver);
        }
    }

    /// Reads a replay file the user picked for the last match.
    fn read_picked_replay(&mut self, path: PathBuf) {
        if self.replay_job.is_some() {
            return;
        }
        let Some((since, history_match)) = self.replay_last else { return };
        if let Some(key) = file_key(&path)
            && self.history.read_replays(history_match).contains(&key)
        {
            self.replay_status = Some(("That replay was already read for another match.".into(), true));
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let file = path.clone();
        if thread::Builder::new()
            .name("ghost-replay".into())
            .spawn(move || {
                let result = replay::read(&file)
                    .map(|summary| (summary, file_key(&file).unwrap_or_default()))
                    .map_err(ReplayError::Unreadable);
                let _ = sender.send(result);
            })
            .is_ok()
        {
            self.replay_retried = true;
            self.replay_retry = None;
            self.replay_wrong_map = false;
            self.history.replay_match = history_match;
            self.replay_since = since;
            self.replay_status = Some(("Reading the replay…".into(), false));
            self.replay_job = Some(receiver);
            self.log(&format!("Replay · reading {}", path.display()));
        }
    }

    /// Ignore: no replay for the last match (nothing is banned or recorded from it).
    fn ignore_replay(&mut self) {
        if self.replay_job.is_some() {
            return;
        }
        let history_match = self.replay_last.and_then(|(_, id)| id);
        self.replay_retry = None;
        self.replay_retried = true;
        self.replay_missing = false;
        self.replay_wrong_map = false;
        self.replay_status = Some(("Replay ignored for this match.".into(), false));
        self.history.note_replay(history_match, &[], "Replay ignored");
        self.log("Replay · ignored for the last match");
        self.history_changed();
    }

    /// "Read again" on the Last game card: one more attempt for the last match.
    fn read_replay_again(&mut self) {
        if self.replay_job.is_some() {
            return;
        }
        if let Some((since, history_match)) = self.replay_last {
            // A manual retry is final: a failure is shown, not retried again.
            self.replay_retried = true;
            self.replay_retry = None;
            self.log("Replay · reading the last match's replay again");
            self.start_replay_read(since, history_match);
        }
    }

    /// The next lobby is up: by now Warcraft III has finished writing the last match's
    /// replay. If the first read found nothing (or a half-written file), read it once more.
    pub(super) fn retry_replay(&mut self) {
        if self.replay_job.is_some() {
            return;
        }
        if let Some((since, history_match)) = self.replay_retry.take() {
            self.log("Replay · reading the last match's replay again now that the next lobby is up");
            self.start_replay_read(since, history_match);
        }
    }

    pub(super) fn poll_replay(&mut self) {
        let Some(job) = &self.replay_job else {
            return;
        };
        let result = match job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                // Show what the worker is waiting for ("finish saving", "trying again").
                let text = self
                    .replay_progress
                    .as_ref()
                    .and_then(|p| p.lock().ok().and_then(|slot| slot.clone()));
                if let Some(text) = text
                    && self.replay_status.as_ref().map(|(t, _)| t.as_str()) != Some(text.as_str())
                {
                    self.replay_status = Some((text, false));
                }
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err(ReplayError::Unreadable(
                "Reading the replay stopped unexpectedly.".into(),
            )),
        };
        self.replay_job = None;
        self.replay_progress = None;
        self.replay_read_file(result);
    }

    pub(super) fn early_window(&self) -> Window {
        Window::from_minutes(
            self.form.profile.early_leave_minutes,
            self.form.profile.end_buffer_minutes,
        )
    }

    fn hosting_direct_strike(&self) -> bool {
        self.form
            .profile
            .map
            .as_deref()
            .is_some_and(ghost_reforged::config::is_direct_strike_map)
    }

    /// Direct Strike: every player's profile level from the save data in the replay,
    /// saved to History so it can be shown for players W3Champions does not know.
    fn record_ds_levels(&mut self, summary: &Summary) -> usize {
        let direct_strike = self
            .form
            .profile
            .map
            .as_deref()
            .is_some_and(ghost_reforged::config::is_direct_strike_map);
        if !direct_strike {
            return 0;
        }
        self.record_levels_from(summary, None)
    }

    /// Reads every player's Direct Strike level from a replay's save data and saves it.
    /// `played` is the match's local start time (None = now).
    pub(super) fn record_levels_from(&mut self, summary: &Summary, played: Option<&str>) -> usize {
        if summary.saves.is_empty() {
            return 0;
        }
        let levels: Vec<(String, u32, u64)> = summary
            .saves
            .iter()
            .filter_map(|(name, save)| {
                ghost_reforged::ds_level::read(save).map(|(level, xp)| (name.clone(), level, xp))
            })
            .collect();
        // Imports (`played` set) report one summary line instead of one per replay.
        let quiet = played.is_some();
        if levels.is_empty() {
            if !quiet {
                self.log("Replay · Direct Strike levels could not be read (the map's save format may have changed).");
            }
            return 0;
        }
        if !quiet {
            let list: Vec<String> = levels.iter().map(|(name, level, _)| format!("{name} {level}")).collect();
            self.log(&format!("Replay · Direct Strike levels: {}", list.join(", ")));
        }
        self.history.record_levels(&levels, played);
        levels.len()
    }

    pub(super) fn replay_read(&mut self, result: Result<Summary, ReplayError>) {
        self.replay_read_file(result.map(|summary| (summary, String::new())));
    }

    /// Handles a finished read. `file` identifies the replay that was read.
    pub(super) fn replay_read_file(&mut self, result: Result<(Summary, String), ReplayError>) {
        let history_match = self.history.replay_match.take();
        let since = self.replay_since.take();
        // One retry per match, when the next lobby is created.
        let first_try = !self.replay_retried;
        let (summary, file) = match result {
            // Hosting Direct Strike but the replay is from another map: ask, never guess.
            Ok((summary, _)) if self.hosting_direct_strike() && summary.is_direct_strike() == Some(false) => {
                let map = Path::new(&summary.map)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| summary.map.clone());
                self.replay_retry = None;
                self.replay_retried = true;
                self.replay_wrong_map = true;
                self.replay_status = Some((
                    format!("The replay found is from another map ({map}), not Direct Strike. Choose the Direct Strike replay, or Ignore."),
                    true,
                ));
                self.history.note_replay(history_match, &[], &format!("Replay not read: the replay found was {map}"));
                self.log(&format!("Replay · the replay found is {map}, not Direct Strike; waiting for you to choose or ignore"));
                self.history_changed();
                return;
            }
            Ok(read) => read,
            Err(error) => {
                let (reason, missing) = match error {
                    ReplayError::Missing(reason) => (reason, true),
                    ReplayError::Unreadable(reason) => (format!("the file could not be read ({reason})"), false),
                };
                if first_try {
                    self.replay_retried = true;
                    self.replay_retry = Some((since, history_match));
                    self.replay_status = Some((
                        format!("Replay not read yet: {reason} Trying again when the next lobby opens."),
                        false,
                    ));
                    self.log(&format!("Replay · {reason} Trying again when the next lobby is created."));
                } else {
                    self.replay_missing = missing;
                    self.replay_status = Some((format!("Replay not read: {reason}"), true));
                    self.history.note_replay(history_match, &[], &format!("Replay not read: {reason}"));
                    self.record_error("Replay", &reason);
                }
                self.history_changed();
                return;
            }
        };
        self.replay_missing = false;
        let levels = self.record_ds_levels(&summary);
        let window = self.early_window();
        let leavers = early(&summary, window);
        let mut line = format!("Replay · match {}", replay::clock(summary.length_ms));
        if leavers.is_empty() {
            line.push_str(" · nobody left early");
        }
        let later: Vec<String> = after_first(&summary, window, self.own_name.as_deref())
            .into_iter()
            .map(|l| l.name.clone())
            .collect();
        for leave in leavers.iter().filter(|l| !later.contains(&l.name)) {
            line.push_str(&format!(" · {} left at {}", leave.name, replay::clock(leave.at_ms)));
        }
        let own_name = self.own_name.clone();
        for leave in after_first(&summary, window, own_name.as_deref()) {
            line.push_str(&format!(
                " · {} left at {} (after the first leaver, not counted)",
                leave.name,
                replay::clock(leave.at_ms)
            ));
        }
        for leave in near_end(&summary, window) {
            line.push_str(&format!(
                " · {} left at {} (end buffer, not counted)",
                leave.name,
                replay::clock(leave.at_ms)
            ));
        }
        self.log(&line);
        let own = self.own_name.clone();
        // The early-leave limit is a Direct Strike rule; other maps only list leavers.
        let rule = if self
            .form
            .profile
            .map
            .as_deref()
            .is_some_and(ghost_reforged::config::is_direct_strike_map)
        {
            self.form.profile.early_leave_rule
        } else {
            EarlyLeaveRule::Off
        };
        let bans = to_ban(&summary, rule, window, own.as_deref());
        let mut banned = Vec::new();
        for (name, at) in bans {
            let reason = format!("{} ({})", super::ban_list::EARLY_LEAVE_REASON, replay::clock(at));
            match self.save_ban_with_reason(&name, &reason) {
                Ok(true) => {
                    if let Some(id) = history_match {
                        self.history.auto_banned(id, &name, &reason);
                    }
                    banned.push(name);
                }
                Ok(false) => {},
                Err(error) => self.record_error("Ban", &format!("{name} could not be banned: {error}")),
            }
        }
        if let Some(game) = &mut self.last_game {
            // The replay knows the real length; the launcher's own timer is only a fallback.
            let first = leavers.first().map(|leave| leave.at_ms);
            game.ended_early = first
                .filter(|at| *at < EARLY_END_SECONDS * 1000)
                .map(|_| summary.length_ms / 1000);
            game.auto_banned = banned.clone();
            game.replay = Some(summary.clone());
        }
        // Match the existing replay review rows: exclude the host and players
        // already banned. A routine finish or a missing replay stays quiet.
        if !self.in_game && self.last_game.as_ref().is_some_and(|game| !game.players.is_empty()) {
            let mut needs_attention = !banned.is_empty();
            for leave in &leavers {
                if !own.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(&leave.name))
                    && !self.is_recently_banned(&leave.name)
                {
                    needs_attention |= self.last_game_review_notified.insert(leave.name.trim().to_lowercase());
                }
            }
            if needs_attention {
                self.last_game_attention = true;
                // Select the tab without changing the page, window or settings editor.
                self.side_tab = super::app::SideTab::LastGame;
            }
        }
        let mut status = format!("Replay read · {}", replay::clock(summary.length_ms));
        status.push_str(&match leavers.len() {
            0 => " · nobody left early".to_owned(),
            1 => " · 1 early leaver".to_owned(),
            n => format!(" · {n} early leavers"),
        });
        if !banned.is_empty() {
            status.push_str(&format!(" · {} auto-banned", banned.len()));
        }
        if levels > 0 {
            status.push_str(&format!(" · {levels} DS levels"));
        }
        let file_name = file.split('|').next().and_then(|p| Path::new(p).file_name()).map(|n| n.to_string_lossy().into_owned());
        let note = match &file_name {
            Some(name) => format!("{status} · {name}"),
            None => status.clone(),
        };
        // Remember the file and its contents, so a renamed copy is never imported again.
        let mut files = vec![file.clone()];
        if let Some(key) = file.split('|').next().filter(|p| !p.is_empty()).and_then(|p| content_key(Path::new(p))) {
            files.push(key);
        }
        self.history.note_replay(history_match, &files, &note);
        self.replay_status = Some((status, false));
        self.history_changed();
        self.upload_replay(&files);
    }

    /// Sends the replay just read to wc3stats.com, once per replay (Options switch).
    pub(super) fn upload_replay(&mut self, files: &[String]) {
        if !self.form.profile.upload_wc3stats {
            return;
        }
        let Some(path) = files.first().and_then(|f| f.split('|').next()).filter(|p| !p.is_empty()) else {
            return;
        };
        // Contents key when known, so a renamed copy is not sent again.
        let key = files.iter().find(|f| f.starts_with("sha256:")).or(files.first()).cloned().unwrap_or_default();
        if key.is_empty() || self.history.uploaded(&key) {
            return;
        }
        self.uploads.start(key, Path::new(path).to_owned());
    }

    /// Finished wc3stats uploads (polled with the other hosting work).
    pub(super) fn poll_uploads(&mut self) {
        while let Some((key, name, result)) = self.uploads.poll() {
            match result {
                Ok(id) => {
                    self.history.note_upload(&key, id);
                    self.log(&match id {
                        Some(id) => format!("wc3stats · {name} uploaded · replay #{id}"),
                        None => format!("wc3stats · {name} uploaded"),
                    });
                }
                Err(reason) => self.record_error("wc3stats upload", &format!("{name}: {reason}")),
            }
        }
    }

    pub(super) fn replay_message(&mut self, message: &Message) -> Option<iced::Task<Message>> {
        match message {
            Message::PickReplayFolder => {
                let start = self
                    .replay_folder
                    .clone()
                    .or_else(|| auto_find().and_then(|p| p.parent().map(Path::to_path_buf)))
                    .or_else(|| {
                        super::maps::documents_directory().map(|d| d.join("Warcraft III"))
                    });
                Some(iced::Task::perform(pick(start), Message::ReplayFolderPicked))
            }
            Message::ReplayFolderPicked(result) => {
                match result {
                    Ok(Some(folder)) => {
                        let result = save_folder(&self.data_directory, Some(folder.as_path()));
                        if result.is_ok() {
                            self.replay_folder = Some(folder.clone());
                            self.log(&format!("Replay folder · {}", folder.display()));
                            if !folder.join(FILE_NAME).is_file() {
                                self.log(&format!(
                                    "Replay folder · no {FILE_NAME} there yet; it appears after a match."
                                ));
                            }
                        }
                        self.notify(result, "Replay folder saved.");
                    }
                    Ok(None) => {}
                    Err(error) => self.notify(Err(error.clone()), ""),
                }
                Some(iced::Task::none())
            }
            Message::ReadReplayAgain => {
                self.read_replay_again();
                Some(iced::Task::none())
            }
            Message::PickReplayFile => {
                let start = self
                    .replay_folder
                    .clone()
                    .or_else(|| auto_find().and_then(|p| p.parent().map(Path::to_path_buf)))
                    .or_else(|| super::maps::documents_directory().map(|d| d.join("Warcraft III")));
                Some(iced::Task::perform(pick_replay(start), Message::ReplayFilePicked))
            }
            Message::ReplayFilePicked(result) => {
                match result {
                    Ok(Some(path)) => self.read_picked_replay(path.clone()),
                    Ok(None) => {}
                    Err(error) => self.notify(Err(error.clone()), ""),
                }
                Some(iced::Task::none())
            }
            Message::IgnoreReplay => {
                self.ignore_replay();
                Some(iced::Task::none())
            }
            Message::AutoReplayFolder => {
                let result = save_folder(&self.data_directory, None);
                if result.is_ok() {
                    self.replay_folder = None;
                }
                self.notify(result, "Replay folder is found automatically.");
                Some(iced::Task::none())
            }
            Message::EarlyLeaveRule(rule) => {
                self.form.profile.early_leave_rule = *rule;
                Some(iced::Task::none())
            }
            Message::EarlyLeaveMinutes(minutes) => {
                self.form.profile.early_leave_minutes =
                    (*minutes).clamp(1, super::profile::MAX_EARLY_LEAVE_MINUTES);
                Some(iced::Task::none())
            }
            Message::EndBufferMinutes(minutes) => {
                self.form.profile.end_buffer_minutes =
                    (*minutes).min(super::profile::MAX_END_BUFFER_MINUTES);
                Some(iced::Task::none())
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replay_is_read_only_after_it_stops_changing() {
        let path = Path::new("LastReplay.w3g");
        let at = |s: u64| Duration::from_secs(s);
        let mut settle = Settle::default();
        // Still growing: never ready.
        assert!(!settle.observe(path, (100, None), at(0)));
        assert!(!settle.observe(path, (200, None), at(1)));
        assert!(!settle.observe(path, (300, None), at(2)));
        // Unchanged, but not for 3 seconds yet.
        assert!(!settle.observe(path, (300, None), at(4)));
        assert!(settle.observe(path, (300, None), at(5)), "unchanged for 3 s");
        // An empty file is never read; another file starts over.
        let mut empty = Settle::default();
        assert!(!empty.observe(path, (0, None), at(0)));
        assert!(!empty.observe(path, (0, None), at(9)));
        assert!(!settle.observe(Path::new("other.w3g"), (300, None), at(6)));
    }
    use ghost_reforged::replay::Leave;

    fn summary() -> Summary {
        let leave = |name: &str, minutes: u64, seconds: u64| Leave {
            name: name.into(),
            at_ms: (minutes * 60 + seconds) * 1000,
        };
        Summary {
            players: vec!["Me#1".into(), "Early#2".into(), "Late#3".into(), "End#4".into()],
            leaves: vec![
                leave("Early#2", 4, 10),
                leave("Me#1", 5, 0),
                leave("Late#3", 23, 56),
                leave("End#4", 28, 1),
            ],
            length_ms: (28 * 60 + 1) * 1000,
            saves: Default::default(),
            map: String::new(),
            host: String::new(),
            game: String::new(),
        }
    }

    #[test]
    fn the_rule_picks_who_to_ban_and_never_the_host_or_end_of_match_leavers() {
        // 8-minute limit, no end buffer.
        let window = Window::from_minutes(8, 0);
        let names = |rule| -> Vec<String> {
            to_ban(&summary(), rule, window, Some("me#1")).into_iter().map(|b| b.0).collect()
        };
        assert_eq!(names(EarlyLeaveRule::BeforeSevenMinutes), ["Early#2"]);
        assert_eq!(names(EarlyLeaveRule::AnyEarlyLeave), ["Early#2", "Late#3"]);
        assert!(names(EarlyLeaveRule::Off).is_empty());
        // Me#1 (the host) left at 5:00, after Early#2: never banned anyway.
        let mut observer = summary();
        observer.leaves[0].name = "FLO".into();
        assert!(
            to_ban(&observer, EarlyLeaveRule::BeforeSevenMinutes, window, Some("me#1")).is_empty(),
            "FLO is not a ban candidate, and the known host remains excluded"
        );
    }

    #[test]
    fn only_the_first_leaver_before_the_limit_is_banned() {
        let leave = |name: &str, seconds: u64| Leave { name: name.into(), at_ms: seconds * 1000 };
        let summary = Summary {
            players: vec!["Me#1".into(), "First#2".into(), "Same#3".into(), "Then#4".into()],
            // First#2 quits at 3:00 (match ends), Same#3 at the same moment, Then#4 after.
            leaves: vec![leave("First#2", 180), leave("Same#3", 181), leave("Then#4", 200)],
            length_ms: 600_000,
            saves: Default::default(),
            map: String::new(),
            host: String::new(),
            game: String::new(),
        };
        let window = Window::from_minutes(8, 0);
        let names = |rule, own| -> Vec<String> {
            to_ban(&summary, rule, window, own).into_iter().map(|b| b.0).collect()
        };
        assert_eq!(names(EarlyLeaveRule::BeforeSevenMinutes, Some("me#1")), ["First#2", "Same#3"]);
        assert_eq!(names(EarlyLeaveRule::AnyEarlyLeave, Some("me#1")), ["First#2", "Same#3"]);
        assert_eq!(
            after_first(&summary, window, Some("me#1")).iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
            ["Then#4"]
        );
        // The host left first: nobody is banned for the early end.
        let mut host_first = summary.clone();
        host_first.leaves.insert(0, leave("Me#1", 100));
        assert!(to_ban(&host_first, EarlyLeaveRule::BeforeSevenMinutes, window, Some("me#1")).is_empty());
    }

    #[test]
    fn the_end_buffer_forgives_late_leavers_but_never_leaves_before_the_limit() {
        // Late#3 left at 23:56 of 28:01, 4:05 before the end.
        let late = |buffer| {
            to_ban(&summary(), EarlyLeaveRule::AnyEarlyLeave, Window::from_minutes(8, buffer), None)
                .into_iter()
                .map(|b| b.0)
                .collect::<Vec<_>>()
        };
        assert!(late(4).contains(&"Late#3".to_string()), "4:05 before the end is outside 4 min");
        assert!(!late(5).contains(&"Late#3".to_string()), "inside a 5 min buffer");
        assert_eq!(near_end(&summary(), Window::from_minutes(8, 5)).len(), 1);
        // A short match (someone left at 3:00, the map ended it at 3:10): the buffer
        // covers the whole match, but leaving before 8 minutes is still early.
        let short = Summary {
            players: vec!["Q#1".into(), "S#2".into()],
            leaves: vec![
                Leave { name: "Q#1".into(), at_ms: 180_000 },
                Leave { name: "S#2".into(), at_ms: 190_000 },
            ],
            length_ms: 190_000,
            saves: Default::default(),
            map: String::new(),
            host: String::new(),
            game: String::new(),
        };
        let window = Window::from_minutes(8, 2);
        let names: Vec<_> = early(&short, window).iter().map(|l| l.name.clone()).collect();
        assert_eq!(names, ["Q#1"], "the end-of-match leave of S#2 never counts");
        // Defaults: 8 min limit, 2 min buffer.
        let profile = super::super::profile::Profile::default();
        assert_eq!((profile.early_leave_minutes, profile.end_buffer_minutes), (8, 2));
    }

    #[test]
    fn a_replay_from_another_map_asks_instead_of_banning() {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new(directory.path(), None);
        app.ban_file = directory.path().join("bans-wrong.json");
        app.form.profile.map = Some(PathBuf::from(r"C:\Maps\5335_Direct Strike 6.5.13f.w3x"));
        app.last_game = Some(super::super::ban_list::LastGame {
            lobby: "DS #1".into(),
            players: vec!["Early#2".into()],
            ..Default::default()
        });
        let other = Summary { map: "Maps\\Legion TD.w3x".into(), ..summary() };
        app.replay_read(Ok(other));
        assert!(app.replay_wrong_map);
        assert!(app.replay_status.as_ref().is_some_and(|(text, error)| *error && text.contains("Legion TD.w3x")));
        assert!(!ghost_reforged::bans::BanList::open(Some(&app.ban_file)).is_banned("Early#2"), "nothing banned");
        app.replay_last = Some((None, None));
        let _ = app.update(Message::IgnoreReplay);
        assert!(!app.replay_wrong_map);
        assert!(app.replay_status.as_ref().is_some_and(|(text, error)| !*error && text.contains("ignored")));
    }

    #[test]
    fn a_replay_file_is_identified_by_path_time_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, b"first").unwrap();
        let first = file_key(&path).unwrap();
        assert_eq!(file_key(&path).unwrap(), first, "same file, same key");
        std::fs::write(&path, b"overwritten by the next match").unwrap();
        assert_ne!(file_key(&path).unwrap(), first, "an overwritten replay is a new one");
        assert!(file_key(&dir.path().join("missing.w3g")).is_none());
    }

    #[test]
    fn reading_a_replay_bans_by_rule_and_a_missing_one_asks_for_the_folder() {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new(directory.path(), None);
        app.ban_file = directory.path().join("bans-replay.json");
        app.own_name = Some("Me#1".into());
        app.form.profile.map = Some(PathBuf::from(r"C:\Maps\5335_Direct Strike 6.5.13f.w3x"));
        app.last_game = Some(super::super::ban_list::LastGame {
            lobby: "DS #1".into(),
            players: vec!["Early#2".into(), "Late#3".into()],
            ..Default::default()
        });
        // First failure: no folder prompt yet, a retry is planned for the next lobby.
        app.replay_read(Err(ReplayError::Missing("LastReplay.w3g was not found.".into())));
        assert!(!app.replay_missing);
        assert!(app.replay_retry.is_some(), "retried when the next lobby is created");
        // The retry also fails: now ask for the Replay folder, and do not retry again.
        app.replay_retry = None;
        app.replay_read(Err(ReplayError::Missing("LastReplay.w3g was not found.".into())));
        assert!(app.replay_missing);
        assert!(app.replay_retry.is_none());
        assert!(app.replay_status.as_ref().is_some_and(|(text, error)| *error && text.contains("not found")));
        app.replay_read(Ok(summary()));
        assert!(!app.replay_missing);
        assert!(app.replay_status.as_ref().is_some_and(|(text, error)| !*error && text.starts_with("Replay read")));
        let game = app.last_game.as_ref().unwrap();
        assert_eq!(game.auto_banned, ["Early#2"]);
        assert!(app.last_game_attention);
        assert_eq!(app.side_tab, super::super::app::SideTab::LastGame);
        assert!(game.ended_early.is_some(), "a leave before 7 minutes ended the match");
        let list = ghost_reforged::bans::BanList::open(Some(&app.ban_file));
        assert_eq!(list.get("early#2").unwrap().reason, "Left the game early (4:10)");
        assert!(!list.is_banned("Late#3") && !list.is_banned("Me#1"));
    }

    #[test]
    fn other_maps_only_list_early_leavers() {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new(directory.path(), None);
        app.ban_file = directory.path().join("bans-other.json");
        app.form.profile.map = Some(PathBuf::from(r"C:\Maps\Legion TD.w3x"));
        app.last_game = Some(super::super::ban_list::LastGame {
            lobby: "TD #1".into(),
            players: vec!["Early#2".into()],
            ..Default::default()
        });
        app.replay_read(Ok(summary()));
        assert!(app.last_game.as_ref().unwrap().auto_banned.is_empty());
        let list = ghost_reforged::bans::BanList::open(Some(&app.ban_file));
        assert!(!list.is_banned("Early#2"));
    }

    #[test]
    fn last_game_attention_is_quiet_for_clean_replays_and_clears_on_click() {
        use super::super::app::SideTab;

        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new(directory.path(), None);
        app.ban_file = directory.path().join("bans.json");
        app.own_name = Some("Me#1".into());
        app.form.profile.early_leave_rule = EarlyLeaveRule::Off;
        app.last_game = Some(super::super::ban_list::LastGame {
            lobby: "Test #1".into(),
            players: vec!["Early#2".into()],
            ..Default::default()
        });
        let _ = app.update(Message::SideTab(SideTab::Chat));
        let mut clean = summary();
        clean.leaves.retain(|leave| leave.name == "End#4");
        app.replay_read(Ok(clean));
        assert_eq!(app.side_tab, SideTab::Chat);
        assert!(!app.last_game_attention);

        app.replay_read(Ok(summary()));
        assert_eq!(app.side_tab, SideTab::LastGame);
        assert!(app.last_game_attention);
        let _ = app.update(Message::SideTab(SideTab::LastGame));
        assert!(!app.last_game_attention);
        assert!(!app.is_recently_banned("Early#2"));

        let _ = app.update(Message::SideTab(SideTab::Chat));
        app.replay_read(Ok(summary()));
        assert_eq!(app.side_tab, SideTab::Chat);
        assert!(!app.last_game_attention);
    }

    #[test]
    fn both_replay_and_replays_folders_are_searched_in_every_account() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("BattleNet/0/Replays")).unwrap();
        let found = candidates(root.path());
        assert!(found.contains(&root.path().join("BattleNet/0/Replays").join(FILE_NAME)));
        assert!(found.contains(&root.path().join("BattleNet/0/Replay").join(FILE_NAME)));
        assert!(found.contains(&root.path().join("Replay").join(FILE_NAME)));
    }

    #[test]
    fn the_chosen_folder_is_saved_and_cleared() {
        let directory = tempfile::tempdir().unwrap();
        assert!(load_folder(directory.path()).is_none());
        save_folder(directory.path(), Some(Path::new("D:/W3/Replay"))).unwrap();
        assert_eq!(load_folder(directory.path()), Some(PathBuf::from("D:/W3/Replay")));
        save_folder(directory.path(), None).unwrap();
        assert!(load_folder(directory.path()).is_none());
        save_folder(directory.path(), None).unwrap();
    }
}
