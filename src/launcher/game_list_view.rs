//! "Game list" tab on the Hosting page and room alerts.
//!
//! The list comes from wc3stats.com, so it works without Warcraft III and without
//! hosting. It is fetched every 20 s while the tab is open, and every 30 s in the
//! background while room alerts are on (keywords set).
//!
//! Alerts only fire for rooms that were **not** in the list before: the first list
//! after starting (or after turning alerts on) is only remembered, never announced,
//! and a room is announced once. Rooms open for more than 10 minutes are never
//! announced (e.g. after the PC wakes up), so there is no burst of old rooms.
use super::{
    app::{App, Message, Page},
    effects,
    frame_art::Frame,
    palette as p,
    widgets::muted,
};
use ghost_reforged::joining::{JoinEvent, JoinTarget, Joiner, Place};
use ghost_reforged::hosting::{
    GAME_LIST_URL, GameDetail, ListedGame, game_detail_url, keyword_match, parse_detail, keywords, map_family, parse_wc3stats, search_match, similar,
};
use iced::{
    Alignment, Element, Fill, Task,
    widget::{button, column, container, row, scrollable, text, text_input, toggler},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

/// While the tab is open.
const TAB_REFRESH: Duration = Duration::from_secs(20);
/// Host clicked in a joined lobby: how long to wait for the game to leave it.
const LEAVE_TO_HOST: Duration = Duration::from_secs(20);
/// In the background, while room alerts are on.
const ALERT_REFRESH: Duration = Duration::from_secs(30);
/// After a failed fetch, wait at least this long.
const ERROR_BACKOFF: Duration = Duration::from_secs(60);
/// Rooms open longer than this are never announced as new.
const NEW_ROOM_SECONDS: u64 = 600;
/// Toasts per fetch; more new rooms are summed up in one extra toast.
const MAX_TOASTS: usize = 3;
const SETTINGS_FILE: &str = "room_alerts.json";
/// wc3stats' map icon, downloaded once into `cache/` and reused (offline too).
const MAP_ICON_URL: &str = "https://wc3stats.com/assets/icons/map.png";
const MAP_ICON_FILE: &str = "wc3stats-map.png";
const PICTURE_LIMIT: u64 = 2 * 1024 * 1024;
const PICTURE_MAX_SIDE: u32 = 1024;
/// Map pictures kept in memory (only for rooms you open).
const THUMB_CACHE: usize = 40;

/// A decoded RGBA picture, sent from the download thread.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

fn decode_picture(bytes: &[u8]) -> Result<Picture, String> {
    let picture = ::image::load_from_memory(bytes)
        .map_err(|_| "The picture is not a PNG or JPEG.".to_owned())?
        .to_rgba8();
    if picture.width() == 0 || picture.width() > PICTURE_MAX_SIDE || picture.height() > PICTURE_MAX_SIDE {
        return Err("The picture has an unexpected size.".into());
    }
    Ok(Picture { width: picture.width(), height: picture.height(), pixels: picture.into_raw() })
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .redirects(2)
        .user_agent(concat!("GHost-Reforged/", env!("CARGO_PKG_VERSION")))
        .build();
    let response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("HTTP {code}"),
        ureq::Error::Transport(_) => "not reachable".to_owned(),
    })?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(PICTURE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "download interrupted".to_owned())?;
    if bytes.len() as u64 > PICTURE_LIMIT {
        return Err("too large".into());
    }
    Ok(bytes)
}

/// The cached icon if it is there and valid; otherwise download, check and save it.
/// A damaged cached file is replaced.
fn map_icon(cache: &Path) -> Result<Picture, String> {
    let path = cache.join(MAP_ICON_FILE);
    if let Ok(bytes) = std::fs::read(&path)
        && let Ok(picture) = decode_picture(&bytes)
    {
        return Ok(picture);
    }
    let bytes = download(MAP_ICON_URL)?;
    let picture = decode_picture(&bytes)?;
    let _ = std::fs::create_dir_all(cache);
    if let Ok(mut file) = tempfile::NamedTempFile::new_in(cache) {
        use std::io::Write;
        if file.write_all(&bytes).is_ok() {
            let _ = file.persist(&path);
        }
    }
    Ok(picture)
}

fn fetch_detail(id: u64) -> Result<GameDetail, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .user_agent(concat!("GHost-Reforged/", env!("CARGO_PKG_VERSION")))
        .build();
    let response = agent
        .get(&game_detail_url(id))
        .set("Accept", "application/json")
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(404, _) => "This room is no longer listed.".to_owned(),
            ureq::Error::Status(code, _) => format!("wc3stats.com answered HTTP {code}."),
            ureq::Error::Transport(_) => "wc3stats.com could not be reached.".to_owned(),
        })?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(PICTURE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "The room details download was interrupted.".to_owned())?;
    if bytes.len() as u64 > PICTURE_LIMIT {
        return Err("The room details were unexpectedly large.".into());
    }
    parse_detail(&bytes)
}

/// Details are fetched again when a room is reopened after this long.
const DETAIL_FRESH: Duration = Duration::from_secs(30);

async fn on_thread<T: Send + 'static>(job: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .name("ghost-game-list-picture".into())
        .spawn(move || {
            let _ = tx.send(job());
        })
        .map_err(|error| error.to_string())?;
    rx.await.map_err(|_| "interrupted".to_owned())?
}
const RESPONSE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertSettings {
    pub enabled: bool,
    /// As typed: "ds, direct strike".
    pub keywords: String,
    /// Join the first matching room automatically while not in a lobby or match.
    /// Never restored at start: [`GameListState::load`] always turns it off, so old
    /// keywords cannot join a room by themselves after a restart.
    pub auto_join: bool,
    /// When the keywords were last changed (unix seconds); None in older files.
    pub keywords_set: Option<u64>,
}

/// While auto-join is on, the list is checked this often.
const AUTO_JOIN_REFRESH: Duration = Duration::from_secs(15);
/// Pause after a join attempt ends before auto-join picks another room.
const AUTO_JOIN_PAUSE: Duration = Duration::from_secs(5);
/// Auto-join switches itself off when it has not joined a room for this long.
const AUTO_JOIN_LIMIT: Duration = Duration::from_secs(30 * 60);
/// Keywords changed while auto-join is on: wait this long after the last keystroke,
/// so a half-typed keyword ("d" on the way to "ds") never picks a room.
const KEYWORD_SETTLE: Duration = Duration::from_secs(3);
/// Search box length limit.
const SEARCH_LIMIT: usize = 100;

/// The room auto-join takes: matches a keyword, has a free slot, was not tried
/// before and is not your own. The fullest room wins (it starts soonest); ties go
/// to the newest room.
pub fn pick_room<'a>(
    games: &'a [ListedGame],
    keys: &[String],
    tried: &HashSet<u64>,
    own: &[&str],
) -> Option<&'a ListedGame> {
    if keys.is_empty() {
        return None;
    }
    games
        .iter()
        .filter(|g| g.max_players > 0 && g.players < g.max_players && !g.name.trim().is_empty())
        .filter(|g| !tried.contains(&g.id))
        .filter(|g| !own.iter().any(|mine| !mine.is_empty() && (*mine == g.name || *mine == g.host)))
        .filter(|g| keyword_match(g, keys).is_some())
        .max_by(|a, b| {
            a.players
                .cmp(&b.players)
                .then(b.uptime.unwrap_or(u64::MAX).cmp(&a.uptime.unwrap_or(u64::MAX)))
        })
}

/// Remembers which rooms were already listed, so only new ones are announced.
#[derive(Debug, Default)]
pub struct RoomWatch {
    seen: HashSet<u64>,
    primed: bool,
}

impl RoomWatch {
    /// Forget everything; the next list is only remembered.
    pub fn reset(&mut self) {
        self.seen.clear();
        self.primed = false;
    }

    /// Rooms in `games` that are new since the last list, still young and match a
    /// keyword: (game, keyword). Every listed room is remembered either way.
    pub fn update<'a>(
        &mut self,
        games: &'a [ListedGame],
        keys: &[String],
        own: &[&str],
    ) -> Vec<(&'a ListedGame, String)> {
        let first = !self.primed;
        self.primed = true;
        let mut found = Vec::new();
        for game in games {
            let new = self.seen.insert(game.id);
            if first || !new || game.uptime.is_some_and(|up| up > NEW_ROOM_SECONDS) {
                continue;
            }
            if own.iter().any(|mine| !mine.is_empty() && (*mine == game.name || *mine == game.host)) {
                continue;
            }
            if let Some(key) = keyword_match(game, keys) {
                found.push((game, key.to_owned()));
            }
        }
        // Keep memory small: once large, keep only rooms still listed.
        if self.seen.len() > 50_000 {
            let listed: HashSet<u64> = games.iter().map(|g| g.id).collect();
            self.seen.retain(|id| listed.contains(id));
        }
        found
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoomSort {
    #[default]
    MapFirst,
    Name,
    Players,
}

fn sort_rooms(shown: &mut [(&ListedGame, bool)], sort: RoomSort) {
    match sort {
        RoomSort::MapFirst => shown.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.players.cmp(&a.0.players))),
        RoomSort::Name => shown.sort_by_cached_key(|(game, _)| (display_name(game).to_lowercase(), game.id)),
        RoomSort::Players => shown.sort_by_cached_key(|(game, _)| {
            (std::cmp::Reverse(game.players), display_name(game).to_lowercase(), game.id)
        }),
    }
}

