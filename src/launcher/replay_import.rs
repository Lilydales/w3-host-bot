//! History → "Import replays…": adds matches the bot missed (for example while replays
//! could not be read) from replay files, without duplicates.
//!
//! - Only games **you hosted** are imported (the replay's host is one of your
//!   BattleTags), so W3Champions ladder replays in the same folder are skipped.
//! - A replay is recognised by its contents (SHA-256) and by path/save time/size, so the
//!   same replay, a renamed copy (`LastReplay.w3g` vs `w3c-….w3g`) or a second import of
//!   the folder is never added twice.
//! - A replay whose match is already in History (same room, started within 15 minutes)
//!   is attached to that match instead of adding a new one.
//! - Direct Strike levels are saved with the match's own date, so an old replay never
//!   replaces a newer level. Nobody is banned by an import; early leavers are noted on
//!   the match and can be banned from its roster.
//!
//! The same scan also runs by itself ("catch-up"): when the bot opens, shortly after
//! hosting stops and then every 10 minutes, it looks for the replay of any match from
//! the last 3 days that was recorded live but never got its replay read (the bot was
//! stopped, updated or closed first, or every read failed). Only those matches are
//! completed, like a live read (early-leaver rule, DS levels, wc3stats upload); no new
//! matches are added.
use super::{
    app::{App, Message},
    history::{ImportOutcome, ReplayImport},
    replays::{content_key, file_key, to_ban},
};
use ghost_reforged::replay::{self, Summary};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

/// Matches up to this many days old are caught up.
const CATCH_UP_DAYS: u64 = 3;
/// A replay is saved at most this long after its match started.
const SAVED_WITHIN: u64 = 8 * 3600;
/// Passes per match in one session (startup, after hosting stops, then every 10 min).
const CATCH_UP_TRIES: u8 = 3;
const CATCH_UP_EVERY: Duration = Duration::from_secs(10 * 60);

/// Catch-up of replays that were never read (bot stopped, updated or closed first).
#[derive(Debug)]
pub struct CatchUp {
    pub busy: bool,
    pub next: Option<Instant>,
    tries: HashMap<i64, u8>,
}

impl Default for CatchUp {
    fn default() -> Self {
        // First pass shortly after the bot opens.
        Self { busy: false, next: Some(Instant::now() + Duration::from_secs(20)), tries: HashMap::new() }
    }
}

impl CatchUp {
    /// Hosting stopped: look again soon (the replay is saved when the results close).
    pub fn soon(&mut self) {
        let at = Instant::now() + Duration::from_secs(30);
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }
}

/// Folders where replays can be: the chosen folder and every standard replay folder
/// (each scanned with its subfolders, e.g. Autosaved).
fn replay_roots(chosen: Option<PathBuf>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = chosen.into_iter().collect();
    if let Some(documents) = super::maps::documents_directory() {
        roots.extend(
            super::replays::candidates(&documents.join("Warcraft III"))
                .into_iter()
                .filter_map(|p| p.parent().map(Path::to_path_buf)),
        );
    }
    let mut seen = HashSet::new();
    roots.retain(|r| r.is_dir() && seen.insert(r.to_string_lossy().to_lowercase()));
    roots
}

/// Reads only replays saved inside one of `windows` (UTC seconds) and not read before.
fn scan_windows(roots: &[PathBuf], windows: &[(u64, u64)], known: &HashSet<String>) -> Vec<Scanned> {
    let mut seen = HashSet::new();
    let mut scanned: Vec<Scanned> = roots
        .iter()
        .flat_map(|root| replay_files(root))
        .filter(|path| seen.insert(path.to_string_lossy().to_lowercase()))
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let saved = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
            if !windows.iter().any(|(from, to)| (*from..=*to).contains(&saved)) || meta.len() > MAX_BYTES {
                return None;
            }
            if file_key(&path).is_some_and(|key| known.contains(&key)) {
                return None;
            }
            let summary = replay::read(&path);
            let files = [file_key(&path), content_key(&path)].into_iter().flatten().collect();
            Some(Scanned { path, files, saved, summary })
        })
        .collect();
    scanned.sort_by_key(|s| s.saved);
    scanned
}

