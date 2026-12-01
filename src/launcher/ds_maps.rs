//! Read-only Direct Strike release and local cache check.
use std::{collections::BTreeSet, io::Read, path::{Path, PathBuf}, time::Duration};
use serde::Deserialize;
use iced::{Color, Element, Fill, Task, widget::{column, container, opaque, row, scrollable, space, stack, text}};
use super::{app::{App, Message}, effects, palette as p, widgets::{action, muted}};

const PATCHES: &str = "https://www.ds-report.com/api/w3c-patches";
const NOTES: &str = "https://www.ds-report.com/api/patch-notes?page=0";
const FOLDER_SETTING: &str = "w3c-map-folder.json";
const SEEN_SETTING: &str = "ds-map-notices-seen.json";
const W3C_SETTING: &str = "ds-w3c-options.json";
/// Where W3C-mode copies go (never the W3Champions folder).
const W3C_FOLDER: &str = "Warcraft III/Maps/GHost W3C";
const LIMIT: u64 = 2 * 1024 * 1024;
/// W3Champions' public map list (no login), as used by w3champions.com.
const ACTIVE_MODES: &str = "https://website-backend.w3champions.com/api/ladder/active-modes";
/// W3Champions' public map download (no login), the route its launcher uses.
const MAP_DOWNLOAD: &str = "https://update-service.w3champions.com/api/maps/download";
/// Largest map accepted (the 6.5.13f map is about 77 MB).
const MAP_LIMIT: u64 = 400 * 1024 * 1024;

#[derive(Deserialize)]
struct ActiveMode { maps: Vec<ModeMap> }
#[derive(Deserialize)]
struct ModeMap { name: String, path: String }

/// W3Champions' current Direct Strike file, e.g. "W3Champions/5335_Direct Strike 6.5.13f.w3x".
fn w3c_direct_strike(modes: &[ActiveMode]) -> Option<&str> {
    modes
        .iter()
        .flat_map(|mode| mode.maps.iter())
        .find(|map| map.name.trim().eq_ignore_ascii_case("Direct Strike") && map_build(Path::new(&map.path)).is_some())
        .map(|map| map.path.as_str())
}

/// The file name from a W3Champions path, rejecting anything that is not a plain name.
fn file_name_of(path: &str) -> Option<&str> {
    let name = path.rsplit('/').next()?;
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        && name.to_ascii_lowercase().ends_with(".w3x");
    ok.then_some(name)
}

/// A Warcraft III map is an MPQ archive: "MPQ\x1a" at offset 0 or after the 512-byte
/// map header (at any 512-byte boundary in the first 64 KB).
fn looks_like_map(head: &[u8]) -> bool {
    (0..head.len().min(64 * 1024)).step_by(512).any(|at| head[at..].starts_with(b"MPQ\x1a"))
}