#[derive(Debug, Default)]
pub struct GameListState {
    sort: RoomSort,
    pub games: Vec<ListedGame>,
    pub received: Option<Instant>,
    pub requested: Option<Instant>,
    pub fetching: bool,
    pub error: Option<String>,
    pub show_all: bool,
    pub alerts: AlertSettings,
    pub alert_error: Option<String>,
    pub watch: RoomWatch,
    /// Rooms announced this session (shown in gold in the list).
    pub alerted: HashSet<u64>,
    /// The room whose details are open.
    pub expanded: Option<u64>,
    pub icon: Option<iced::widget::image::Handle>,
    icon_tried: bool,
    /// Map pictures by room: None while loading or when there is none.
    thumbs: std::collections::HashMap<u64, Option<iced::widget::image::Handle>>,
    /// Room details (`/gamelist/{id}`), fetched when a room is opened: when, result.
    details: std::collections::HashMap<u64, (Instant, Option<Result<GameDetail, String>>)>,
    /// Watches the game and joins rooms (runs while auto-join is on or a join is going).
    joiner: Option<Joiner>,
    /// Where the game is, as reported by the joiner.
    pub place: Place,
    /// Join in progress: (room id, room name, started by auto-join).
    pub attempt: Option<(u64, String, bool)>,
    /// A manual Join click waits for the next successful list refresh.
    pending_join: Option<(u64, String)>,
    /// A native-list timeout is checked against wc3stats before reporting it.
    recheck: Option<(u64, String, String)>,
    /// Rooms auto-join already tried (or you joined); never picked again this session.
    tried: HashSet<u64>,
    pub join_note: Option<String>,
    next_auto: Option<Instant>,
    /// Hosting is running (copied each poll; the details panel only sees this state).
    pub hosting: bool,
    /// Roster of the lobby you joined, as Warcraft III reports it.
    pub joined_lobby: Option<ghost_reforged::hosting::Snapshot>,
    /// You joined a room while this game runs: keep watching it, so "W3 in background"
    /// can hide it again after the match.
    pub joined_session: bool,
    /// The match results screen is open (reported by the joiner).
    pub results: bool,
    /// Search box: narrows the list only. Not saved; alerts and auto-join ignore it.
    pub search: String,
    /// When auto-join was turned on (for [`AUTO_JOIN_LIMIT`]).
    auto_since: Option<Instant>,
}

impl GameListState {
    /// No join in progress or about to start: no attempt, no waiting Join click, no
    /// recheck and no auto-join looking for a room.
    pub(super) fn join_idle(&self) -> bool {
        self.attempt.is_none()
            && self.pending_join.is_none()
            && self.recheck.is_none()
            && !self.alerts.auto_join
    }

    pub fn load(directory: &Path) -> Self {
        let alerts: AlertSettings = std::fs::read(directory.join(SETTINGS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        // Auto-join always starts off: it must be turned on again on purpose.
        let alerts = AlertSettings { auto_join: false, ..alerts };
        Self { alerts, ..Self::default() }
    }

    fn save(&mut self, directory: &Path) {
        use std::io::Write;
        let result = (|| -> Result<(), String> {
            let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
            serde_json::to_writer(&mut file, &self.alerts).map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())?;
            file.persist(directory.join(SETTINGS_FILE)).map_err(|e| e.to_string())?;
            Ok(())
        })();
        self.alert_error = result.err().map(|e| format!("Could not save room alerts: {e}"));
    }

    pub fn joiner_active(&self) -> bool {
        self.joiner.is_some()
    }

    pub fn alert_keys(&self) -> Vec<String> {
        if self.alerts.enabled { keywords(&self.alerts.keywords) } else { Vec::new() }
    }

    /// How often to fetch now, if at all.
    fn interval(&self, tab_open: bool) -> Option<Duration> {
        let base = (if self.alerts.auto_join && !keywords(&self.alerts.keywords).is_empty() {
            Some(AUTO_JOIN_REFRESH)
        } else if tab_open {
            Some(TAB_REFRESH)
        } else if !self.alert_keys().is_empty() {
            Some(ALERT_REFRESH)
        } else {
            None
        })?;
        Some(if self.error.is_some() { base.max(ERROR_BACKOFF) } else { base })
    }

    fn due(&self, tab_open: bool) -> bool {
        !self.fetching
            && self
                .interval(tab_open)
                .is_some_and(|every| self.requested.is_none_or(|at| at.elapsed() >= every))
    }
}

fn fetch() -> Result<Vec<ListedGame>, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(15))
        .user_agent(concat!("GHost-Reforged/", env!("CARGO_PKG_VERSION")))
        .build();
    let response = agent
        .get(GAME_LIST_URL)
        .set("Accept", "application/json")
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(code, _) => format!("wc3stats.com answered HTTP {code}."),
            ureq::Error::Transport(_) => "wc3stats.com could not be reached.".to_owned(),
        })?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(RESPONSE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "The game list download was interrupted.".to_owned())?;
    if bytes.len() as u64 > RESPONSE_LIMIT {
        return Err("The game list answer was unexpectedly large.".into());
    }
    parse_wc3stats(&bytes)
}

async fn fetch_async() -> Result<Vec<ListedGame>, String> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::Builder::new()
        .name("ghost-game-list".into())
        .spawn(move || {
            let _ = tx.send(fetch());
        })
        .map_err(|error| error.to_string())?;
    rx.await.map_err(|_| "The game list request was interrupted.".to_owned())?
}

impl App {
    fn game_tab_open(&self) -> bool {
        self.page == Page::Hosting && self.show_game_list && !self.hidden
    }

    fn start_game_list_fetch(&mut self) -> Task<Message> {
        if self.game_list.fetching {
            return Task::none();
        }
        self.game_list.fetching = true;
        self.game_list.requested = Some(Instant::now());
        Task::perform(fetch_async(), Message::GameListFetched)
    }

    /// Called from the 3-second poll: fetch when the tab or room alerts need it.
    pub(super) fn game_list_poll(&mut self) -> Task<Message> {
        self.sync_joiner();
        self.maybe_auto_join();
        let icon = if self.game_tab_open() && !self.game_list.icon_tried {
            self.game_list.icon_tried = true;
            let cache = self.data_directory.join("cache");
            Task::perform(on_thread(move || map_icon(&cache)), Message::GameListIcon)
        } else {
            Task::none()
        };
        let list = if (self.game_list.recheck.is_some() && !self.game_list.fetching) || self.game_list.due(self.game_tab_open()) {
            self.start_game_list_fetch()
        } else {
            Task::none()
        };
        Task::batch([icon, list])
    }