/// Most files read in one import (a full Replays folder is usually far less).
const MAX_FILES: usize = 3000;
/// Replays larger than this are skipped (normal ones are well under 10 MB).
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// One replay file found by the scan.
#[derive(Debug, Clone)]
pub struct Scanned {
    pub path: PathBuf,
    /// "path|saved|size" and "sha256:…".
    pub files: Vec<String>,
    /// When the file was saved (seconds since 1970) ≈ when the match ended.
    pub saved: u64,
    pub summary: Result<Summary, String>,
}

/// All `.w3g` files in `folder` and its subfolders (3 levels, e.g. Autosaved).
fn replay_files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![(folder.to_path_buf(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 {
                    pending.push((path, depth + 1));
                }
            } else if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("w3g"))
            {
                found.push(path);
                if found.len() >= MAX_FILES {
                    return found;
                }
            }
        }
    }
    found
}

fn scan(folder: &Path) -> Vec<Scanned> {
    let mut scanned: Vec<Scanned> = replay_files(folder)
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let saved = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
            let summary = if meta.len() > MAX_BYTES {
                Err("the file is too large".to_owned())
            } else {
                replay::read(&path)
            };
            let files = [file_key(&path), content_key(&path)].into_iter().flatten().collect();
            Some(Scanned { path, files, saved, summary })
        })
        .collect();
    // Oldest first, so matches are added in the order they were played.
    scanned.sort_by_key(|s| s.saved);
    scanned
}

pub async fn scan_folder(folder: PathBuf) -> Result<Vec<Scanned>, String> {
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    thread::Builder::new()
        .name("ghost-replay-import".into())
        .spawn(move || {
            let _ = sender.send(scan(&folder));
        })
        .map_err(|_| "Reading the replays could not start.")?;
    receiver.await.map_err(|_| "Reading the replays stopped unexpectedly.".to_owned())
}

/// Totals shown after an import.
#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Counts {
    pub added: usize,
    pub attached: usize,
    pub duplicate: usize,
    pub not_yours: usize,
    pub unreadable: usize,
    pub failed: usize,
    pub levels: usize,
}

impl Counts {
    pub fn line(&self) -> String {
        let mut parts = vec![format!("{} added", self.added)];
        if self.attached > 0 {
            parts.push(format!("{} matched to games already in History", self.attached));
        }
        parts.push(format!("{} already in History", self.duplicate));
        if self.not_yours > 0 {
            parts.push(format!("{} not hosted by you (skipped)", self.not_yours));
        }
        if self.unreadable > 0 {
            parts.push(format!("{} unreadable", self.unreadable));
        }
        if self.failed > 0 {
            parts.push(format!("{} could not be saved", self.failed));
        }
        if self.levels > 0 {
            parts.push(format!("{} DS levels", self.levels));
        }
        format!("Import · {}", parts.join(" · "))
    }
}

impl App {
    /// Every 3 s: start a catch-up pass when one is due and nothing else is reading.
    pub(super) fn catch_up_poll(&mut self) -> iced::Task<Message> {
        let state = &self.catch_up;
        if state.busy
            || state.next.is_none_or(|at| Instant::now() < at)
            || self.replay_job.is_some()
            || self.replay_retry.is_some()
            || self.history.importing
        {
            return iced::Task::none();
        }
        self.catch_up.next = None;
        let tries = &self.catch_up.tries;
        let pending: Vec<_> = self
            .history
            .pending_replays(CATCH_UP_DAYS)
            .into_iter()
            .filter(|p| tries.get(&p.id).copied().unwrap_or(0) < CATCH_UP_TRIES)
            .collect();
        if pending.is_empty() {
            return iced::Task::none();
        }
        for p in &pending {
            *self.catch_up.tries.entry(p.id).or_default() += 1;
        }
        let windows: Vec<(u64, u64)> = pending.iter().map(|p| (p.started, p.started + SAVED_WITHIN)).collect();
        let known = self.history.read_replays(None);
        let roots = replay_roots(self.replay_folder.clone());
        self.catch_up.busy = true;
        iced::Task::perform(
            async move {
                let (sender, receiver) = iced::futures::channel::oneshot::channel();
                thread::Builder::new()
                    .name("ghost-replay-catch-up".into())
                    .spawn(move || {
                        let _ = sender.send(scan_windows(&roots, &windows, &known));
                    })
                    .map_err(|_| "Reading the replays could not start.".to_owned())?;
                receiver.await.map_err(|_| "Reading the replays stopped unexpectedly.".to_owned())
            },
            Message::CatchUpScanned,
        )
    }