/// Downloads W3Champions' current Direct Strike map into `folder` when it is missing.
/// Writes to a temporary file in the same folder, checks it is a complete map, then
/// moves it into place without ever replacing an existing file.
fn download_if_missing(folder: &Path, path: &str) -> Result<Option<String>, String> {
    use std::io::Write;
    let name = file_name_of(path).ok_or("W3Champions listed an unexpected map file name.")?;
    let target = folder.join(name);
    if target.exists() {
        return Ok(None);
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .redirects(3)
        .user_agent(concat!("GHost-Reforged/", env!("CARGO_PKG_VERSION")))
        .build();
    let response = agent
        .get(MAP_DOWNLOAD)
        .query("mapPath", path)
        .call()
        .map_err(|error| format!("Map download failed: {error}"))?;
    let expected: Option<u64> = response.header("Content-Length").and_then(|v| v.parse().ok());
    if expected.is_some_and(|size| size > MAP_LIMIT) {
        return Err("Map download refused: the file is unexpectedly large.".into());
    }
    let mut file = tempfile::Builder::new()
        .prefix(".ghost-download-")
        .tempfile_in(folder)
        .map_err(|error| format!("Cannot write to the W3C map folder: {error}"))?;
    let copied = std::io::copy(&mut response.into_reader().take(MAP_LIMIT + 1), &mut file)
        .map_err(|error| format!("Map download interrupted: {error}"))?;
    if copied > MAP_LIMIT || copied < 64 * 1024 || expected.is_some_and(|size| size != copied) {
        return Err("Map download incomplete; nothing was saved.".into());
    }
    file.flush().map_err(|error| error.to_string())?;
    let mut head = vec![0u8; 64 * 1024];
    {
        use std::io::{Seek, SeekFrom};
        let handle = file.as_file_mut();
        handle.seek(SeekFrom::Start(0)).map_err(|error| error.to_string())?;
        let read = handle.read(&mut head).map_err(|error| error.to_string())?;
        head.truncate(read);
    }
    if !looks_like_map(&head) {
        return Err("Downloaded file is not a Warcraft III map; nothing was saved.".into());
    }
    file.persist_noclobber(&target)
        .map_err(|error| format!("Could not save the map: {}", error.error))?;
    Ok(Some(name.to_owned()))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Patch {
    id: u64,
    #[serde(rename = "W3CMapId")]
    map_id: String,
    release_date: String,
    patch_version: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Notes { patches: Vec<NotePatch> }
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NotePatch { patch_version: String, sections: Vec<Section> }
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Section { section_title: String, notes: Vec<Note> }
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Note { title: String, note: String }

#[derive(Debug, Clone)]
pub(super) struct CheckResult {
    report: String,
    notice: Option<MapNotice>,
    /// W3Champions' map list or download did not work (its links may have changed).
    w3c_warning: Option<String>,
}

#[derive(Debug, Clone)]
struct MapNotice {
    current: String,
    newest: String,
    notes: Vec<String>,
    /// The map file just downloaded to the W3C folder, if any.
    downloaded: Option<String>,
}

impl MapNotice {
    fn visible(&self, selected: Option<&Path>, checked: Option<&Path>, blocked: bool,
        seen: &BTreeSet<String>) -> bool {
        !blocked && selected.is_some() && selected == checked && !seen.contains(&self.newest)
    }
}

#[derive(Default)]
pub(super) struct State {
    folder: Option<PathBuf>,
    busy: bool,
    report: String,
    checked_map: Option<PathBuf>,
    folder_error: Option<String>,
    notice_error: Option<String>,
    notice: Option<MapNotice>,
    seen: BTreeSet<String>,
    w3c_warning: Option<String>,
    /// Keep the W3C "exactly 6 players" rule in W3C copies (saved).
    keep_six: bool,
    preparing: bool,
    prepared: Option<PathBuf>,
    prepare_error: Option<String>,
}

impl State {
    pub(super) fn load(directory: &Path) -> Self {
        let folder = std::fs::read(directory.join(FOLDER_SETTING)).ok()
            .and_then(|bytes| serde_json::from_slice::<PathBuf>(&bytes).ok());
        let seen = std::fs::read(directory.join(SEEN_SETTING)).ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        let keep_six = std::fs::read(directory.join(W3C_SETTING)).ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or(false);
        Self { folder, seen, keep_six, ..Self::default() }
    }
}

fn save_folder(directory: &Path, folder: &Path) -> Result<(), String> {
    save_setting(directory, FOLDER_SETTING, folder)
}

fn save_setting<T: serde::Serialize + ?Sized>(directory: &Path, name: &str, value: &T) -> Result<(), String> {
    use std::io::Write;
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut file, value).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    file.persist(directory.join(name)).map_err(|e| e.to_string())?;
    Ok(())
}

// Only tolerate the observed naming separators and a numeric prefix. Keep the
// release suffix and reject arbitrary prefixes or modified-copy suffixes.
fn build(name: &str) -> Option<String> {
    let (prefix, rest) = name.to_ascii_lowercase().split_once("direct strike")
        .map(|(a,b)| (a.to_owned(), b.to_owned()))?;
    if !prefix.chars().all(|c| c.is_ascii_digit() || matches!(c, ' ' | '_' | '-')) { return None; }
    let value = rest.trim().replace('_', ".");
    let mut parts = value.split('.');
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(parts.next()?) || !digits(parts.next()?) { return None; }
    let fix = parts.next()?;
    let tail = fix.trim_start_matches(|c: char| c.is_ascii_digit());
    if fix.len() == tail.len() || parts.next().is_some()
        || !(tail.is_empty() || tail == "w3c" || (tail.as_bytes()[0].is_ascii_lowercase()
            && (tail.len() == 1 || tail.get(1..) == Some("w3c")))) { return None; }
    Some(value)
}

fn map_build(path: &Path) -> Option<String> {
    if !path.extension()?.eq_ignore_ascii_case("w3x") { return None; }
    let stem = path.file_stem()?.to_str()?;
    // Our W3C-mode copies keep the version of the map they were made from.
    let stem = stem.strip_suffix(ANY_SIZE_SUFFIX).or_else(|| stem.strip_suffix(W3C_SUFFIX)).unwrap_or(stem);
    build(stem)
}

const W3C_SUFFIX: &str = " W3C";
const ANY_SIZE_SUFFIX: &str = " W3C any-size";

/// W3Champions' current Direct Strike path, or a short reason why it is unavailable.
fn w3c_map_path(agent: &ureq::Agent) -> Result<String, String> {
    let response = agent
        .get(ACTIVE_MODES)
        .set("Accept", "application/json")
        .call()
        .map_err(|error| format!("map list unavailable ({error})"))?;
    let mut bytes = vec![];
    response
        .into_reader()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("map list unavailable ({error})"))?;
    let modes: Vec<ActiveMode> = serde_json::from_slice(&bytes)
        .map_err(|_| "map list format changed".to_owned())?;
    w3c_direct_strike(&modes)
        .map(str::to_owned)
        .ok_or_else(|| "Direct Strike is not in the W3Champions map list".to_owned())
}

/// Downloads (if needed) W3Champions' Direct Strike map and makes its W3C-mode copy in
/// `Documents/Warcraft III/Maps/GHost W3C`. Returns the copy; an existing copy is reused.
fn prepare(folder: Option<PathBuf>, keep_six: bool) -> Result<PathBuf, String> {
    let folder = folder.ok_or("Choose the W3C map folder in Options → Direct Strike first.")?;
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .redirects(0)
        .user_agent(concat!("GHost-Reforged/", env!("CARGO_PKG_VERSION")))
        .build();
    let path = w3c_map_path(&agent).map_err(|error| format!("W3Champions: {error}."))?;
    download_if_missing(&folder, &path)?;
    let name = file_name_of(&path).ok_or("W3Champions listed an unexpected map file name.")?;
    let source = folder.join(name);
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str()).ok_or("Unexpected map name.")?;
    let out = super::maps::documents_directory()
        .ok_or("Cannot locate Documents / Warcraft III / Maps.")?
        .join(W3C_FOLDER);
    let target = out.join(format!("{stem}{}.w3x", if keep_six { W3C_SUFFIX } else { ANY_SIZE_SUFFIX }));
    if !target.exists() {
        ghost_reforged::w3c_patch::patch_file(&source, &target, keep_six)?;
    }
    Ok(target)
}