    pub(super) fn game_list_message(&mut self, message: &Message) -> Option<Task<Message>> {
        match message {
            Message::GameListTab(show) => {
                self.show_game_list = *show;
                if !*show {
                    return Some(Task::none());
                }
                if self.game_list.icon.is_none() {
                    self.game_list.icon_tried = false;
                }
                let fresh = self.game_list.received.is_some_and(|at| at.elapsed() < Duration::from_secs(5));
                Some(if fresh { Task::none() } else { self.start_game_list_fetch() })
            }
            Message::GameListRefresh => Some(self.start_game_list_fetch()),
            Message::GameListSort(sort) => {
                self.game_list.sort = *sort;
                Some(Task::none())
            }
            Message::GameListToggle(id) => {
                let id = *id;
                let state = &mut self.game_list;
                state.expanded = (state.expanded != Some(id)).then_some(id);
                if state.expanded.is_none() {
                    return Some(Task::none());
                }
                let thumb = state.games.iter().find(|g| g.id == id).and_then(|g| g.thumbnail.clone());
                let mut tasks = vec![self.load_thumb(id, thumb)];
                let state = &mut self.game_list;
                let stale = state.details.get(&id).is_none_or(|(at, result)| {
                    result.is_some() && at.elapsed() >= DETAIL_FRESH
                });
                if stale {
                    if state.details.len() >= THUMB_CACHE {
                        state.details.clear();
                    }
                    state.details.insert(id, (Instant::now(), None));
                    tasks.push(Task::perform(on_thread(move || fetch_detail(id)), move |result| {
                        Message::GameListDetail(id, result)
                    }));
                }
                Some(Task::batch(tasks))
            }
            Message::GameListDetail(id, result) => {
                let thumb = result.as_ref().ok().and_then(|d| d.thumbnail.clone());
                self.game_list.details.insert(*id, (Instant::now(), Some(result.clone())));
                Some(self.load_thumb(*id, thumb))
            }
            Message::GameListIcon(result) => {
                match result {
                    Ok(p) => {
                        self.game_list.icon = Some(iced::widget::image::Handle::from_rgba(p.width, p.height, p.pixels.clone()));
                    }
                    // Tried again the next time the tab is opened; rows work without it.
                    Err(_) => {}
                }
                Some(Task::none())
            }
            Message::GameListThumb(id, result) => {
                if let Ok(p) = result {
                    self.game_list.thumbs.insert(
                        *id,
                        Some(iced::widget::image::Handle::from_rgba(p.width, p.height, p.pixels.clone())),
                    );
                }
                Some(Task::none())
            }
            Message::GameListAll(all) => {
                self.game_list.show_all = *all;
                Some(Task::none())
            }
            Message::AutoJoin(on) => {
                if *on && self.worker.is_some() {
                    self.game_list.join_note = Some("Stop hosting to use auto-join.".into());
                    return Some(Task::none());
                }
                if *on && keywords(&self.game_list.alerts.keywords).is_empty() {
                    self.game_list.join_note = Some("Auto-join: type keywords first.".into());
                    return Some(Task::none());
                }
                self.game_list.alerts.auto_join = *on;
                self.game_list.auto_since = on.then(Instant::now);
                self.game_list.next_auto = None;
                let directory = self.data_directory.clone();
                self.game_list.save(&directory);
                let line = if *on {
                    format!(
                        "Auto-join on · keywords \"{}\"{} · turns off after a join or {} min",
                        keywords(&self.game_list.alerts.keywords).join(", "),
                        keywords_age(self.game_list.alerts.keywords_set, unix_now())
                            .map(|age| format!(" (set {age})"))
                            .unwrap_or_default(),
                        AUTO_JOIN_LIMIT.as_secs() / 60
                    )
                } else {
                    "Auto-join off".to_owned()
                };
                self.log(&line);
                self.sync_joiner();
                let fetch = if *on { self.start_game_list_fetch() } else { Task::none() };
                Some(fetch)
            }
            Message::GameListJoin(id) => {
                if self.worker.is_none()
                    && let Some(game) = self.game_list.games.iter().find(|g| g.id == *id)
                    && app_join_allowed(&self.game_list, game).is_ok()
                {
                    self.game_list.pending_join = Some((game.id, game.name.clone()));
                    self.game_list.join_note = Some("Checking if the room is still available…".into());
                    return Some(self.start_game_list_fetch());
                }
                Some(Task::none())
            }
            Message::RoomAlerts(on) => {
                self.game_list.alerts.enabled = *on;
                // Rooms already open when alerts are turned on are never announced.
                self.game_list.watch.reset();
                if !self.game_list.games.is_empty() {
                    let games = self.game_list.games.clone();
                    self.game_list.watch.update(&games, &[], &[]);
                }
                let directory = self.data_directory.clone();
                self.game_list.save(&directory);
                Some(Task::none())
            }
            Message::AlertKeywords(value) => {
                let value: String = value.chars().filter(|c| *c != '\r').take(300).collect();
                self.set_alert_keywords(value);
                Some(Task::none())
            }
            Message::GameListSearch(value) => {
                self.game_list.search = value.chars().filter(|c| !c.is_control()).take(SEARCH_LIMIT).collect();
                Some(Task::none())
            }
            Message::SearchToKeywords => {
                let search = self.game_list.search.trim().to_owned();
                if keywords(&search).is_empty() {
                    return Some(Task::none());
                }
                let old = self.game_list.alerts.keywords.trim().to_owned();
                if old == search {
                    return Some(Task::none());
                }
                self.set_alert_keywords(search.clone());
                let old = if old.is_empty() { "(none)".to_owned() } else { format!("\"{old}\"") };
                self.log(&format!("Alert keywords changed from {old} to \"{search}\" (from the search box)"));
                Some(Task::none())
            }
            Message::GameListFetched(result) => {
                self.game_list.fetching = false;
                match result {
                    Ok(games) => {
                        let keys = self.game_list.alert_keys();
                        let own_lobby = self.lobby.as_ref().map(|l| l.name.clone()).unwrap_or_default();
                        let own_name = self.own_name.clone().unwrap_or_default();
                        let found: Vec<(ListedGame, String)> = self
                            .game_list
                            .watch
                            .update(games, &keys, &[own_lobby.as_str(), own_name.as_str()])
                            .into_iter()
                            .map(|(game, key)| (game.clone(), key))
                            .collect();
                        self.game_list.games = games.clone();
                        self.game_list.received = Some(Instant::now());
                        if self.game_list.error.take().is_some() {
                            self.log("Game list · wc3stats.com is reachable again");
                        }
                        self.announce_rooms(&found);
                        if let Some((id, room, reason)) = self.game_list.recheck.take() {
                            let message = match available_room(games, id) {
                                Ok(_) => format!("{reason} It still appears on wc3stats. Check Multiplayer > Custom Games and retry if the room is visible there."),
                                Err(status) => status.to_owned(),
                            };
                            self.note_join_failure(&room, &message);
                        }
                        if let Some((id, room)) = self.game_list.pending_join.take() {
                            match available_room(games, id) {
                                Ok(game) if self.worker.is_none() && app_join_allowed(&self.game_list, game).is_ok() => {
                                    self.start_join(game, false, "");
                                }
                                Ok(_) => self.note_join_failure(&room, "Join is unavailable while in a lobby, match, or hosting."),
                                Err(status) => self.note_join_failure(&room, status),
                            }
                        }
                        self.maybe_auto_join();
                    }
                    Err(error) => {
                        if self.game_list.error.as_deref() != Some(error.as_str()) {
                            self.record_error("Game list", error);
                        }
                        self.game_list.error = Some(error.clone());
                        if let Some((_, room)) = self.game_list.pending_join.take() {
                            self.note_join_failure(&room, "Could not refresh the game list. Retry when wc3stats is reachable.");
                        }
                        if let Some((_, room, reason)) = self.game_list.recheck.take() {
                            self.note_join_failure(&room, &format!("{reason} The public list could not be refreshed."));
                        }
                    }
                }
                Some(Task::none())
            }
            _ => None,
        }
    }

    /// Runs the joiner while auto-join is on or a join is in progress, never while hosting.
    pub(super) fn sync_joiner(&mut self) {
        self.game_list.hosting = self.worker.is_some();
        let state = &mut self.game_list;
        let want = self.worker.is_none() && (state.alerts.auto_join || state.attempt.is_some()
            || matches!(state.place, Place::Lobby(_) | Place::InGame)
            || (state.joined_session && self.form.profile.run_in_background)
            // Keep watching after a joined match, so an idle game can be closed.
            || (state.joined_session && self.form.profile.idle_exit)
            || self.host_after_leave.is_some());
        match (want, state.joiner.is_some()) {
            (true, false) => match {
                ghost_reforged::background::RUN_IN_BACKGROUND.store(
                    self.form.profile.run_in_background,
                    std::sync::atomic::Ordering::SeqCst,
                );
                Joiner::start()
            } {
                Ok(joiner) => state.joiner = Some(joiner),
                Err(error) => state.join_note = Some(error),
            },
            (false, true) => {
                state.joiner = None;
                state.attempt = None;
                state.place = Place::default();
                state.results = false;
                state.joined_lobby = None;
                state.joined_session = false;
            }
            _ => {}
        }
    }

    /// Hosting takes over the game: auto-join is switched off and any join stops.
    pub(super) fn stop_joining_for_hosting(&mut self) {
        let state = &mut self.game_list;
        let was_on = state.alerts.auto_join;
        state.alerts.auto_join = false;
        state.joiner = None;
        state.attempt = None;
        state.pending_join = None;
        state.recheck = None;
        state.place = Place::default();
        state.results = false;
        state.join_note = None;
        state.joined_lobby = None;
        state.joined_session = false;
        state.hosting = true;
        if was_on {
            let directory = self.data_directory.clone();
            self.game_list.save(&directory);
            self.log("Auto-join turned off: hosting started");
        }
    }

    /// New alert keywords (typed or copied from the search box): saved with the time,
    /// and auto-join, if on, waits until they stop changing.
    fn set_alert_keywords(&mut self, value: String) {
        let state = &mut self.game_list;
        if state.alerts.keywords == value {
            return;
        }
        state.alerts.keywords = value;
        state.alerts.keywords_set = Some(unix_now());
        if state.alerts.auto_join {
            state.next_auto = Some(Instant::now() + KEYWORD_SETTLE);
        }
        let directory = self.data_directory.clone();
        self.game_list.save(&directory);
    }