    /// Attaches found replays to the matches waiting for them and handles each like a
    /// live read: early-leaver rule, DS levels, wc3stats upload. Never adds new matches.
    fn catch_up_scanned(&mut self, scanned: &[Scanned]) {
        let pending = self.history.pending_replays(CATCH_UP_DAYS);
        let mut own: Vec<String> = self.history.own_names();
        if let Some(name) = &self.own_name
            && !own.iter().any(|o| o.eq_ignore_ascii_case(name))
        {
            own.push(name.clone());
        }
        let window = self.early_window();
        let rule = self.form.profile.early_leave_rule;
        let mut recovered = 0;
        for item in scanned {
            let Ok(summary) = &item.summary else { continue };
            if !own.iter().any(|o| o.eq_ignore_ascii_case(&summary.host)) {
                continue;
            }
            let import = self.import_for(item, summary, &own, window, rule);
            // Only a match waiting for exactly this room, started within 14 min (History attaches
            // within 15, so this can never add a new match instead).
            let Some(waiting) = pending.iter().find(|p| {
                ghost_reforged::config::same_lobby_name(&p.room, &import.room)
                    && p.started.abs_diff(import.started_epoch) <= 14 * 60
            }) else {
                continue;
            };
            // Use the room exactly as History has it (it may differ only in colour codes).
            let room = waiting.room.clone();
            let length = replay::clock(summary.length_ms);
            let file = item.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let me = own.iter().find(|o| o.eq_ignore_ascii_case(&summary.host)).cloned();
            let direct_strike = summary.is_direct_strike() == Some(true);
            let bans = if direct_strike { to_ban(summary, rule, window, me.as_deref()) } else { Vec::new() };
            let mut note = format!("Replay read later · {length}");
            if !bans.is_empty() {
                note.push_str(&format!(" · {} auto-banned", bans.len()));
            }
            note.push_str(&format!(" · {file}"));
            let import = super::history::ReplayImport { note, room, ..import };
            match self.history.import_replay(&import) {
                ImportOutcome::Attached(id) => {
                    recovered += 1;
                    let mut banned = Vec::new();
                    for (name, at) in bans {
                        let reason = format!("{} ({})", super::ban_list::EARLY_LEAVE_REASON, replay::clock(at));
                        match self.save_ban_with_reason(&name, &reason) {
                            Ok(true) => {
                                self.history.auto_banned(id, &name, &reason);
                                banned.push(name);
                            }
                            Ok(false) => {}
                            Err(error) => self.record_error("Ban", &format!("{name} could not be banned: {error}")),
                        }
                    }
                    let mut levels = 0;
                    if direct_strike {
                        let played = super::history::local_stamp(import.started_epoch).ok();
                        levels = self.record_levels_from(summary, played.as_deref().or(Some("")));
                    }
                    let mut line = format!("Replay · read later for \"{}\" · {length} · {file}", import.room);
                    if !banned.is_empty() {
                        line.push_str(&format!(" · auto-banned {}", banned.join(", ")));
                    }
                    if levels > 0 {
                        line.push_str(&format!(" · {levels} DS levels"));
                    }
                    self.log_line(&line, true);
                    self.upload_replay(&import.files);
                }
                ImportOutcome::Failed(error) => {
                    self.record_error("Replay", &format!("{file} could not be saved for \"{}\": {error}", import.room));
                }
                ImportOutcome::Added | ImportOutcome::Duplicate => {}
            }
        }
        if recovered > 0 {
            self.history.refresh_together();
            self.history.refresh_levels();
            self.history_changed();
        }
        // Still waiting: look again later (a few times per session).
        let tries = &self.catch_up.tries;
        if self
            .history
            .pending_replays(CATCH_UP_DAYS)
            .iter()
            .any(|p| tries.get(&p.id).copied().unwrap_or(0) < CATCH_UP_TRIES)
        {
            let at = Instant::now() + CATCH_UP_EVERY;
            self.catch_up.next = Some(self.catch_up.next.map_or(at, |n| n.min(at)));
        }
    }