async fn prepare_async(folder: Option<PathBuf>, keep_six: bool) -> Result<PathBuf, String> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .name("ghost-ds-w3c-copy".into())
        .spawn(move || { let _ = tx.send(prepare(folder, keep_six)); })
        .map_err(|error| error.to_string())?;
    rx.await.map_err(|_| "Making the W3C copy was interrupted.".to_owned())?
}

fn latest(patches: &[Patch]) -> Option<(&Patch, String)> {
    patches.iter().filter(|p| p.id != 0 && p.release_date.as_bytes().get(10) == Some(&b'T')
        && !p.patch_version.trim().is_empty())
        .filter_map(|p| Some((p, build(&p.map_id)?)))
        .max_by(|(a,_),(b,_)| a.release_date.cmp(&b.release_date).then(a.id.cmp(&b.id)))
}

fn fetch<T: serde::de::DeserializeOwned>(agent: &ureq::Agent, url: &str) -> Result<T, String> {
    let response = agent.get(url).set("Accept", "application/json").call().map_err(|error| error.to_string())?;
    let mut bytes = vec![];
    response.into_reader().take(LIMIT + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > LIMIT { return Err("DS Report response was too large.".into()); }
    decode(&bytes)
}

/// DS Report returns its JSON wrapped in a JSON string ("[{\"Id\":0,...}]"); accept
/// both that and plain JSON. Errors never repeat the response body (it can be huge).
fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    let short = |error: serde_json::Error| {
        format!("Unexpected DS Report response ({:?} error at line {}, column {}).",
            error.classify(), error.line(), error.column())
    };
    match serde_json::from_slice::<T>(bytes) {
        Ok(value) => Ok(value),
        Err(direct) => match serde_json::from_slice::<String>(bytes) {
            Ok(inner) => serde_json::from_str(&inner).map_err(short),
            Err(_) => Err(short(direct)),
        },
    }
}