    fn start_join(&mut self, game: &ListedGame, auto: bool, keyword: &str) {
        let state = &mut self.game_list;
        state.tried.insert(game.id);
        state.attempt = Some((game.id, game.name.clone(), auto));
        state.join_note = Some(format!("Joining \"{}\"…", game.name));
        self.sync_joiner();
        if let Some(joiner) = &self.game_list.joiner {
            joiner.join(JoinTarget { id: game.id, room: game.name.clone() });
        }
        let detail = room_detail(game);
        let line = if auto {
            format!("Auto-join · joining \"{}\" · {detail} · matched \"{keyword}\"", game.name)
        } else {
            format!("Join · joining \"{}\" · {detail}", game.name)
        };
        self.log(&line);
    }

    /// Picks a room for auto-join when allowed: not hosting, not joining, not in a lobby or
    /// match, and a short pause after the last attempt.
    fn maybe_auto_join(&mut self) {
        // Nothing joined for a while: stop, so an old setting never joins a room later.
        let expired = {
            let state = &self.game_list;
            state.alerts.auto_join
                && state.attempt.is_none()
                && state.pending_join.is_none()
                && state.auto_since.is_some_and(|at| at.elapsed() >= AUTO_JOIN_LIMIT)
        };
        if expired {
            let state = &mut self.game_list;
            state.alerts.auto_join = false;
            state.auto_since = None;
            let note = format!(
                "Auto-join turned off: no room joined in {} min. Turn it on again to keep looking.",
                AUTO_JOIN_LIMIT.as_secs() / 60
            );
            state.join_note = Some(note.clone());
            let directory = self.data_directory.clone();
            self.game_list.save(&directory);
            self.log(&note);
            self.sync_joiner();
            return;
        }
        let state = &self.game_list;
        if !state.alerts.auto_join
            || self.worker.is_some()
            || state.attempt.is_some()
            || state.pending_join.is_some()
            || state.recheck.is_some()
            || state.error.is_some()
            || state.received.is_none_or(|at| at.elapsed() >= TAB_REFRESH)
            || state.joiner.is_none()
            || !matches!(state.place, Place::NoGame | Place::Menu)
            || state.next_auto.is_some_and(|at| Instant::now() < at)
        {
            return;
        }
        let keys = keywords(&state.alerts.keywords);
        let Some(game) = auto_join_target(self).cloned() else {
            return;
        };
        let keyword = keyword_match(&game, &keys).unwrap_or("").to_owned();
        self.start_join(&game, true, &keyword);
    }

    fn note_join_failure(&mut self, room: &str, reason: &str) {
        self.game_list.join_note = Some(format!("Could not join \"{room}\": {reason}"));
        self.record_error("Join", &format!("could not join \"{room}\": {reason}"));
    }

    /// Joiner events, every 250 ms while it runs.
    pub(super) fn poll_joiner(&mut self) {
        let mut events = Vec::new();
        if let Some(joiner) = &self.game_list.joiner {
            while let Some(event) = joiner.receive() {
                events.push(event);
                if events.len() >= 64 {
                    break;
                }
            }
        }
        for event in events {
            match event {
                JoinEvent::Place(place) => {
                    if place == Place::NoGame {
                        self.game_list.joined_session = false;
                    }
                    if !matches!(place, Place::Lobby(_)) {
                        self.game_list.joined_lobby = None;
                    }
                    if place != Place::InGame {
                        self.game_list.results = false;
                    }
                    self.game_list.place = place;
                }
                JoinEvent::Results(open) => self.game_list.results = open,
                JoinEvent::Lobby(snapshot) => {
                    if let Some(lobby) = &snapshot {
                        self.chat.lobby(&lobby.name, super::journal::clock(), &super::journal::today());
                    }
                    self.game_list.joined_lobby = snapshot;
                }
                JoinEvent::Chat { sender, text, own } => {
                    if !own {
                        self.sound(super::sounds::Sound::Chat);
                        if self.side_tab != super::app::SideTab::Chat {
                            self.chat_unread += 1;
                        }
                    }
                    self.chat.push(super::journal::clock(), sender, text, own, None, &super::journal::today());
                }
                JoinEvent::Status(text) => {
                    self.log(&format!("Join · {text}"));
                    self.game_list.join_note = Some(text);
                }
                JoinEvent::Joined { id, lobby } => {
                    if self.game_list.attempt.as_ref().is_some_and(|a| a.0 == id) {
                        self.game_list.attempt = None;
                    }
                    self.game_list.place = Place::Lobby(lobby.clone());
                    self.game_list.joined_session = true;
                    // Show the joined lobby (roster and chat) instead of the room list.
                    self.show_game_list = false;
                    self.chat.lobby(&lobby, super::journal::clock(), &super::journal::today());
                    if self.game_list.alerts.auto_join {
                        self.game_list.alerts.auto_join = false;
                        let directory = self.data_directory.clone();
                        self.game_list.save(&directory);
                        self.log("Auto-join turned off after joining. Turn it on again to find another room.");
                    }
                    self.game_list.join_note = None;
                    self.game_list.next_auto = Some(Instant::now() + AUTO_JOIN_PAUSE);
                    self.log_line(&format!("Joined \"{lobby}\""), true);
                    self.sound(super::sounds::Sound::RoomAlert);
                    super::tray::balloon("Joined a room", &lobby);
                }
                JoinEvent::Failed { id, reason, permanent } => {
                    let Some((current, room, auto)) = self.game_list.attempt.clone() else { continue };
                    if current != id {
                        continue;
                    }
                    self.game_list.attempt = None;
                    self.game_list.next_auto = Some(Instant::now() + AUTO_JOIN_PAUSE);
                    if reason == ghost_reforged::joining::ROOM_NOT_LISTED {
                        self.game_list.recheck = Some((id, room, reason));
                        self.game_list.join_note = Some("Rechecking if the room is still listed…".into());
                    } else {
                        self.note_join_failure(&room, &reason);
                    }
                    if permanent && auto && self.game_list.alerts.auto_join {
                        self.game_list.alerts.auto_join = false;
                        let directory = self.data_directory.clone();
                        self.game_list.save(&directory);
                        self.log("Auto-join turned off until this is fixed");
                    }
                }
            }
        }
        // Host was clicked in a joined lobby: host once the game is back at a menu.
        if let Some(since) = self.host_after_leave {
            if matches!(self.game_list.place, Place::Menu | Place::NoGame) {
                self.host_after_leave = None;
                self.host_pending = true;
            } else if since.elapsed() >= LEAVE_TO_HOST {
                self.host_after_leave = None;
                self.notify(
                    Err("Warcraft III did not leave the joined lobby. Leave it in the game, then click Host.".into()),
                    "",
                );
            }
        }
        self.sync_joiner();
        self.maybe_auto_join();
    }

    /// Host was clicked: leaves the lobby you joined, if you are in one. True when a leave
    /// was asked for (hosting then starts once the game is back at a menu).
    pub(super) fn leave_joined_lobby(&mut self) -> bool {
        // Your own lobby (hosted by hand) is never left by the joiner; Host then reports
        // that the game did not leave.
        if !matches!(self.game_list.place, Place::Lobby(_)) {
            return false;
        }
        match &self.game_list.joiner {
            Some(joiner) => {
                joiner.leave();
                self.log("Host · leaving the joined lobby first");
                true
            }
            None => false,
        }
    }

    /// Lobby chat typed in the launcher while in a joined lobby. True when it was sent.
    pub(super) fn joined_chat(&mut self, text: String) -> bool {
        match (&self.game_list.joiner, &self.game_list.joined_lobby) {
            (Some(joiner), Some(_)) => {
                joiner.chat(text);
                true
            }
            _ => false,
        }
    }

    /// Applies "W3 in background" to the hosting and joining workers (read every tick).
    pub(super) fn sync_background(&self) {
        ghost_reforged::background::RUN_IN_BACKGROUND.store(
            self.form.profile.run_in_background,
            std::sync::atomic::Ordering::SeqCst,
        );
    }

    /// Downloads a room's map picture once (https only).
    fn load_thumb(&mut self, id: u64, url: Option<String>) -> Task<Message> {
        let state = &mut self.game_list;
        let Some(url) = url else { return Task::none() };
        if state.thumbs.get(&id).is_some_and(Option::is_some) {
            return Task::none();
        }
        if state.thumbs.len() >= THUMB_CACHE {
            state.thumbs.clear();
        }
        state.thumbs.insert(id, None);
        Task::perform(
            on_thread(move || download(&url).and_then(|b| decode_picture(&b))),
            move |result| Message::GameListThumb(id, result),
        )
    }