    pub(super) fn import_message(&mut self, message: &Message) -> Option<iced::Task<Message>> {
        match message {
            Message::ImportReplays => {
                if self.history.importing {
                    return Some(iced::Task::none());
                }
                let start = self
                    .replay_folder
                    .clone()
                    .or_else(|| super::replays::auto_find().and_then(|p| p.parent().map(Path::to_path_buf)))
                    .or_else(|| super::maps::documents_directory().map(|d| d.join("Warcraft III")));
                Some(iced::Task::perform(super::replays::pick(start), Message::ImportFolderPicked))
            }
            Message::ImportFolderPicked(result) => Some(match result {
                Ok(Some(folder)) => {
                    self.history.importing = true;
                    self.history.import_note = format!("Reading replays in {}…", folder.display());
                    iced::Task::perform(scan_folder(folder.clone()), Message::ImportScanned)
                }
                Ok(None) => iced::Task::none(),
                Err(error) => {
                    self.history.import_note = error.clone();
                    iced::Task::none()
                }
            }),
            Message::CatchUpScanned(result) => {
                self.catch_up.busy = false;
                match result {
                    Ok(scanned) => self.catch_up_scanned(scanned),
                    Err(error) => self.record_error("Replay", error),
                }
                Some(iced::Task::none())
            }
            Message::ImportScanned(result) => {
                self.history.importing = false;
                match result {
                    Ok(scanned) => self.import_scanned(scanned),
                    Err(error) => self.history.import_note = error.clone(),
                }
                Some(iced::Task::none())
            }
            _ => None,
        }
    }

    fn import_scanned(&mut self, scanned: &[Scanned]) {
        let mut own: Vec<String> = self.history.own_names();
        if let Some(name) = &self.own_name
            && !own.iter().any(|o| o.eq_ignore_ascii_case(name))
        {
            own.push(name.clone());
        }
        if own.is_empty() {
            self.history.import_note =
                "Import needs your BattleTag: start hosting once (signed in to Battle.net), then import again.".into();
            return;
        }
        let window = self.early_window();
        let rule = self.form.profile.early_leave_rule;
        let mut counts = Counts::default();
        for item in scanned {
            let summary = match &item.summary {
                Ok(summary) => summary,
                Err(_) => {
                    counts.unreadable += 1;
                    continue;
                }
            };
            if !own.iter().any(|o| o.eq_ignore_ascii_case(&summary.host)) {
                counts.not_yours += 1;
                continue;
            }
            let import = self.import_for(item, summary, &own, window, rule);
            match self.history.import_replay(&import) {
                ImportOutcome::Duplicate => counts.duplicate += 1,
                ImportOutcome::Failed(error) => {
                    counts.failed += 1;
                    self.log(&format!("Import · {} could not be saved: {error}", item.path.display()));
                }
                outcome => {
                    if outcome == ImportOutcome::Added {
                        counts.added += 1;
                    } else {
                        counts.attached += 1;
                    }
                    if summary.is_direct_strike() == Some(true) {
                        let played = super::history::local_stamp(import.started_epoch).ok();
                        counts.levels += self.record_levels_from(summary, played.as_deref().or(Some("")));
                    }
                }
            }
        }
        let line = if scanned.is_empty() {
            "Import · no .w3g replays were found in that folder.".to_owned()
        } else {
            counts.line()
        };
        self.log(&line);
        self.history.import_note = line;
        self.history.refresh_together();
        self.history.refresh_levels();
        self.history.page = 0;
        self.history_changed();
    }