fn check(folder: Option<PathBuf>, selected: Option<PathBuf>) -> Result<CheckResult, String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(8))
        .redirects(0).user_agent(concat!("GHost-Reforged/", env!("CARGO_PKG_VERSION"))).build();
    let patches: Vec<Patch> = fetch(&agent, PATCHES)?;
    let (patch, newest) = latest(&patches).ok_or("No recognised Direct Strike release was listed.")?;
    let mut report = format!("Latest listed W3C build: {newest} (stats patch {}, {}). Map ID: {}.",
        patch.patch_version, patch.release_date.split('T').next().unwrap_or(""), patch.map_id);
    let mut notice = None;
    if let Some(selected) = selected {
        let local = map_build(&selected);
        let status = match local.as_deref() {
            Some(value) if value == newest.as_str() => "matches the latest listed build by filename",
            Some(value) if patches.iter().any(|p| p.release_date < patch.release_date
                && build(&p.map_id).as_deref() == Some(value)) => {
                notice = Some(MapNotice { current: value.to_owned(), newest: newest.clone(), notes: vec![], downloaded: None });
                "older listed build; a newer release is listed"
            }
            _ => "not comparable by filename (possibly a custom or unlisted build)",
        };
        let name = selected.file_name().unwrap_or_default().to_string_lossy();
        report.push_str(&format!("\nSelected map: {name} ({status})."));
    }
    // Fetch W3Champions' current Direct Strike file into the W3C folder when it is missing.
    let mut w3c_warning = None;
    if let Some(folder) = &folder {
        match w3c_map_path(&agent).and_then(|path| download_if_missing(folder, &path)) {
            Ok(Some(name)) => {
                report.push_str(&format!("\nDownloaded from W3Champions: {name}"));
                if let Some(notice) = &mut notice { notice.downloaded = Some(name); }
            }
            Ok(None) => {}
            Err(error) => {
                report.push_str(&format!("\nW3Champions download: {error}"));
                w3c_warning = Some(error);
            }
        }
    }
    if let Some(folder) = folder {
        match std::fs::read_dir(&folder) {
            Ok(entries) => {
                let mut found = None;
                let mut incomplete = false;
                for entry in entries {
                    match entry.and_then(|entry| Ok((entry.file_type()?.is_file(), entry.path()))) {
                        Ok((true, path)) if map_build(&path).as_deref() == Some(newest.as_str()) => {
                            found = path.file_name().map(|name| name.to_string_lossy().into_owned());
                            break;
                        }
                        Err(_) => incomplete = true,
                        _ => {},
                    }
                }
                match found {
                    Some(name) => report.push_str(&format!("\nW3C folder: {name} found by filename (contents not verified).")),
                    None if incomplete => report.push_str("\nW3C folder: could not read every entry; file presence is unknown."),
                    None => report.push_str("\nW3C folder: no filename matched this build. Let W3Champions fetch it, then check again."),
                }
            }
            Err(error) => report.push_str(&format!("\nW3C folder could not be read: {error}")),
        }
    } else {
        report.push_str("\nChoose the W3Champions map folder once to also check which build is on disk.");
    }
    match fetch::<Notes>(&agent, NOTES) {
        Ok(notes) => {
            if let Some(entry) = notes.patches.iter().find(|p| p.patch_version.eq_ignore_ascii_case(&newest)) {
                report.push_str(&format!("\nPatch notes for {newest}:"));
                for (title, note) in entry.sections.iter().flat_map(|s| s.notes.iter().map(move |n| (&s.section_title, n))).take(4) {
                    let detail: String = note.note.chars().take(240).collect();
                    let title: String = title.chars().take(80).collect();
                    let heading: String = note.title.chars().take(140).collect();
                    let line = format!("{title}: {heading}. {detail}");
                    report.push_str(&format!("\n{line}"));
                    if let Some(notice) = &mut notice { notice.notes.push(line); }
                }
            } else { report.push_str("\nNo exact-build patch notes were found on the first page."); }
        }
        Err(_) => report.push_str("\nPatch notes unavailable; the release and folder check still completed."),
    }
    Ok(CheckResult { report, notice, w3c_warning })
}

async fn check_async(folder: Option<PathBuf>, selected: Option<PathBuf>) -> Result<CheckResult, String> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::Builder::new().name("ghost-ds-map-check".into())
        .spawn(move || { let _ = tx.send(check(folder, selected)); })
        .map_err(|error| error.to_string())?;
    rx.await.map_err(|_| "Map check was interrupted.".to_owned())?
}

impl App {
    pub(super) fn auto_ds_check(&mut self) -> Task<Message> {
        if self.ds_maps.folder.is_some() || is_ds(self.form.profile.map.as_deref()) {
            self.begin_ds_check()
        } else {
            Task::none()
        }
    }

    fn begin_ds_check(&mut self) -> Task<Message> {
        let state = &mut self.ds_maps;
        if state.busy { return Task::none(); }
        state.busy = true;
        state.report = "Checking Direct Strike releases and patch notes...".into();
        if state.checked_map != self.form.profile.map { state.notice = None; }
        state.checked_map = self.form.profile.map.clone();
        Task::perform(check_async(state.folder.clone(), state.checked_map.clone()), Message::DsMapChecked)
    }