    fn announce_rooms(&mut self, found: &[(ListedGame, String)]) {
        if found.is_empty() {
            return;
        }
        self.sound(super::sounds::Sound::RoomAlert);
        for (index, (game, key)) in found.iter().enumerate() {
            self.game_list.alerted.insert(game.id);
            let detail = room_detail(game);
            self.log_line(&format!("New room · {} · {detail} · matched \"{key}\"", display_name(game)), true);
            if index < MAX_TOASTS {
                super::tray::balloon(&format!("New room: {}", display_name(game)), &detail);
            }
        }
        if found.len() > MAX_TOASTS {
            super::tray::balloon(
                "More new rooms",
                &format!("{} more rooms match your alert keywords. Open Game list to see them.", found.len() - MAX_TOASTS),
            );
        }
    }
}

/// The room auto-join would join next, or None while it is off, hosting, or nothing
/// matches. The same pick [`App::maybe_auto_join`] makes, so the list can mark it.
fn auto_join_target(app: &App) -> Option<&ListedGame> {
    let state = &app.game_list;
    if !state.alerts.auto_join || app.worker.is_some() {
        return None;
    }
    let keys = keywords(&state.alerts.keywords);
    let own_name = app.own_name.clone().unwrap_or_default();
    pick_room(&state.games, &keys, &state.tried, &[own_name.as_str()])
}

/// How long ago the keywords were set: "just now", "12 min ago", "3 days ago".
fn keywords_age(set: Option<u64>, now: u64) -> Option<String> {
    let seconds = now.checked_sub(set?)?;
    Some(match seconds {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", seconds / 60),
        3600..7200 => "an hour ago".to_owned(),
        7200..86400 => format!("{} hours ago", seconds / 3600),
        86400..172800 => "yesterday".to_owned(),
        _ => format!("{} days ago", seconds / 86400),
    })
}

fn display_name(game: &ListedGame) -> String {
    if game.name.is_empty() { "(no name)".into() } else { game.name.clone() }
}

/// "Direct Strike 6.5.13f · 3/6 · EU · Bob#1"
fn room_detail(game: &ListedGame) -> String {
    let count = format!("{}/{}", game.players, game.max_players);
    [game.map.as_str(), count.as_str(), game.region.as_str(), game.host.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// "Direct Strike" from the selected map's file name (version dropped).
fn family_label(words: &[String]) -> String {
    if words.is_empty() {
        return "Your map".into();
    }
    words
        .iter()
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// How long ago a room was created, like wc3stats: "a few seconds ago", "7 min ago".
fn opened_ago(game: &ListedGame, now: u64) -> Option<String> {
    let seconds = match game.created {
        Some(created) if created <= now => now - created,
        _ => game.uptime?,
    };
    Some(match seconds {
        0..45 => "a few seconds ago".to_owned(),
        45..90 => "a minute ago".to_owned(),
        90..3600 => format!("{} min ago", (seconds + 30) / 60),
        3600..7200 => "an hour ago".to_owned(),
        7200..86400 => format!("{} hours ago", seconds / 3600),
        _ => format!("{} days ago", seconds / 86400),
    })
}

fn ago(at: Instant) -> String {
    let s = at.elapsed().as_secs();
    if s < 60 { format!("{s} s ago") } else { format!("{} min ago", s / 60) }
}

/// The map icon (from wc3stats, cached) or an empty square of the same size.
fn icon(state: &GameListState, size: f32) -> Element<'_, Message> {
    match &state.icon {
        Some(handle) => iced::widget::image(handle.clone()).width(size).height(size).into(),
        None => iced::widget::space().width(size).height(size).into(),
    }
}

/// A thin bar under the slot count: taken / total, like wc3stats.
fn fill_bar<'a>(taken: u32, total: u32) -> Element<'a, Message> {
    let total = total.max(1);
    let taken = taken.min(total);
    let part = |portion: u32, colour: iced::Color| -> Element<'a, Message> {
        container(iced::widget::space().height(3))
            .width(iced::Length::FillPortion(portion.max(1) as u16))
            .style(move |_| container::Style { background: Some(colour.into()), ..Default::default() })
            .into()
    };
    let mut bar = row![];
    if taken > 0 {
        bar = bar.push(part(taken, p::ACCENT));
    }
    if taken < total {
        bar = bar.push(part(total - taken, p::LINE));
    }
    bar.width(56).into()
}

/// One room: icon · slots + bar · name / map · host · created. Click for details.
#[allow(clippy::too_many_arguments)]
fn room_row<'a>(
    state: &'a GameListState,
    game: &'a ListedGame,
    now: u64,
    yours: bool,
    watched: bool,
    alike: bool,
    open: bool,
    target: bool,
) -> Element<'a, Message> {
    let name = if yours { format!("{} (yours)", display_name(game)) } else { display_name(game) };
    let colour = if yours || watched || alike { p::GOLD } else { p::TEXT };
    let slots = column![
        text(format!("{} / {}", game.players, game.max_players)).size(13).color(p::TEXT),
        fill_bar(game.players, game.max_players),
    ]
    .spacing(3)
    .width(60);
    let mut title = column![text(name).size(14).color(colour)];
    if !game.map.is_empty() {
        title = title.push(muted(&game.map).size(12));
    }
    let meta = [game.host.clone(), opened_ago(game, now).unwrap_or_default()]
        .into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    if !meta.is_empty() {
        title = title.push(muted(meta).size(12));
    }
    if target {
        title = title.push(text("▸ Auto-join will join this room next").size(12).color(p::ACCENT));
    }
    let content = row![
        icon(state, 22.0),
        slots,
        container(title).width(Fill),
        text(if open { "▴" } else { "▾" }).size(12).color(p::MUTED),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    button(content)
        .padding([4, 6])
        .width(Fill)
        .style(move |theme, status| {
            let mut style = p::inset(theme, status);
            if open || matches!(status, button::Status::Hovered) {
                style.background = Some(iced::Color { a: 0.06, ..p::GOLD }.into());
            }
            style
        })
        .on_press(Message::GameListToggle(game.id))
        .into()
}

/// One line about joining: what auto-join is waiting for, or how the last join went.
fn join_status(app: &App) -> String {
    let state = &app.game_list;
    if app.worker.is_some() {
        return if state.alerts.keywords.trim().is_empty() {
            String::new()
        } else {
            "Auto-join and Join are off while hosting.".into()
        };
    }
    if let Some((_, room, _)) = &state.attempt {
        return state.join_note.clone().unwrap_or_else(|| format!("Joining \"{room}\"…"));
    }
    let place = match &state.place {
        Place::Lobby(name) => Some(format!("In the lobby \"{name}\".")),
        Place::InGame => Some("In a match.".into()),
        _ => None,
    };
    if state.alerts.auto_join {
        if let Some(place) = place {
            return place;
        }
        let keys = keywords(&state.alerts.keywords);
        if keys.is_empty() {
            return "Auto-join: type keywords first.".into();
        }
        let age = keywords_age(state.alerts.keywords_set, unix_now())
            .map(|age| format!(" (set {age})"))
            .unwrap_or_default();
        let left = state
            .auto_since
            .map(|at| AUTO_JOIN_LIMIT.saturating_sub(at.elapsed()).as_secs().div_ceil(60))
            .map(|min| format!(" · turns off in {min} min"))
            .unwrap_or_default();
        let next = if state.next_auto.is_some_and(|at| Instant::now() < at) {
            " Waiting for the keywords to stop changing…".to_owned()
        } else {
            match auto_join_target(app) {
                Some(game) => format!(" Next: \"{}\" ({}/{}).", display_name(game), game.players, game.max_players),
                None => " No matching room with a free slot yet.".to_owned(),
            }
        };
        let game = if state.place == Place::NoGame { " Warcraft III will be started when a room is found." } else { "" };
        let last = state.join_note.as_deref().filter(|n| n.starts_with("Could not")).map(|n| format!(" Last: {n}")).unwrap_or_default();
        return format!(
            "Auto-join uses \"{}\"{age}{left}.{next}{game}{last}",
            keys.join(", ")
        );
    }
    place.or_else(|| state.join_note.clone()).unwrap_or_default()
}

/// "#FF0303" → colour.
fn hex_color(hex: &str) -> Option<iced::Color> {
    let value = u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()?;
    (hex.len() == 7).then(|| iced::Color::from_rgb8((value >> 16) as u8, (value >> 8) as u8, value as u8))
}