    fn import_for(
        &self,
        item: &Scanned,
        summary: &Summary,
        own: &[String],
        window: super::replays::Window,
        rule: super::profile::EarlyLeaveRule,
    ) -> ReplayImport {
        let length = replay::clock(summary.length_ms);
        let file = item
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut note = format!("Imported replay · {length} · {file}");
        // The same rule as live matches, as a note only: an import never bans anyone.
        let me = own.iter().find(|o| o.eq_ignore_ascii_case(&summary.host)).map(String::as_str);
        let direct_strike = summary.is_direct_strike() == Some(true);
        if direct_strike {
            for (name, at) in to_ban(summary, rule, window, me) {
                note.push_str(&format!(" · {name} left early ({}), not banned", replay::clock(at)));
            }
        }
        let map = Path::new(&summary.map)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| summary.map.clone());
        let room = if summary.game.trim().is_empty() { file.clone() } else { summary.game.clone() };
        let mut players = summary.players.clone();
        if !players.iter().any(|p| p.eq_ignore_ascii_case(&summary.host)) {
            players.push(summary.host.clone());
        }
        ReplayImport {
            room,
            map,
            started_epoch: item.saved.saturating_sub(summary.length_ms / 1000),
            length_ms: summary.length_ms,
            players,
            own: own.to_vec(),
            files: item.files.clone(),
            note,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scan_finds_replays_in_subfolders_and_identifies_copies_by_contents() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = include_bytes!("../../tests/fixtures/ds-6.5.13f-2.0.w3g");
        std::fs::write(dir.path().join("LastReplay.w3g"), bytes).unwrap();
        std::fs::create_dir(dir.path().join("Autosaved")).unwrap();
        std::fs::write(dir.path().join("Autosaved").join("copy.W3G"), bytes).unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.path().join("broken.w3g"), b"not a replay").unwrap();
        let scanned = scan(dir.path());
        assert_eq!(scanned.len(), 3, "two replays and one broken file; .txt ignored");
        let good: Vec<&Scanned> = scanned.iter().filter(|s| s.summary.is_ok()).collect();
        assert_eq!(good.len(), 2);
        let sha = |s: &Scanned| s.files.iter().find(|f| f.starts_with("sha256:")).cloned();
        assert_eq!(sha(good[0]), sha(good[1]), "a copy has the same contents key");
        assert_ne!(good[0].files[0], good[1].files[0], "but a different path key");
        let summary = good[0].summary.as_ref().unwrap();
        assert_eq!(summary.host, "L0v31yC0rn#1238");
        assert_eq!(summary.game, "Mix Mode DS #68");
    }

    #[test]
    fn catch_up_reads_only_unread_replays_saved_in_a_waiting_window() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = include_bytes!("../../tests/fixtures/ds-6.5.13f-2.0.w3g");
        std::fs::create_dir(dir.path().join("Autosaved")).unwrap();
        let path = dir.path().join("Autosaved").join("LastReplay.w3g");
        std::fs::write(&path, bytes).unwrap();
        let saved = std::fs::metadata(&path).unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let roots = vec![dir.path().to_path_buf()];
        let none = HashSet::new();
        assert_eq!(scan_windows(&roots, &[(saved - 60, saved + 60)], &none).len(), 1);
        assert!(scan_windows(&roots, &[(saved + 3600, saved + 7200)], &none).is_empty(), "outside every window");
        assert!(scan_windows(&roots, &[], &none).is_empty(), "nothing waiting");
        let known = HashSet::from([file_key(&path).unwrap()]);
        assert!(scan_windows(&roots, &[(saved - 60, saved + 60)], &known).is_empty(), "already read");
    }

    #[test]
    fn the_summary_line_reads_naturally() {
        let counts = Counts { added: 3, attached: 2, duplicate: 5, not_yours: 4, levels: 30, ..Counts::default() };
        assert_eq!(
            counts.line(),
            "Import · 3 added · 2 matched to games already in History · 5 already in History · \
             4 not hosted by you (skipped) · 30 DS levels"
        );
    }
}