    pub(super) fn ds_map_message(&mut self, message: &Message) -> Option<Task<Message>> {
        if matches!(message, Message::DismissDsMapNotice | Message::OpenDsMapNotes | Message::PrepareW3cCopy) {
            if let Some(build) = visible_notice(self).map(|notice| notice.newest.clone()) {
                self.ds_maps.seen.insert(build);
                self.ds_maps.notice_error = save_setting(&self.data_directory, SEEN_SETTING, &self.ds_maps.seen)
                    .err().map(|error| format!("Could not remember dismissed map notices: {error}"));
                if matches!(message, Message::OpenDsMapNotes) {
                    self.options_tab = super::options_view::OptionsTab::DirectStrike;
                    return Some(Task::done(Message::Page(super::app::Page::Options)));
                }
            }
            if !matches!(message, Message::PrepareW3cCopy) {
                return Some(Task::none());
            }
        }
        let state = &mut self.ds_maps;
        match message {
            Message::PickDsMapFolder if !state.busy => {
                state.busy = true;
                let start = state.folder.clone().or_else(|| super::maps::documents_directory()
                    .map(|d| d.join("Warcraft III/Maps")));
                Some(Task::perform(super::replays::pick(start), Message::DsMapFolderPicked))
            }
            Message::DsMapFolderPicked(result) => {
                state.busy = false;
                match result {
                    Ok(Some(folder)) => {
                        state.folder_error = save_folder(&self.data_directory, folder).err()
                            .map(|error| format!("Could not remember the W3C folder: {error}"));
                        state.folder = Some(folder.clone());
                        return Some(self.begin_ds_check());
                    }
                    Err(error) => state.report = error.clone(),
                    _ => {},
                }
                Some(Task::none())
            }
            Message::PrepareW3cCopy => {
                if state.preparing {
                    return Some(Task::none());
                }
                state.preparing = true;
                state.prepare_error = None;
                Some(Task::perform(prepare_async(state.folder.clone(), state.keep_six), Message::W3cCopyReady))
            }
            Message::W3cCopyReady(result) => {
                state.preparing = false;
                match result {
                    Ok(path) => {
                        state.prepared = Some(path.clone());
                        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                        self.log(&format!("W3C copy ready · {name}"));
                    }
                    Err(error) => {
                        let error: String = error.chars().take(200).collect();
                        state.prepare_error = Some(error.clone());
                        self.log(&format!("W3C copy failed · {error}"));
                    }
                }
                Some(Task::none())
            }
            Message::UseW3cCopy => {
                let Some(path) = state.prepared.clone() else { return Some(Task::none()); };
                if self.worker.is_some() {
                    self.notify(Err("Stop hosting first, then use the W3C copy.".into()), "");
                    return Some(Task::none());
                }
                if self.form.profile.automatic_name {
                    self.form.profile.lobby_pattern = super::map_name::pattern(&path);
                }
                self.form.profile.map = Some(path);
                let result = self.save();
                self.notify(result, "W3C copy selected for hosting.");
                return Some(self.begin_ds_check());
            }
            Message::KeepSixPlayers(value) => {
                state.keep_six = *value;
                state.prepared = None;
                state.folder_error = save_setting(&self.data_directory, W3C_SETTING, value).err()
                    .map(|error| format!("Could not save the W3C copy option: {error}"));
                Some(Task::none())
            }
            Message::AutoCheckDsMap => Some(self.auto_ds_check()),
            Message::CheckDsMap => Some(self.begin_ds_check()),
            Message::DsMapChecked(result) => {
                state.busy = false;
                match result {
                    Ok(result) => {
                        state.report = result.report.clone();
                        state.notice = result.notice.clone();
                        if result.w3c_warning.is_some() && result.w3c_warning != state.w3c_warning {
                            let line = format!(
                                "W3Champions map download not working · {} · the links may have changed",
                                result.w3c_warning.as_deref().unwrap_or("")
                            );
                            state.w3c_warning = result.w3c_warning.clone();
                            self.log(&line);
                            return Some(Task::none());
                        }
                        state.w3c_warning = result.w3c_warning.clone();
                    }
                    Err(error) => {
                        let error: String = error.chars().take(160).collect();
                        state.report = format!("Direct Strike check unavailable: {error}");
                    }
                }
                Some(Task::none())
            }
            Message::PickDsMapFolder => Some(Task::none()),
            _ => None,
        }
    }
}