/// Opened room: picture (or icon), full names, slots and times.
/// Whether the Join button works for this room, or why not.
fn available_room(games: &[ListedGame], id: u64) -> Result<&ListedGame, &'static str> {
    let game = games.iter().find(|game| game.id == id)
        .ok_or("The room is no longer in the refreshed game list.")?;
    if game.max_players > 0 && game.players >= game.max_players {
        return Err("The room is full in the refreshed game list.");
    }
    Ok(game)
}

fn app_join_allowed(state: &GameListState, game: &ListedGame) -> Result<(), String> {
    if state.hosting {
        return Err("Stop hosting to join a room.".into());
    }
    if state.attempt.is_some() || state.pending_join.is_some() || state.recheck.is_some() {
        return Err("A join or room check is in progress.".into());
    }
    match &state.place {
        // Joining another room leaves the current one first.
        Place::Lobby(name) if name == &game.name => return Err("You are in this room.".into()),
        Place::InGame => return Err("You are in a match.".into()),
        _ => {}
    }
    if game.max_players > 0 && game.players >= game.max_players {
        return Err("The room is full.".into());
    }
    Ok(())
}

/// Keep each team together, even when the API interleaves its slots.
fn team_groups(slots: &[ghost_reforged::hosting::DetailSlot]) -> Vec<(&str, Vec<usize>)> {
    let mut teams: Vec<(&str, Vec<usize>)> = Vec::new();
    for (index, slot) in slots.iter().enumerate() {
        let team = slot.team.as_str();
        if let Some((_, indices)) = teams.iter_mut().find(|(label, _)| *label == team) {
            indices.push(index);
        } else {
            teams.push((team, vec![index]));
        }
    }
    teams
}

fn team_roster(detail: &GameDetail) -> Element<'_, Message> {
    let teams = team_groups(&detail.slots);
    let mut grid = column![iced::widget::rule::horizontal(1), text("Roster").size(13).color(p::GOLD)]
        .spacing(6)
        .width(Fill);
    for pair in teams.chunks(2) {
        let mut cards = row![].spacing(8).width(Fill).align_y(Alignment::Start);
        for (team, indices) in pair {
            let heading = if team.is_empty() { "Slots" } else { *team };
            let mut card = column![text(heading).size(12).color(p::GOLD)].spacing(3).width(Fill);
            for &index in indices {
                let slot = &detail.slots[index];
                let swatch: Element<'_, Message> = match slot.color.as_deref().and_then(hex_color) {
                    Some(colour) => container(iced::widget::space().width(10).height(10))
                        .style(move |_| container::Style { background: Some(colour.into()), ..Default::default() })
                        .into(),
                    None => iced::widget::space().width(10).height(10).into(),
                };
                let mut name = slot.label();
                if !slot.race.is_empty() && slot.status == "occupied" {
                    name = format!("{name} · {}", slot.race);
                }
                let shade = if slot.player.is_empty() && slot.computer.is_none() { p::MUTED } else { p::TEXT };
                card = card.push(row![
                    muted(format!("{}.", index + 1)).size(12).width(22),
                    swatch,
                    text(name).size(12).color(shade).width(Fill),
                ].spacing(6).align_y(Alignment::Center));
            }
            cards = cards.push(container(card).padding([5, 8]).width(Fill).style(p::panel));
        }
        if pair.len() == 1 && teams.len() > 1 {
            cards = cards.push(iced::widget::space().width(Fill));
        }
        grid = grid.push(cards);
    }
    if !detail.roster_seen_at.is_empty() {
        grid = grid.push(muted(format!("Roster seen {}", detail.roster_seen_at)).size(11));
    }
    grid.into()
}

fn room_details<'a>(state: &'a GameListState, game: &'a ListedGame, now: u64) -> Element<'a, Message> {
    let picture: Element<'_, Message> = match state.thumbs.get(&game.id) {
        Some(Some(handle)) => iced::widget::image(handle.clone()).width(72).height(72).into(),
        _ => icon(state, 48.0),
    };
    let open_slots = game.max_players.saturating_sub(game.players);
    let mut lines = column![
        text(if game.map.is_empty() { display_name(game) } else { game.map.clone() }).size(14).color(p::GOLD),
        muted(format!("Room: {}", display_name(game))).size(12),
        muted(format!(
            "Slots: {} of {} taken · {} open",
            game.players, game.max_players, open_slots
        ))
        .size(12),
    ]
    .spacing(3);
    let mut where_who = Vec::new();
    if !game.host.is_empty() {
        where_who.push(format!("Host: {}", game.host));
    }
    if !game.region.is_empty() {
        where_who.push(format!("Server: {}", game.region));
    }
    if game.official {
        where_who.push("Official game".into());
    }
    if !where_who.is_empty() {
        lines = lines.push(muted(where_who.join(" · ")).size(12));
    }
    if let Some(ago) = opened_ago(game, now) {
        lines = lines.push(muted(format!("Created {ago}")).size(12));
    }
    let mut roster = None;
    match state.details.get(&game.id).map(|(_, result)| result) {
        None | Some(None) => lines = lines.push(muted("Loading room details…").size(11)),
        Some(Some(Err(error))) => lines = lines.push(text(error).size(11).color(p::ERROR)),
        Some(Some(Ok(detail))) => {
            let mut host = Vec::new();
            if !detail.host.is_empty() && detail.host != game.host {
                host.push(format!("Host: {}", detail.host));
            }
            if !detail.clan.is_empty() {
                host.push(format!("Clan: {}", detail.clan));
            }
            if !host.is_empty() {
                lines = lines.push(muted(host.join(" · ")).size(12));
            }
            let mut map = Vec::new();
            if !detail.map_version.is_empty() {
                map.push(format!("Version {}", detail.map_version));
            }
            if !detail.map_folder.is_empty() {
                map.push(format!("Folder Maps/{}", detail.map_folder));
            }
            if !detail.checksum.is_empty() {
                map.push(format!("Checksum {}", detail.checksum));
            }
            if !map.is_empty() {
                lines = lines.push(muted(map.join(" · ")).size(12));
            }
            if !detail.created_at.is_empty() {
                let seen = if detail.last_seen_at.is_empty() {
                    String::new()
                } else {
                    format!(" · last seen {}", detail.last_seen_at)
                };
                lines = lines.push(muted(format!("Created {}{seen}", detail.created_at)).size(11));
            }
            if let (Some(taken), Some(total)) = (detail.players, detail.max_players) {
                let region = if detail.region.is_empty() { String::new() } else { format!(" · {}", detail.region) };
                lines = lines.push(muted(format!("Now: {taken} of {total} taken{region}")).size(12));
            }
            // wc3stats only has a roster for rooms it has read (rosterObservedAt set);
            // most rooms have none, and then nothing is shown.
            if !detail.slots.is_empty() {
                roster = Some(team_roster(detail));
            }
        }
    }
    let joinable = app_join_allowed(state, game);
    // In another room already: the join leaves it first.
    let caption = if matches!(state.place, Place::Lobby(_)) { "Leave & join" } else { "Join" };
    lines = lines.push(
        row![
            super::widgets::action(caption, Message::GameListJoin(game.id), joinable.is_ok()),
            muted(joinable.err().unwrap_or_default()).size(11),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    );
    let mut content = column![row![picture, lines].spacing(12).align_y(Alignment::Start)]
        .spacing(10)
        .width(Fill);
    if let Some(roster) = roster {
        content = content.push(roster);
    }
    container(content)
        .padding(iced::Padding { top: 4.0, right: 8.0, bottom: 8.0, left: 36.0 })
        .width(Fill)
        .into()
}