fn is_ds(map: Option<&Path>) -> bool {
    map.is_some_and(ghost_reforged::config::is_direct_strike_map)
}

/// The selected map is an older listed build.
fn update_available(app: &App) -> bool {
    let selected = app.form.profile.map.as_deref();
    let state = &app.ds_maps;
    is_ds(selected)
        && state.checked_map.as_deref() == selected
        && state
            .report
            .lines()
            .any(|line| line.starts_with("Selected map:") && line.contains("older listed build; a newer release is listed"))
}

fn link<'a>(caption: &'a str, message: Option<Message>) -> Element<'a, Message> {
    let enabled = message.is_some();
    effects::hover(
        iced::widget::button(text(caption).size(13).color(if enabled { p::GOLD } else { p::MUTED }))
            .padding([0, 4])
            .style(p::inset)
            .on_press_maybe(message),
        enabled,
    )
}

fn line<'a>(value: String, color: Color) -> Element<'a, Message> {
    text(value).size(13).color(color).into()
}

/// Status-bar part for Direct Strike maps: progress, a ready copy, an update to get, or
/// a W3Champions warning. `None` when there is nothing to act on.
pub(super) fn status_action(app: &App) -> Option<Element<'_, Message>> {
    let state = &app.ds_maps;
    if state.preparing {
        return Some(line("Getting the W3C copy of Direct Strike…".into(), p::MUTED));
    }
    if let Some(error) = &state.prepare_error {
        return Some(row![line(format!("W3C copy failed: {error}"), p::ERROR), link("Retry ▸", Some(Message::PrepareW3cCopy))]
            .spacing(6).align_y(iced::Alignment::Center).into());
    }
    if let Some(path) = state.prepared.as_ref().filter(|path| app.form.profile.map.as_ref() != Some(*path)) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let idle = app.worker.is_none();
        return Some(row![
            line(format!("W3C copy ready: {name}"), p::GOLD),
            link(if idle { "Use it ▸" } else { "Use it (stop hosting first)" }, idle.then_some(Message::UseW3cCopy)),
        ].spacing(6).align_y(iced::Alignment::Center).into());
    }
    if update_available(app) {
        let newest = state.notice.as_ref().map(|n| n.newest.clone()).unwrap_or_default();
        return Some(row![
            line(format!("Direct Strike {newest} is out"), p::GOLD),
            link("Get W3C copy ▸", Some(Message::PrepareW3cCopy)),
        ].spacing(6).align_y(iced::Alignment::Center).into());
    }
    state.w3c_warning.as_ref().map(|warning| {
        line(format!("W3Champions map download not working ({warning}) · links may have changed"), p::ERROR)
    })
}

/// Host settings "Map version" value, e.g. "6.5.13f · up to date".
pub(super) fn version_row(app: &App) -> Option<String> {
    let state = &app.ds_maps;
    if !is_ds(app.form.profile.map.as_deref()) {
        return None;
    }
    let first = state.report.lines().next()?;
    if let Some(rest) = first.strip_prefix("Latest listed W3C build: ") {
        let build = rest.split_whitespace().next().unwrap_or(rest);
        let mine = state.report.lines().find(|line| line.starts_with("Selected map:"));
        return Some(if update_available(app) {
            format!("update available · {build} is out")
        } else if mine.is_some_and(|line| line.contains("matches the latest")) {
            format!("{build} · up to date")
        } else {
            format!("latest listed {build}")
        });
    }
    Some(if first.starts_with("Checking") {
        "checking…".into()
    } else {
        "check failed · see Options".into()
    })
}

fn visible_notice(app: &App) -> Option<&MapNotice> {
    let state = &app.ds_maps;
    let selected = app.form.profile.map.as_deref();
    let blocked = app.in_game || app.hidden || app.picking || app.close_prompt.is_some()
        || app.motion.modal_visible() || app.updates.available.is_some()
        || app.updates.downloading || app.updates.ready.is_some();
    state.notice.as_ref().filter(|n| is_ds(selected) && n.visible(
        selected, state.checked_map.as_deref(), blocked, &state.seen))
}

pub(super) fn modal<'a>(app: &'a App, base: Element<'a, Message>) -> Element<'a, Message> {
    let Some(notice) = visible_notice(app) else { return base; };
    let mut details = column![].spacing(8);
    if notice.notes.is_empty() {
        details = details.push(text("Patch notes for this exact build are not available yet.").size(14));
    } else {
        for note in &notice.notes { details = details.push(text(note).size(14)); }
    }
    let content = column![
        text("New Direct Strike map found").size(23).color(super::palette::GOLD),
        text(format!("Selected build: {}   |   New build: {}", notice.current, notice.newest)).size(16),
        scrollable(details.width(Fill)).height(150),
        muted(match &notice.downloaded {
            Some(name) => format!("Downloaded to your W3C map folder: {name}. Your selected map stays unchanged until you choose the new one."),
            None => "Your selected map stays unchanged.".to_owned(),
        }),
        muted("Get W3C copy downloads the map if needed and makes a W3C-rules copy in Maps / GHost W3C."),
        row![space().width(Fill), action("Map update options", Message::OpenDsMapNotes, true),
            action("Dismiss", Message::DismissDsMapNotice, true),
            action("Get W3C copy", Message::PrepareW3cCopy, !app.ds_maps.preparing)].spacing(10),
    ].spacing(12);
    stack![base,
        opaque(container(space()).width(Fill).height(Fill).style(|_| container::Style {
            background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.75).into()),
            ..Default::default()
        })),
        container(opaque(container(content).padding(24).width(520).style(super::palette::panel)))
            .center_x(Fill).center_y(Fill),
    ].into()
}