pub fn view(app: &App) -> Element<'_, Message> {
    let state = &app.game_list;
    let family = app
        .form
        .profile
        .map
        .as_deref()
        .map(|path| map_family(&path.to_string_lossy()))
        .unwrap_or_default();
    let label = family_label(&family);
    let show_all = state.show_all || family.is_empty();
    let matching: Vec<&ListedGame> = state.games.iter().filter(|g| similar(g, &family)).collect();
    let players: u32 = matching.iter().map(|g| g.players).sum();
    let summary = match (state.received, family.is_empty()) {
        (None, _) => "Custom games".to_owned(),
        (Some(_), true) => format!("{} games listed", state.games.len()),
        (Some(_), false) => format!(
            "{label}: {} {} · {players} {} · {} listed",
            matching.len(),
            if matching.len() == 1 { "room" } else { "rooms" },
            if players == 1 { "player" } else { "players" },
            state.games.len()
        ),
    };
    let can_refresh = !state.fetching;
    let mut header = row![text(summary).size(14).color(p::GOLD).width(Fill)]
        .spacing(10)
        .align_y(Alignment::Center);
    if !family.is_empty() {
        header = header.push(
            toggler(state.show_all)
                .label("Show all")
                .size(18)
                .text_size(13)
                .on_toggle(Message::GameListAll),
        );
    }
    header = header.push(effects::hover(
        button(text("Refresh").size(14).color(p::GOLD))
            .padding([0, 4])
            .style(p::inset)
            .on_press_maybe(can_refresh.then_some(Message::GameListRefresh)),
        can_refresh,
    ));
    let status = match (&state.error, state.received) {
        (Some(error), Some(at)) => format!("{error} Showing the list from {}.", ago(at)),
        (Some(error), None) => error.clone(),
        (None, _) if state.fetching && state.received.is_none() => "Loading from wc3stats.com…".to_owned(),
        (None, Some(at)) => format!("wc3stats.com · updated {} · refreshes every {} s here", ago(at), TAB_REFRESH.as_secs()),
        (None, None) => String::new(),
    };

    // Room alerts.
    let keys = state.alert_keys();
    let input = text_input("Alert keywords, comma separated, e.g. ds, direct strike", &state.alerts.keywords)
        .on_input(Message::AlertKeywords)
        .padding([5, 10])
        .size(13)
        .style(p::input);
    let alert_note = if let Some(error) = &state.alert_error {
        error.clone()
    } else if !state.alerts.enabled {
        "Room alerts are off.".to_owned()
    } else if keys.is_empty() {
        "Type keywords to be told about new rooms.".to_owned()
    } else {
        format!(
            "Notifies you about new rooms only (not ones already open) · checks every {} s, even with W3 closed",
            ALERT_REFRESH.as_secs()
        )
    };
    let hosting = app.worker.is_some();
    let auto = toggler(state.alerts.auto_join && !hosting)
        .label("Auto-join")
        .size(18)
        .text_size(13);
    // Off and locked while hosting: the hosting bot owns the game then.
    let auto = if hosting { auto } else { auto.on_toggle(Message::AutoJoin) };
    let join_line = join_status(app);
    let mut alerts = column![
        row![
            toggler(state.alerts.enabled)
                .label("Room alerts")
                .size(18)
                .text_size(13)
                .on_toggle(Message::RoomAlerts),
            auto,
            effects::skin(input, Frame::Input),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
        muted(alert_note).size(12),
        muted("Keywords match the room name, map or host. Limit one with host:, room: or map: (e.g. host:MaulBot, map:direct strike).").size(11),
    ]
    .spacing(4);
    if !join_line.is_empty() {
        alerts = alerts.push(text(join_line).size(12).color(if state.attempt.is_some() { p::GOLD } else { p::MUTED }));
    }

    let own = app.lobby.as_ref().map(|lobby| lobby.name.as_str());
    let terms = keywords(&state.search);
    let mut shown: Vec<(&ListedGame, bool)> = if show_all {
        state.games.iter().map(|g| (g, similar(g, &family))).collect()
    } else {
        matching.iter().map(|g| (*g, true)).collect()
    };
    let before_search = shown.len();
    shown.retain(|(game, _)| search_match(game, &terms));
    let target = auto_join_target(app).map(|game| game.id);
    // Your map's rooms first, then fuller rooms first.
    sort_rooms(&mut shown, state.sort);
    shown.truncate(300);
    let shown_count = shown.len();
    let mut list = column![].spacing(6);
    if state.received.is_some() && shown.is_empty() {
        let note = if !terms.is_empty() && before_search > 0 {
            if show_all {
                format!("No rooms match \"{}\".", state.search.trim())
            } else {
                format!("No {label} rooms match \"{}\". Turn on Show all to search every game.", state.search.trim())
            }
        } else if show_all {
            "No games listed right now.".to_owned()
        } else {
            format!("No {label} rooms listed right now. Turn on Show all to see every game.")
        };
        list = list.push(muted(note));
    }
    let now = unix_now();
    for (game, alike) in shown {
        let yours = own.is_some_and(|name| name == game.name);
        let watched = state.alerted.contains(&game.id) || keyword_match(game, &keys).is_some();
        let open = state.expanded == Some(game.id);
        let next = target == Some(game.id);
        list = list.push(room_row(state, game, now, yours, watched, alike && show_all && !family.is_empty(), open, next));
        if open {
            list = list.push(room_details(state, game, now));
        }
    }
    let sort_button = |label: &'static str, sort| {
        let active = state.sort == sort;
        button(text(label).size(13).color(if active { p::GOLD } else { p::MUTED }))
            .padding([3, 8])
            .style(p::inset)
            .on_press_maybe((!active).then_some(Message::GameListSort(sort)))
    };
    let sorting = row![
        muted("Sort:").size(13),
        sort_button("Map first", RoomSort::MapFirst),
        sort_button("Room name A–Z", RoomSort::Name),
        sort_button("Most players", RoomSort::Players),
    ].spacing(6).align_y(Alignment::Center);

    // Search: narrows the list only. Auto-join never reads it; "Use as keywords" is the
    // one deliberate way to turn a search into alert/auto-join keywords.
    let search_input = text_input("Search rooms: name, map or host (host:, room:, map: work too)", &state.search)
        .on_input(Message::GameListSearch)
        .padding([5, 10])
        .size(13)
        .style(p::input);
    let can_copy = !terms.is_empty() && state.search.trim() != state.alerts.keywords.trim();
    let mut search = row![effects::skin(search_input, Frame::Input)].spacing(8).align_y(Alignment::Center);
    if !state.search.is_empty() {
        search = search.push(
            button(text("×").size(13).color(p::MUTED))
                .padding([3, 8])
                .style(p::inset)
                .on_press(Message::GameListSearch(String::new())),
        );
    }
    search = search.push(super::widgets::action("Use as keywords", Message::SearchToKeywords, can_copy));
    let mut search_block = column![search].spacing(2);
    if !terms.is_empty() {
        search_block = search_block.push(
            muted(format!(
                "Showing {} of {} · the search only filters this list; alerts and auto-join use the keywords above",
                shown_count, before_search
            ))
            .size(11),
        );
    }

    column![
        header,
        muted(status).size(12),
        alerts,
        search_block,
        sorting,
        scrollable(container(list).padding(iced::Padding { right: 10.0, ..Default::default() }).width(Fill))
            .style(p::scrollbar)
            .height(Fill),
    ]
    .spacing(6)
    .height(Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_room_sort_ignores_map_priority() {
        let a = room(1, "alpha", None);
        let mut b = room(2, "Bravo", None);
        b.players = 5;
        let mut shown = [(&b, false), (&a, true)];
        sort_rooms(&mut shown, RoomSort::Name);
        assert_eq!(shown[0].0.id, 1);
        sort_rooms(&mut shown, RoomSort::Players);
        assert_eq!(shown[0].0.id, 2);
        sort_rooms(&mut shown, RoomSort::MapFirst);
        assert_eq!(shown[0].0.id, 1);
    }

    fn room(id: u64, name: &str, uptime: Option<u64>) -> ListedGame {
        ListedGame {
            id,
            name: name.into(),
            map: "Direct Strike 6.5.13f".into(),
            host: "Bob#1".into(),
            region: "EU".into(),
            players: 2,
            max_players: 6,
            uptime,
            created: None,
            thumbnail: None,
            official: false,
        }
    }

    #[test]
    fn auto_join_picks_the_fullest_open_untried_matching_room() {
        let keys = keywords("direct strike, host:maulbot");
        let mut a = room(1, "ds a", Some(300));
        a.players = 3;
        let mut full = room(2, "ds full", Some(10));
        full.players = 6;
        let mut b = room(3, "ds b", Some(60));
        b.players = 3;
        let mut other = room(4, "Legion", Some(5));
        other.map = "Legion TD".into();
        other.players = 5;
        let games = vec![a, full, b, other];
        let none = HashSet::new();
        // Full room skipped; a and b tie on players, the newer (b) wins; Legion does not match.
        assert_eq!(pick_room(&games, &keys, &none, &[]).unwrap().id, 3);
        let tried = HashSet::from([3]);
        assert_eq!(pick_room(&games, &keys, &tried, &[]).unwrap().id, 1);
        assert_eq!(pick_room(&games, &keys, &HashSet::from([1, 3]), &[]), None);
        assert!(pick_room(&games, &keys, &none, &["ds b"]).is_some_and(|g| g.id == 1), "own room skipped");
        assert!(pick_room(&games, &[], &none, &[]).is_none());
        let mut bot = room(9, "Maul #13", Some(5));
        bot.map = "Warcraft Maul".into();
        bot.host = "MaulBot#2824".into();
        assert_eq!(pick_room(&[bot], &keys, &none, &[]).unwrap().id, 9, "host: prefix");
    }

    #[test]
    fn join_button_explains_why_it_is_off() {
        let mut state = GameListState::default();
        let open = room(1, "ds a", Some(5));
        assert!(app_join_allowed(&state, &open).is_ok());
        // From another lobby the join leaves it first; the same room is refused.
        state.place = Place::Lobby("Other".into());
        assert!(app_join_allowed(&state, &open).is_ok());
        state.place = Place::Lobby("ds a".into());
        assert!(app_join_allowed(&state, &open).unwrap_err().contains("this room"));
        state.place = Place::Menu;
        state.hosting = true;
        assert!(app_join_allowed(&state, &open).unwrap_err().contains("hosting"));
        state.hosting = false;
        let mut full = open.clone();
        full.players = 6;
        assert!(app_join_allowed(&state, &full).unwrap_err().contains("full"));
        state.attempt = Some((1, "ds a".into(), false));
        assert!(app_join_allowed(&state, &open).is_err());
    }

    #[test]
    fn old_alert_files_load_with_auto_join_off() {
        let old: AlertSettings = serde_json::from_str(r#"{"enabled":true,"keywords":"ds"}"#).unwrap();
        assert!(old.enabled && !old.auto_join);
    }

    #[test]
    fn join_idle_needs_no_join_in_progress_and_no_auto_join() {
        let mut state = GameListState::default();
        assert!(state.join_idle());
        state.attempt = Some((1, "Room".into(), false));
        assert!(!state.join_idle(), "a join is running");
        state.attempt = None;
        state.pending_join = Some((2, "Room".into()));
        assert!(!state.join_idle(), "a Join click is waiting for the list");
        state.pending_join = None;
        state.recheck = Some((3, "Room".into(), "x".into()));
        assert!(!state.join_idle(), "a failed join is being rechecked");
        state.recheck = None;
        state.alerts.auto_join = true;
        assert!(!state.join_idle(), "auto-join is looking for a room");
        state.alerts.auto_join = false;
        assert!(state.join_idle());
    }

    #[test]
    fn auto_join_is_never_restored_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = GameListState::load(dir.path());
        state.alerts = AlertSettings {
            enabled: true,
            keywords: "ds".into(),
            auto_join: true,
            keywords_set: Some(1_796_000_000),
        };
        state.save(dir.path());
        let loaded = GameListState::load(dir.path());
        assert!(!loaded.alerts.auto_join, "auto-join must be turned on again on purpose");
        assert_eq!(loaded.alerts.keywords, "ds");
        assert_eq!(loaded.alerts.keywords_set, Some(1_796_000_000));
        assert!(loaded.search.is_empty(), "the search box is never saved");
    }

    #[test]
    fn keyword_age_reads_naturally() {
        let set = 1_796_000_000;
        assert_eq!(keywords_age(Some(set), set + 5).unwrap(), "just now");
        assert_eq!(keywords_age(Some(set), set + 12 * 60).unwrap(), "12 min ago");
        assert_eq!(keywords_age(Some(set), set + 5 * 3600).unwrap(), "5 hours ago");
        assert_eq!(keywords_age(Some(set), set + 30 * 3600).unwrap(), "yesterday");
        assert_eq!(keywords_age(Some(set), set + 3 * 86400).unwrap(), "3 days ago");
        assert!(keywords_age(None, set).is_none(), "older files have no time");
        assert!(keywords_age(Some(set), set - 10).is_none(), "clock went back");
    }

    #[test]
    fn created_reads_like_wc3stats() {
        let mut eight = room(46700199, "EIGHT SPIRES PVP TD", Some(463));
        eight.created = Some(1_796_328_562);
        assert_eq!(opened_ago(&eight, 1_796_328_562 + 20).unwrap(), "a few seconds ago");
        assert_eq!(opened_ago(&eight, 1_796_328_562 + 60).unwrap(), "a minute ago");
        assert_eq!(opened_ago(&eight, 1_796_328_562 + 463).unwrap(), "8 min ago");
        assert_eq!(opened_ago(&eight, 1_796_328_562 + 3 * 3600).unwrap(), "3 hours ago");
        // A clock behind the server's: use the reported uptime instead.
        assert_eq!(opened_ago(&eight, 1).unwrap(), "8 min ago");
        eight.created = None;
        eight.uptime = None;
        assert!(opened_ago(&eight, 1).is_none());
    }

    #[test]
    fn a_damaged_picture_is_refused() {
        assert!(decode_picture(b"not a png").is_err());
        let mut png = Vec::new();
        ::image::RgbaImage::new(2, 2)
            .write_to(&mut std::io::Cursor::new(&mut png), ::image::ImageFormat::Png)
            .unwrap();
        let p = decode_picture(&png).unwrap();
        assert_eq!((p.width, p.height, p.pixels.len()), (2, 2, 16));
    }

    #[test]
    fn slot_colours_come_from_hex() {
        assert_eq!(hex_color("#FF0303"), Some(iced::Color::from_rgb8(255, 3, 3)));
        assert_eq!(hex_color("FF0303"), None);
        assert_eq!(hex_color("#FFF"), None);
    }

    #[test]
    fn family_label_is_title_case_without_version() {
        assert_eq!(family_label(&map_family("Direct Strike 6.5.13f.w3x")), "Direct Strike");
        assert_eq!(family_label(&[]), "Your map");
    }

    #[test]
    fn rooms_already_listed_are_never_announced() {
        let keys = keywords("direct strike");
        let mut watch = RoomWatch::default();
        let first = vec![room(1, "ds a", Some(5)), room(2, "ds b", Some(5))];
        assert!(watch.update(&first, &keys, &[]).is_empty(), "first list is only remembered");
        let second = vec![room(1, "ds a", Some(35)), room(2, "ds b", Some(35)), room(3, "ds c", Some(10))];
        let found = watch.update(&second, &keys, &[]);
        assert_eq!(found.iter().map(|(g, _)| g.id).collect::<Vec<_>>(), [3]);
        assert!(watch.update(&second, &keys, &[]).is_empty(), "announced once");
        // A room that disappears for one fetch and comes back is not new.
        watch.update(&first, &keys, &[]);
        assert!(watch.update(&second, &keys, &[]).is_empty());
    }

    #[test]
    fn old_rooms_own_rooms_and_non_matching_rooms_are_skipped() {
        let keys = keywords("direct strike");
        let mut watch = RoomWatch::default();
        watch.update(&[], &keys, &[]);
        let mut other = room(4, "Legion", Some(5));
        other.map = "Legion TD".into();
        let games = vec![
            room(1, "after sleep", Some(NEW_ROOM_SECONDS + 1)),
            room(2, "DS #7", Some(5)),
            other,
            room(5, "no uptime", None),
        ];
        let found = watch.update(&games, &keys, &["DS #7"]);
        assert_eq!(found.iter().map(|(g, _)| g.id).collect::<Vec<_>>(), [5]);
        assert_eq!(found[0].1, "direct strike");
        // Alerts off (no keys): rooms are still remembered, nothing announced.
        let mut quiet = RoomWatch::default();
        quiet.update(&[], &[], &[]);
        assert!(quiet.update(&games, &[], &[]).is_empty());
        assert!(quiet.update(&games, &keys, &[]).is_empty(), "remembered while off");
    }

    #[test]
    fn refreshed_list_checks_room_id_and_capacity() {
        let mut game = room(7, "Public room", Some(10));
        assert!(available_room(std::slice::from_ref(&game), 7).is_ok());
        assert!(available_room(std::slice::from_ref(&game), 8).unwrap_err().contains("no longer"));
        game.players = game.max_players;
        assert!(available_room(std::slice::from_ref(&game), 7).unwrap_err().contains("full"));
    }

    #[test]
    fn fetch_schedule_follows_the_tab_alerts_and_errors() {
        let mut state = GameListState::default();
        assert!(!state.due(false), "nothing to do");
        assert!(state.due(true));
        state.alerts = AlertSettings { enabled: true, keywords: " , ".into(), ..Default::default() };
        assert!(!state.due(false), "blank keywords");
        state.alerts.keywords = "ds".into();
        assert!(state.due(false));
        state.requested = Some(Instant::now());
        assert!(!state.due(true));
        state.requested = Some(Instant::now() - TAB_REFRESH);
        assert!(state.due(true) && !state.due(false));
        state.error = Some("down".into());
        assert!(!state.due(true), "backs off after an error");
        state.fetching = true;
        state.requested = None;
        assert!(!state.due(true));
    }

    #[test]
    fn alert_settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = GameListState::load(dir.path());
        assert_eq!(state.alerts, AlertSettings::default());
        state.alerts = AlertSettings { enabled: true, keywords: "ds, direct strike".into(), ..Default::default() };
        state.save(dir.path());
        assert!(state.alert_error.is_none());
        assert_eq!(GameListState::load(dir.path()).alerts, state.alerts);
        std::fs::write(dir.path().join(SETTINGS_FILE), b"garbage").unwrap();
        assert_eq!(GameListState::load(dir.path()).alerts, AlertSettings::default());
    }
}