pub(super) fn section(app: &App) -> Element<'_, Message> {
    let state = &app.ds_maps;
    let folder = state.folder.as_ref().map(|p| p.display().to_string())
        .unwrap_or_else(|| "Choose the folder containing the original .w3x files downloaded by W3Champions.".into());
    column![text("Direct Strike map updates").size(18).color(super::palette::GOLD), muted(folder),
        row![action("Choose W3C map folder", Message::PickDsMapFolder, !state.busy),
            action("Check for map updates", Message::CheckDsMap, !state.busy)].spacing(8),
        muted("Checks automatically when you open the bot or start Direct Strike hosting, then every 15 minutes. When W3Champions has a Direct Strike file that is not in the W3C folder yet, it is downloaded there (never replacing a file). Your selected map is not changed."),
        muted(state.folder_error.as_deref().unwrap_or("")),
        muted(state.notice_error.as_deref().unwrap_or("")),
        text(state.w3c_warning.as_deref().map(|w| format!("W3Champions map download not working: {w}. The links may have changed; please report it.")).unwrap_or_default())
            .size(13).color(p::ERROR),
        muted(&state.report),
        iced::widget::rule::horizontal(1),
        text("W3C copy").size(18).color(p::GOLD),
        muted("Makes a copy of the latest W3Champions Direct Strike map with W3C rules always on (results, -draw, Fast Finish, teams), \
               in Documents / Warcraft III / Maps / GHost W3C. The original is never changed."),
        iced::widget::toggler(state.keep_six)
            .label("Keep the W3C 6-player rule (the game ends after 10 s if there are not exactly 6 players)")
            .size(19)
            .text_size(13)
            .on_toggle(Message::KeepSixPlayers),
        row![
            action("Make W3C copy", Message::PrepareW3cCopy, !state.preparing),
            action("Use W3C copy", Message::UseW3cCopy, state.prepared.is_some() && app.worker.is_none()),
        ].spacing(8),
        muted(match (&state.prepared, state.preparing) {
            (_, true) => "Working…".to_owned(),
            (Some(path), _) => format!("Ready: {}", path.display()),
            _ => String::new(),
        }),
        text(state.prepare_error.clone().unwrap_or_default()).size(13).color(p::ERROR),
    ].spacing(8).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_w3c_direct_strike_and_rejects_unsafe_names() {
        let modes: Vec<ActiveMode> = serde_json::from_str(r#"[
            {"id":1,"maps":[{"id":44,"name":"Autumn Leaves v2","path":"W3Champions/44_w3c_AutumnLeaves_v2.0.w3x"}]},
            {"id":1101,"maps":[{"id":5335,"name":"Direct Strike","path":"W3Champions/5335_Direct Strike 6.5.13f.w3x"}]}
        ]"#).unwrap();
        let path = w3c_direct_strike(&modes).unwrap();
        assert_eq!(file_name_of(path), Some("5335_Direct Strike 6.5.13f.w3x"));
        assert_eq!(map_build(Path::new(path)).as_deref(), Some("6.5.13f"));
        assert_eq!(map_build(Path::new("5335_Direct Strike 6.5.13f W3C any-size.w3x")).as_deref(), Some("6.5.13f"));
        assert_eq!(map_build(Path::new("5335_Direct Strike 6.5.13f W3C.w3x")).as_deref(), Some("6.5.13f"));
        for bad in ["W3Champions/..\\x.w3x", "W3Champions/a:b.w3x", "W3Champions/x.exe", "W3Champions/", "W3Champions/.hidden.w3x"] {
            assert!(file_name_of(bad).is_none(), "{bad}");
        }
        assert!(looks_like_map(b"MPQ\x1a rest"));
        let mut header = vec![0u8; 512];
        header.extend_from_slice(b"MPQ\x1a");
        assert!(looks_like_map(&header));
        assert!(!looks_like_map(b"<html>not a map</html>"));
    }

    #[test]
    fn an_existing_map_is_never_downloaded_again() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("5335_Direct Strike 6.5.13f.w3x"), b"existing").unwrap();
        // Returns before any network access because the file is already there.
        assert_eq!(download_if_missing(folder.path(), "W3Champions/5335_Direct Strike 6.5.13f.w3x"), Ok(None));
        assert_eq!(std::fs::read(folder.path().join("5335_Direct Strike 6.5.13f.w3x")).unwrap(), b"existing");
    }

    #[test]
    fn w3c_folder_is_remembered_and_can_be_replaced() {
        let data = tempfile::tempdir().unwrap();
        assert!(State::load(data.path()).folder.is_none());
        for name in ["Original W3C maps", "New W3C maps"] {
            let folder = data.path().join(name);
            save_folder(data.path(), &folder).unwrap();
            assert_eq!(State::load(data.path()).folder, Some(folder));
        }
    }

    #[test]
    fn notice_waits_until_unblocked_and_dismissal_survives_restart() {
        let data = tempfile::tempdir().unwrap();
        let map = Path::new("Direct Strike 6.5.12f.w3x");
        let notice = MapNotice { current: "6.5.12f".into(), newest: "6.5.13f".into(), notes: vec![], downloaded: None };
        let mut state = State::load(data.path());
        assert!(!notice.visible(Some(map), Some(map), true, &state.seen));
        assert!(notice.visible(Some(map), Some(map), false, &state.seen));
        assert!(!notice.visible(Some(Path::new("other.w3x")), Some(map), false, &state.seen));
        state.seen.insert(notice.newest.clone());
        save_setting(data.path(), SEEN_SETTING, &state.seen).unwrap();
        let seen = State::load(data.path()).seen;
        assert!(!notice.visible(Some(map), Some(map), false, &seen));
        let later = MapNotice { newest: "6.5.14".into(), ..notice };
        assert!(later.visible(Some(map), Some(map), false, &seen));
    }

    #[test]
    fn reads_double_encoded_responses_and_keeps_errors_short() {
        let inner = r#"[{"Id":73,"W3CMapId":"5Direct Strike 6_5_13f","ReleaseDate":"2026-10-20T23:25:48.853247","PatchVersion":"6.5.13"}]"#;
        let wrapped = serde_json::to_vec(inner).unwrap();
        for bytes in [inner.as_bytes(), wrapped.as_slice()] {
            let patches: Vec<Patch> = decode(bytes).unwrap();
            assert_eq!(latest(&patches).unwrap().1, "6.5.13f");
        }
        let error = decode::<Vec<Patch>>(&serde_json::to_vec(&"x".repeat(5000)).unwrap()).unwrap_err();
        assert!(error.len() < 120, "{error}");
    }

    #[test]
    fn ignores_all_and_keeps_hotfix_suffix_and_custom_copies_separate() {
        let patches: Vec<Patch> = serde_json::from_str(r#"[
            {"Id":0,"W3CMapId":"all","ReleaseDate":"0001-01-01T00:00:00","PatchVersion":"All"},
            {"Id":67,"W3CMapId":"5Direct Strike 6_5_12f","ReleaseDate":"2026-10-14T19:27:12.520468","PatchVersion":"6.5.12"},
            {"Id":73,"W3CMapId":"5Direct Strike 6_5_13f","ReleaseDate":"2026-10-20T23:25:48.853247","PatchVersion":"6.5.13"}
        ]"#).unwrap();
        let (patch, newest) = latest(&patches).unwrap();
        assert_eq!(patch.patch_version, "6.5.13");
        assert_eq!(newest, "6.5.13f");
        assert_eq!(map_build(Path::new("5335_Direct Strike 6.5.13f.w3x")), Some(newest));
        assert_ne!(map_build(Path::new("Direct Strike 6.5.13e.w3x")).as_deref(), Some("6.5.13f"));
        assert_eq!(map_build(Path::new("Direct Strike 6.5.13f Custom.w3x")), None);
    }
}
