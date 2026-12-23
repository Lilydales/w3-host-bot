use super::{
    preview::Preview,
    process::{self, GameState},
    profile::{GameSpeed, Profile, Profiles},
    storage::Store,
};
use ghost_reforged::hosting::{Control, Snapshot, Worker};
use iced::{Subscription, Task};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Hosting,
    Profiles,
    Activity,
    History,
    Options,
}

#[derive(Debug, Clone, Copy)]
pub enum Field {
    Title,
    Pattern,
    Number,
    Players,
    RehostDelay,
    EmptyRefresh,
    ListRefresh,
    Welcome,
    DsPatch,
    DsLevel,
    DsMatches,
}

#[derive(Debug, Clone)]
pub enum Message {
    PickDsMapFolder,
    DsMapFolderPicked(Result<Option<PathBuf>, String>),
    CheckDsMap,
    AutoCheckDsMap,
    DsMapChecked(Result<super::ds_maps::CheckResult, String>),
    DismissDsMapNotice,
    OpenDsMapNotes,
    /// Download (if needed) and make the W3C-mode copy of Direct Strike.
    PrepareW3cCopy,
    W3cCopyReady(Result<PathBuf, String>),
    UseW3cCopy,
    KeepSixPlayers(bool),
    History(super::history_view::HistoryAction),
    UpdateChecked(Result<Option<super::updates::Release>, String>),
    /// Periodic update check (every minute).
    CheckUpdates,
    InstallUpdate,
    DismissUpdate,
    UpdateDownloaded(Result<super::updates::Download, String>),
    Tray(super::tray::Event),
    QuitRequested(iced::window::Id),
    Window(WindowAction),
    PollBackdrop,
    WindowFocus(bool),
    Animate(Instant),
    Menu(super::motion::Menu),
    DismissMenus,
    Page(Page),
    Edit(Field, String),
    Command(ghost_reforged::commands::ChatCommand, bool),
    Welcome(bool),
    /// Direct Strike: also send the "Name - Lv. X" line.
    WelcomeLevelLine(bool),
    /// Welcome only on Direct Strike maps.
    WelcomeDsOnly(bool),
    Rehost(bool),
    StopAfterMatch(bool),
    Private(bool),
    PlayerHost(bool),
    ObserverSlots(u8),
    AutoQuit(bool),
    AutoQuitDelay(u64),
    FocusOnStart(bool),
    Speed(GameSpeed),
    RequireFull(bool),
    MapName,
    OpenPreview,
    ClosePreview,
    Host,
    Stop,
    Start,
    Slot(ghost_reforged::hosting::SlotRequest),
    Kick(ghost_reforged::hosting::KickRequest),
    /// Opens the inline ban confirmation; nothing is banned yet.
    Ban(ghost_reforged::hosting::KickRequest),
    BanReason(String),
    ConfirmBan,
    CancelBan,
    /// Options page: BattleTag typed into the manual ban box.
    BanFormTag(String),
    BanFormReason(String),
    BanFormSubmit,
    /// Ban a player from the last started game.
    BanLastPlayer(String),
    /// Ban a player of an early-ended match with the "Left the game early" reason.
    BanEarlyLeaver(String),
    /// Ban list: filter text.
    BanSearch(String),
    /// Options: which section is shown.
    OptionsTab(super::options_view::OptionsTab),
    /// Welcome message editor (parts with colours).
    WelcomeEdit(super::color_edit::WelcomeEdit),
    /// Game name: colour parts and counter digits.
    NameEdit(super::name_edit::NameEdit),
    /// Colour of your own lobby chat lines.
    ChatColor(ghost_reforged::colors::ChatColor),
    /// Ban list: first click arms, a second click within 5 s unbans.
    Unban(String),
    /// Show or hide the host settings on the Hosting page.
    ToggleHostSettings,
    /// Show every recent kick instead of the latest three.
    ToggleKicks,
    /// Show or hide the Game View panel under the lobby.
    TogglePreview,
    /// Choose the Warcraft III replay folder.
    PickReplayFolder,
    ReplayFolderPicked(Result<Option<PathBuf>, String>),
    /// Forget the chosen replay folder and find it automatically.
    AutoReplayFolder,
    /// Last game card: read the last match's replay once more.
    ReadReplayAgain,
    /// Choose the replay file for the last match / chosen / ignore that match's replay.
    PickReplayFile,
    ReplayFilePicked(Result<Option<PathBuf>, String>),
    IgnoreReplay,
    /// History: import missed matches from a folder of replays.
    ImportReplays,
    ImportFolderPicked(Result<Option<PathBuf>, String>),
    ImportScanned(Result<Vec<super::replay_import::Scanned>, String>),
    /// Replays found for matches whose replay was never read.
    CatchUpScanned(Result<Vec<super::replay_import::Scanned>, String>),
    EarlyLeaveRule(super::profile::EarlyLeaveRule),
    EarlyLeaveMinutes(u32),
    EndBufferMinutes(u32),
    PollHost,
    CloseRequested(iced::window::Id),
    Browse,
    Picked(Result<Option<PathBuf>, String>),
    Save,
    SelectProfile(usize),
    NewProfile,
    PollProcess,
    ProcessObserved(process::Observation),
    /// Battle.net running / signed-in state, polled with the game process.
    BattleNetObserved(ghost_reforged::battlenet::State),
    /// Bring up (or start) the Battle.net app so the user can sign in.
    OpenBattleNet,
    /// Leave the running match and host the next lobby (click twice to confirm).
    LeaveGame,
    /// Close Warcraft III (stops hosting first; click twice during a match).
    ExitGame,
    GameExited(Result<String, String>),
    /// Status bar: Stop Hosting also closes Warcraft III.
    ExitOnStop(bool),
    /// Options: bring the launcher back after Battle.net starts the game.
    RefocusAfterLaunch(bool),
    /// Player mode, Direct Strike: where the host sits in each lobby.
    Seat(ghost_reforged::config::Seat),
    /// Left column: Recent activity, Lobby chat or Game list.
    SideTab(SideTab),
    GameListTab(bool),
    GameListRefresh,
    GameListSort(super::game_list_view::RoomSort),
    /// Game list: show every game, not only rooms for the selected map.
    GameListAll(bool),
    GameListFetched(Result<Vec<ghost_reforged::hosting::ListedGame>, String>),
    /// Room alerts on/off, and the keywords as typed.
    RoomAlerts(bool),
    AlertKeywords(String),
    /// Game list search box (this session only; never used by alerts or auto-join).
    GameListSearch(String),
    /// Copy the search box into the alert keywords (which auto-join uses).
    SearchToKeywords,
    /// Game list: open or close a room's details.
    GameListToggle(u64),
    GameListIcon(Result<super::game_list_view::Picture, String>),
    GameListThumb(u64, Result<super::game_list_view::Picture, String>),
    GameListDetail(u64, Result<ghost_reforged::hosting::GameDetail, String>),
    /// Join the first room matching the keywords while not in a lobby or match.
    AutoJoin(bool),
    /// Join this room (wc3stats id) now.
    GameListJoin(u64),
    ChatInput(String),
    ChatSend,
    /// Chat tab: fold or unfold one lobby's section.
    ChatSection(u64),
    /// Chat tab: click an automatic line (welcome, kick notice…) to read it for a moment.
    ChatReveal(u64),
    /// Last game tab: fold or unfold the latest match.
    LastGameFold,
    /// Last game tab: fold or unfold an earlier match of today.
    EarlierGame(u64),
    PlaySounds(bool),
    /// Play as host and joining: keep Warcraft III hidden until a match starts.
    RunInBackground(bool),
    /// Options: close an idle Warcraft III after joining a room (popup with a countdown).
    IdleExitSetting(bool),
    /// The idle popup: keep Warcraft III open / close it now.
    IdleExitKeep,
    IdleExitNow,
    /// Options: upload match replays to wc3stats.com.
    UploadWc3stats(bool),
    DailyMatchNumbers(bool),
    /// Close dialog (X button): minimise to tray, quit, or cancel.
    CloseToTray,
    CloseQuit,
    CloseCancel,
    CloseRemember(bool),
    /// Options: forget the remembered close choice and ask again.
    CloseAskAgain,
    OpenSoundsFolder,
    ClearLog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SideTab {
    #[default]
    Activity,
    Chat,
    LastGame,
}

/// A match played earlier today, kept (in memory) for the Last game tab.
#[derive(Debug, Clone)]
pub struct EarlierGame {
    pub id: u64,
    pub game: super::ban_list::LastGame,
    /// Local start time "HH:MM:SS" and date "YYYY-MM-DD".
    pub started: String,
    pub day: String,
    pub open: bool,
}

/// Earlier matches kept for the Last game tab.
pub const EARLIER_GAMES: usize = 20;

#[derive(Debug, Clone, Copy)]
pub enum WindowAction {
    Drag,
    Minimize,
    Maximize,
    Close,
}

pub struct Form {
    pub profile: Profile,
    pub number: String,
    pub players: String,
    pub rehost_delay: String,
    pub empty_refresh: String,
    pub list_refresh: String,
    pub min_ds_level: String,
    pub min_ds_matches: String,
}

impl Form {
    pub fn from(mut profile: Profile) -> Self {
        // A counter already past its digits (e.g. 123 from before 0.57 with 2 digits)
        // starts again at 1.
        if profile.next_number > profile.max_number() {
            profile.next_number = 1;
        }
        Self {
            number: profile.next_number.to_string(),
            players: profile.players.to_string(),
            rehost_delay: profile.rehost_delay_seconds.to_string(),
            empty_refresh: profile.empty_rehost_seconds.to_string(),
            list_refresh: profile.list_refresh_seconds.to_string(),
            min_ds_level: profile.min_ds_level.to_string(),
            min_ds_matches: profile.min_ds_matches.to_string(),
            profile,
        }
    }

    pub fn read(&self) -> Result<Profile, String> {
        let mut p = self.profile.clone();
        p.next_number = self
            .number
            .parse()
            .map_err(|_| "Next number must be a positive integer.")?;
        if !p.require_full {
            p.players = self
                .players
                .parse()
                .map_err(|_| "Minimum players must be a whole number.")?;
        }
        p.rehost_delay_seconds = self
            .rehost_delay
            .parse()
            .map_err(|_| "Rehost delay must be a whole number.")?;
        p.empty_rehost_seconds = self
            .empty_refresh
            .parse()
            .map_err(|_| "Empty lobby refresh must be a whole number.")?;
        p.list_refresh_seconds = self
            .list_refresh
            .trim()
            .parse()
            .map_err(|_| "List refresh must be a whole number (0 = off).")?;
        p.min_ds_level = self
            .min_ds_level
            .trim()
            .parse()
            .map_err(|_| "Minimum Direct Strike level must be a whole number (0 = off).")?;
        p.min_ds_matches = self
            .min_ds_matches
            .trim()
            .parse()
            .map_err(|_| "Minimum Direct Strike matches must be a whole number (0 = off).")?;
        p.auto_start = true;
        p.validate()?;
        Ok(p)
    }
}

/// One removed player, shown under "Recent kicks" on the Hosting page.
pub struct KickEntry {
    pub time: String,
    pub name: String,
    pub reason: String,
}

pub struct LogEntry {
    pub time: String,
    pub message: String,
    pub highlight: bool,
}

pub struct App {
    pub updates: super::updates::State,
    pub(super) data_directory: PathBuf,
    pub(super) last_reserved: Option<u32>,
    pub(super) hosting_requested: bool,
    pub(super) audio: ghost_reforged::background::Silence,
    pub hidden: bool,
    pub tray_available: bool,
    pub backdrop: super::backdrop::Backdrop,
    pub focused: bool,
    pub motion: super::motion::Motion,
    pub page: Page,
    pub form: Form,
    pub profiles: Profiles,
    pub notice: String,
    pub notice_error: bool,
    pub logs: VecDeque<LogEntry>,
    pub preview: Preview,
    pub picking: bool,
    pub store: Option<Store>,
    pub game: GameState,
    /// Last known Battle.net state; `None` until the first check.
    pub battlenet: Option<ghost_reforged::battlenet::State>,
    pub worker: Option<Worker>,
    pub lobby: Option<Snapshot>,
    /// Direct Strike lookups for players in the current lobby (`None` = not on W3Champions).
    pub ds_stats: std::collections::HashMap<String, Option<ghost_reforged::ds_report::DsStats>>,
    /// Players whose ds-report lookup failed; shown as "Lookup failed", not "Checking…".
    pub ds_failed: std::collections::HashSet<String>,
    /// The player a Ban click is waiting to confirm, with the reason typed so far.
    pub ban_prompt: Option<(ghost_reforged::hosting::KickRequest, String)>,
    /// Manual ban box on the Options page.
    pub ban_form_tag: String,
    pub ban_form_reason: String,
    /// Ban list shown on Options (newest first), its filter, and an armed Unban.
    pub(super) ban_entries: Vec<ghost_reforged::bans::BanEntry>,
    pub(super) ban_search: String,
    pub(super) options_tab: super::options_view::OptionsTab,
    /// Welcome editor parts, and the message they were made from.
    pub(super) welcome_parts: Vec<super::color_edit::Part>,
    pub(super) welcome_parts_for: String,
    pub(super) name_parts: Vec<super::name_edit::NamePart>,
    pub(super) name_parts_for: String,
    pub(super) name_editor_open: bool,
    pub(super) unban_armed: Option<(String, Instant)>,
    /// Guests of the latest lobby snapshot, kept so a started game can be remembered.
    pub(super) last_roster: (String, Vec<String>),
    /// Players of the most recently started game.
    pub last_game: Option<super::ban_list::LastGame>,
    /// Names banned from this launcher session (lowercase), to disable repeat buttons.
    pub(super) recent_bans: std::collections::HashSet<String>,
    pub(super) ban_file: PathBuf,
    /// Newest first, at most 8, kept for the launcher session.
    pub recent_kicks: VecDeque<KickEntry>,
    /// A game started from our lobby is being played (cleared by the next lobby).
    pub in_game: bool,
    /// Host settings section on the Hosting page is expanded. Collapses when hosting
    /// starts and opens again when it stops, so the live lists get the space.
    pub settings_open: bool,
    /// Recent kicks list shows all entries instead of the latest three.
    pub kicks_expanded: bool,
    /// Game View panel under the lobby. Off by default so the lobby gets the full height.
    pub show_preview: bool,
    /// When the current match started, to tell an early end from a full game.
    pub(super) game_started_at: Option<Instant>,
    /// The host's own BattleTag in player mode, shown first in the player lists.
    pub own_name: Option<String>,
    /// Wall-clock start of the current match, to tell its replay from an older one.
    pub(super) game_started_wall: Option<std::time::SystemTime>,
    /// Chosen replay folder; `None` finds it automatically.
    pub replay_folder: Option<PathBuf>,
    /// The last match's replay could not be found; the Hosting page asks for the folder.
    pub replay_missing: bool,
    /// Start time of the match whose replay is being read.
    pub(super) replay_since: Option<std::time::SystemTime>,
    /// A failed replay read to try again when the next lobby is created: (start, match).
    pub(super) replay_retry: Option<(Option<std::time::SystemTime>, Option<i64>)>,
    /// The current match's replay has already been retried once.
    pub(super) replay_retried: bool,
    /// What the replay worker is waiting for, shown on the Last game card.
    /// Picture stored in the selected map, shown in the Lobby panel.
    pub(super) map_preview: super::map_preview::MapPreview,
    pub(super) replay_progress: Option<super::replays::Progress>,
    pub(super) replay_job: Option<
        std::sync::mpsc::Receiver<Result<(ghost_reforged::replay::Summary, String), super::replays::ReplayError>>,
    >,
    /// Replay status for the Last game card: (text, is an error).
    pub(super) replay_status: Option<(String, bool)>,
    /// The last match whose replay was read or tried, for "Read again".
    pub(super) replay_last: Option<(Option<std::time::SystemTime>, Option<i64>)>,
    /// The replay found was another map; the user chooses a file or ignores it.
    pub(super) replay_wrong_map: bool,
    pub hosting_status: String,
    pub(super) closing: Option<iced::window::Id>,
    probing: bool,
    pub(super) settings_due: Option<Instant>,
    pub(super) started: Instant,
    /// First click on Leave game / Exit Warcraft III during a match; a second click
    /// within `game_controls::CONFIRM` confirms.
    pub(super) leave_armed: Option<Instant>,
    pub(super) exit_armed: Option<Instant>,
    /// Close the game once hosting has stopped.
    pub(super) exit_after_stop: bool,
    /// Warcraft III is being closed.
    pub(super) exiting_game: bool,
    /// Bringing the launcher back after a game launch.
    pub(super) refocus: Option<super::game_controls::Refocus>,
    pub(super) side_tab: SideTab,
    pub(super) last_game_attention: bool,
    // Avoid re-alerting for the same manual review when a replay is read again.
    pub(super) last_game_review_notified: HashSet<String>,
    pub(super) show_game_list: bool,
    /// Lobby chat grouped by lobby, for today and this launcher run only.
    pub(super) chat: super::chat_log::ChatLog,
    /// Start time of `last_game` ("HH:MM:SS") and its date.
    pub(super) last_game_started: Option<(String, String)>,
    /// The latest match on the Last game tab is folded to its title.
    pub(super) last_game_folded: bool,
    /// Earlier matches of today, newest first.
    pub(super) earlier_games: VecDeque<EarlierGame>,
    pub(super) earlier_next: u64,
    /// Host was clicked in a joined lobby: leaving it first (since when).
    pub(super) host_after_leave: Option<Instant>,
    /// The joined lobby was left; start hosting on the next poll.
    pub(super) host_pending: bool,
    pub(super) chat_input: String,
    /// Chat lines that arrived while Recent activity was shown.
    pub(super) chat_unread: usize,
    pub(super) uploads: super::wc3stats_upload::Uploads,
    pub(super) catch_up: super::replay_import::CatchUp,
    pub(super) game_list: super::game_list_view::GameListState,
    pub(super) sounds: super::sounds::Sounds,
    /// Idle Warcraft III popup timer (see `idle_exit`).
    pub(super) idle: super::idle_exit::IdleExit,
    /// What the X button does: ask (default), or a remembered choice.
    pub(super) close_choice: super::close_ui::CloseChoice,
    /// The close dialog is open for this window; `remember` is its checkbox.
    pub(super) close_prompt: Option<(iced::window::Id, bool)>,
    /// When hosting started (cleared when it stops); shown as the running time.
    pub(super) hosting_since: Option<Instant>,
    pub(super) stop_after_match: bool,
    pub(super) history: super::history::History,
    pub(super) ds_maps: super::ds_maps::State,
    /// Position and colour of everyone in the current lobby (host included), kept for
    /// the match: name → (slot, colour).
    pub(super) seats: std::collections::HashMap<String, (u8, Option<u8>)>,
    /// Last hosting state written to `instance.json`.
    pub(super) published_hosting: Option<bool>,
}

impl App {
    pub fn new(directory: &Path, map: Option<PathBuf>) -> Self {
        let (store, profiles, notice, notice_error) = match Store::open(directory) {
            Ok((store, profiles)) => (Some(store), profiles, String::new(), false),
            Err(error) => (None, Profiles::default(), error.to_string(), true),
        };
        let mut form = Form::from(profiles.items[profiles.selected].clone());
        if let Some(map) = map {
            if form.profile.automatic_name {
                form.profile.lobby_pattern = super::map_name::pattern(&map);
            }
            form.profile.map = Some(map);
        }
        let mut history = if store.is_some() { super::history::History::open(directory) } else { Default::default() };
        history.refresh_days();
        history.refresh_together();
        history.refresh_levels();
        history.refresh_errors();
        let mut app = Self {
            updates: Default::default(),
            data_directory: directory.to_owned(),
            last_reserved: None,
            hosting_requested: false,
            audio: ghost_reforged::background::Silence::default(),
            hidden: false,
            tray_available: false,
            backdrop: super::backdrop::Backdrop::new(),
            focused: true,
            motion: super::motion::Motion::default(),
            page: Page::Hosting,
            form,
            profiles,
            notice,
            notice_error,
            logs: VecDeque::new(),
            preview: Preview::default(),
            picking: false,
            store,
            game: GameState::Checking,
            battlenet: None,
            worker: None,
            lobby: None,
            ds_stats: Default::default(),
            ds_failed: Default::default(),
            ban_prompt: None,
            ban_form_tag: String::new(),
            ban_form_reason: String::new(),
            ban_entries: Vec::new(),
            ban_search: String::new(),
            options_tab: Default::default(),
            welcome_parts: Vec::new(),
            welcome_parts_for: String::new(),
            name_parts: Vec::new(),
            name_parts_for: String::new(),
            name_editor_open: false,
            unban_armed: None,
            last_roster: Default::default(),
            last_game: None,
            recent_bans: Default::default(),
            ban_file: Self::locate_ban_file(directory),
            recent_kicks: VecDeque::new(),
            in_game: false,
            settings_open: true,
            kicks_expanded: false,
            show_preview: false,
            game_started_at: None,
            own_name: None,
            game_started_wall: None,
            replay_folder: super::replays::load_folder(directory),
            replay_missing: false,
            replay_job: None,
            replay_progress: None,
            map_preview: Default::default(),
            replay_status: None,
            replay_last: None,
            replay_wrong_map: false,
            replay_since: None,
            replay_retry: None,
            replay_retried: false,
            hosting_status: "Idle".into(),
            closing: None,
            probing: false,
            settings_due: None,
            started: Instant::now(),
            leave_armed: None,
            exit_armed: None,
            exit_after_stop: false,
            exiting_game: false,
            refocus: None,
            side_tab: SideTab::Activity,
            last_game_attention: false,
            last_game_review_notified: HashSet::new(),
            show_game_list: false,
            chat: Default::default(),
            last_game_started: None,
            last_game_folded: false,
            earlier_games: VecDeque::new(),
            earlier_next: 0,
            host_after_leave: None,
            host_pending: false,
            chat_input: String::new(),
            chat_unread: 0,
            uploads: Default::default(),
            catch_up: Default::default(),
            game_list: super::game_list_view::GameListState::load(directory),
            sounds: super::sounds::Sounds::new(directory),
            idle: Default::default(),
            close_choice: super::close_ui::load(directory),
            close_prompt: None,
            hosting_since: None,
            stop_after_match: false,
            history,
            ds_maps: super::ds_maps::State::load(directory),
            seats: Default::default(),
            published_hosting: None,
        };
        super::sounds::prepare(directory);
        // Nothing to fill in: start with the settings folded away.
        app.settings_open = !app.settings_complete();
        app.log("Launcher opened.");
        if let Some(line) = ghost_reforged::protocol_log::tidy() {
            app.log(&line);
        }
        app
    }

    /// A map is chosen and every host field is valid, so Host would work as is.
    pub(super) fn settings_complete(&self) -> bool {
        self.store.is_some()
            && self
                .form
                .read()
                .is_ok_and(|profile| profile.map.as_deref().is_some_and(|map| map.is_file()))
    }

    pub(super) fn sound(&mut self, sound: super::sounds::Sound) {
        let enabled = self.form.profile.play_sounds;
        self.sounds.play(sound, enabled);
    }

    /// Logs a problem and keeps it in History's Errors list.
    pub(super) fn record_error(&mut self, source: &str, message: &str) {
        self.log_line(&format!("{source} · {message}"), true);
        self.history.record_error(source, message);
    }

    pub(super) fn log(&mut self, line: &str) {
        self.log_line(line, false);
    }

    pub(super) fn log_line(&mut self, line: &str, highlight: bool) {
        let seconds = self.started.elapsed().as_secs();
        super::journal::append(&self.data_directory, seconds, line);
        self.logs.push_front(LogEntry {
            time: super::journal::clock(),
            message: line.into(),
            highlight,
        });
        self.logs.truncate(200);
    }

    pub(super) fn notify(&mut self, result: Result<(), String>, success: &str) {
        match result {
            Ok(()) => {
                self.notice = success.into();
                self.notice_error = false;
            }
            Err(error) => {
                self.notice = error;
                self.notice_error = true;
            }
        }
    }

    pub(super) fn save(&mut self) -> Result<(), String> {
        let profile = self.form.read()?;
        let mut updated = self.profiles.clone();
        updated.items[updated.selected] = profile;
        self.store
            .as_ref()
            .ok_or("Profile storage is unavailable.")?
            .save(&updated)
            .map_err(|e| e.to_string())?;
        self.profiles = updated;
        Ok(())
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        // Read the selected map's preview picture when the map changes (cheap otherwise).
        self.map_preview.want(self.form.profile.map.as_deref());
        if let Some(task) = self.update_message(&message) {
            return task;
        }
        if let Some(task) = self.game_list_message(&message) {
            return task;
        }
        if let Some(task) = self.ds_map_message(&message) {
            return task;
        }
        if let Some(task) = self.replay_message(&message) {
            return task;
        }
        if let Some(task) = self.import_message(&message) {
            return task;
        }
        if let Some(task) = self.game_message(&message) {
            return task;
        }
        if let Some(task) = self.idle_message(&message) {
            return task;
        }
        if let Message::Tray(event) = message {
            return self.tray_event(event);
        }
        // Keep instance.json current so a second launcher knows whether we are hosting.
        let hosting = self.worker.is_some();
        if self.published_hosting != Some(hosting) {
            self.published_hosting = Some(hosting);
            super::instance::publish(&self.data_directory, hosting);
        }
        if let Some(task) = self.close_message(&message) {
            return task;
        }
        if (self.motion.modal_visible() || self.updates.available.is_some())
            && !matches!(
                message,
                Message::ClosePreview
                    | Message::Window(_)
                    | Message::WindowFocus(_)
                    | Message::PollBackdrop
                    | Message::Picked(_)
                    | Message::Animate(_)
                    | Message::PollHost
                    | Message::PollProcess
                    | Message::CheckUpdates
                    | Message::ProcessObserved(_)
                    | Message::BattleNetObserved(_)
                    | Message::CloseRequested(_)
                    | Message::QuitRequested(_)
                    | Message::Stop
            )
        {
            return Task::none();
        }
        if self.picking && matches!(message, Message::SelectProfile(_) | Message::NewProfile) {
            return Task::none();
        }
        if self.worker.is_some()
            && matches!(
                message,
                Message::Edit(
                    Field::Pattern
                    | Field::Number
                    | Field::DsPatch
                    | Field::DsLevel
                    | Field::DsMatches,
                    _,
                )
                    | Message::Private(_)
                    | Message::PlayerHost(_)
                    | Message::ObserverSlots(_)
                    | Message::AutoQuit(_)
                    | Message::AutoQuitDelay(_)
                    | Message::FocusOnStart(_)
                    | Message::Speed(_)
                    | Message::MapName
                    | Message::Browse
                    | Message::SelectProfile(_)
                    | Message::NewProfile
            )
        {
            return Task::none();
        }
        match message {
            Message::Window(action) => {
                return iced::window::latest().and_then(move |id| match action {
                    WindowAction::Drag => iced::window::drag(id),
                    WindowAction::Minimize => iced::window::minimize(id, true),
                    WindowAction::Maximize => iced::window::toggle_maximize(id),
                    WindowAction::Close => Task::done(Message::CloseRequested(id)),
                });
            }
            Message::PollBackdrop => self.backdrop.poll(),
            Message::WindowFocus(focused) => self.focused = focused && !self.hidden,
            Message::Animate(now) => self.motion.tick(now),
            Message::Menu(menu) => self.motion.toggle_menu(menu),
            Message::DismissMenus => self.motion.close_menus(),
            Message::OpenPreview => {
                self.preview.expand();
                if self.preview.expanded {
                    self.motion.modal.target(1.0, Instant::now());
                }
            }
            Message::ClosePreview => {
                self.preview.expanded = false;
                self.motion.modal.target(0.0, Instant::now());
            }
            Message::QuitRequested(id) => {
                self.hosting_requested = false;
                self.updates.resume = false;
                if let Some(worker) = &self.worker {
                    self.closing = Some(id);
                    worker.send(Control::Stop);
                    self.hosting_status = "Stopping…".into();
                } else {
                    // Keep the last edits (a pending auto-save may not have run yet).
                    self.settings_due = None;
                    self.save_quietly();
                    return iced::window::close(id);
                }
            }
            Message::Host if self.worker.is_none() && !self.picking && self.closing.is_none() => {
                // In someone else's lobby: leave it first, then host (see `poll_joiner`).
                if self.host_after_leave.is_none() && self.leave_joined_lobby() {
                    self.host_after_leave = Some(Instant::now());
                    self.notify(Ok(()), "Leaving the joined lobby, then hosting…");
                    return Task::none();
                }
                self.host_after_leave = None;
                let result = self.start_hosting();
                if result.is_ok() {
                    self.settings_open = false;
                    self.start_refocus();
                    // Chat stays for the day (grouped by lobby); only the counter resets.
                    self.chat_unread = 0;
                    self.sound(super::sounds::Sound::HostingStarted);
                }
                let check_map = result.is_ok() && self.form.profile.map.as_deref()
                    .is_some_and(ghost_reforged::config::is_direct_strike_map);
                self.notify(result, "");
                if check_map { return self.auto_ds_check(); }
            }
            Message::ToggleHostSettings => {
                self.motion.close_menus();
                self.settings_open = !self.settings_open;
            }
            Message::ToggleKicks => self.kicks_expanded = !self.kicks_expanded,
            Message::TogglePreview => {
                self.show_preview = !self.show_preview;
                if self.show_preview {
                    self.preview.request();
                }
            }
            Message::StopAfterMatch(enabled) => {
                if self.hosting_requested && self.form.profile.player_host
                    && let Some(worker) = &self.worker
                {
                    worker.send(Control::StopAfterMatch(enabled));
                    self.stop_after_match = enabled;
                }
            }
            Message::Stop => {
                self.ban_prompt = None;
                self.hosting_requested = false;
                self.updates.resume = false;
                if let Some(worker) = &self.worker {
                    worker.send(Control::Stop);
                }
                self.hosting_status = "Stopping…".into();
            }
            Message::Start => {
                if let Some(worker) = &self.worker {
                    worker.send(Control::Start);
                }
            }
            Message::Slot(request) => {
                self.motion.close_menus();
                if let Some(worker) = &self.worker {
                    worker.send(Control::EditSlot(request));
                }
            }
            Message::Kick(target) => {
                if let Some(worker) = &self.worker {
                    worker.send(Control::Kick(target));
                }
            }
            Message::Ban(target) => {
                let keep = self
                    .ban_prompt
                    .take()
                    .filter(|(open, _)| *open == target)
                    .map(|(_, reason)| reason);
                self.ban_prompt = Some((target, keep.unwrap_or_default()));
            }
            Message::BanReason(value) => {
                if let Some((_, reason)) = &mut self.ban_prompt {
                    *reason = value.chars().take(ghost_reforged::bans::MAX_REASON).collect();
                }
            }
            Message::CancelBan => self.ban_prompt = None,
            Message::BanFormTag(_)
            | Message::BanFormReason(_)
            | Message::BanFormSubmit
            | Message::BanLastPlayer(_)
            | Message::BanEarlyLeaver(_)
            | Message::BanSearch(_)
            | Message::Unban(_) => {
                self.ban_message(&message);
            }
            Message::ConfirmBan => {
                if let Some((target, reason)) = self.ban_prompt.take()
                    && let Some(worker) = &self.worker
                {
                    worker.send(Control::Ban(target, reason.trim().to_owned()));
                }
            }
            Message::PollHost => {
                self.poll_host();
                if std::mem::take(&mut self.host_pending) {
                    return self.update(Message::Host);
                }
                if !self.hidden {
                    self.preview.poll();
                }
                if let Some(task) = self.exit_after_stop_task() {
                    return task;
                }
                if self.worker.is_none() && self.updates.ready.is_some() {
                    return self.install_ready();
                }
                // An approved update waits for the match to end, then stops hosting
                // (before the next lobby) and installs.
                if self.updates.ready.is_some()
                    && !self.in_game
                    && !self.updates.stopping
                    && let Some(worker) = &self.worker
                {
                    self.updates.stopping = true;
                    worker.send(Control::Stop);
                    self.hosting_status = "Stopping for update…".into();
                    self.log("Match over · installing the update now; hosting resumes after the restart.");
                }
                if self.worker.is_none()
                    && let Some(id) = self.closing.take()
                {
                    return iced::window::close(id);
                }
            }
            Message::PickDsMapFolder | Message::DsMapFolderPicked(_) | Message::CheckDsMap
            | Message::DsMapChecked(_) | Message::AutoCheckDsMap
            | Message::DismissDsMapNotice | Message::OpenDsMapNotes
            | Message::PrepareW3cCopy | Message::W3cCopyReady(_) | Message::UseW3cCopy
            | Message::KeepSixPlayers(_) => {},
            Message::Page(page) => {
                if page == Page::History { self.refresh_history(); }
                if page == Page::Options { self.refresh_ban_entries(); }
                self.motion.navigate(Instant::now());
                self.page = page;
            }
            Message::History(command) => self.history_action(command),
            Message::Edit(field, value) => {
                match field {
                    Field::Title => self.form.profile.title = value,
                    Field::Pattern => {
                        self.form.profile.lobby_pattern = value;
                        self.form.profile.automatic_name = false;
                    }
                    Field::Number => self.form.number = value,
                    Field::Players => self.form.players = value,
                    Field::RehostDelay => self.form.rehost_delay = value,
                    Field::EmptyRefresh => self.form.empty_refresh = value,
                    Field::ListRefresh => self.form.list_refresh = value,
                    Field::Welcome => self.form.profile.welcome.message = value,
                    Field::DsPatch => self.form.profile.ds_patch_version = value,
                    Field::DsLevel => self.form.min_ds_level = value,
                    Field::DsMatches => self.form.min_ds_matches = value,
                }
                self.queue_settings();
            }
            Message::Command(command, enabled) => {
                self.form.profile.commands.set(command, enabled);
                self.apply_settings();
            }
            Message::Welcome(enabled) => {
                self.form.profile.welcome.enabled = enabled;
                self.apply_settings();
            }
            Message::WelcomeEdit(edit) => self.welcome_edit(edit),
            Message::NameEdit(edit) => self.name_edit(edit),
            Message::WelcomeDsOnly(value) => {
                self.form.profile.welcome.ds_only = value;
                self.apply_settings();
            }
            Message::OptionsTab(tab) => {
                self.motion.close_menus();
                self.options_tab = tab;
            }
            Message::ChatColor(color) => {
                self.motion.close_menus();
                self.form.profile.chat_color = color;
                if let Err(error) = self.save() {
                    self.notify(Err(error), "");
                }
            }
            Message::WelcomeLevelLine(enabled) => {
                self.form.profile.welcome.level_line = enabled;
                self.apply_settings();
            }
            Message::Rehost(value) => {
                self.form.profile.set_rehost(value);
                self.apply_settings();
            }
            Message::Private(value) => self.form.profile.private_game = value,
            Message::PlayerHost(value) => self.form.profile.player_host = value,
            Message::ObserverSlots(value) => {
                self.form.profile.observer_slots = value.min(ghost_reforged::config::MAX_OBSERVER_SLOTS);
            }
            Message::AutoQuit(value) => self.form.profile.auto_quit = value,
            Message::AutoQuitDelay(value) => self.form.profile.auto_quit_delay_seconds = value.min(60),
            Message::FocusOnStart(value) => self.form.profile.focus_on_start = value,
            Message::Seat(value) => {
                self.motion.close_menus();
                self.form.profile.seat = value;
                self.apply_settings();
            }
            Message::SideTab(tab) => {
                self.side_tab = tab;
                if tab == SideTab::Chat {
                    self.chat_unread = 0;
                } else if tab == SideTab::LastGame {
                    // A new review opened the latest match; keep it open after the click.
                    if self.last_game_attention {
                        self.last_game_folded = false;
                    }
                    self.last_game_attention = false;
                }
            }
            // Handled in `game_list_message`.
            Message::GameListTab(_)
            | Message::GameListRefresh
            | Message::GameListSort(_)
            | Message::GameListAll(_)
            | Message::GameListFetched(_)
            | Message::RoomAlerts(_)
            | Message::AlertKeywords(_)
            | Message::GameListSearch(_)
            | Message::SearchToKeywords
            | Message::GameListToggle(_)
            | Message::GameListIcon(_)
            | Message::GameListThumb(..)
            | Message::GameListDetail(..)
            | Message::AutoJoin(_)
            | Message::GameListJoin(_) => {}
            Message::ChatInput(value) => {
                self.chat_input = value.chars().filter(|c| !c.is_control()).take(240).collect();
            }
            Message::ChatSection(id) => self.chat.toggle(id),
            Message::ChatReveal(id) => self.chat.reveal(id, Instant::now()),
            Message::LastGameFold => self.last_game_folded = !self.last_game_folded,
            Message::EarlierGame(id) => {
                if let Some(game) = self.earlier_games.iter_mut().find(|g| g.id == id) {
                    game.open = !game.open;
                }
            }
            Message::ChatSend => {
                let text = self.chat_input.trim().to_owned();
                let text = self.colored_chat(&text);
                if !text.is_empty() {
                    if let Some(worker) = &self.worker {
                        worker.send(Control::Chat(text));
                        self.chat_input.clear();
                    } else if self.joined_chat(text) {
                        self.chat_input.clear();
                    }
                }
            }
            Message::DailyMatchNumbers(value) => {
                let previous = self.form.profile.daily_match_numbers;
                self.form.profile.daily_match_numbers = value;
                if let Err(error) = self.save() {
                    self.form.profile.daily_match_numbers = previous;
                    self.history.notice = error;
                } else {
                    self.history.notice.clear();
                }
            }
            Message::RunInBackground(value) => {
                self.form.profile.run_in_background = value;
                // Applies at once: the game is shown (or hidden) on the next tick.
                self.sync_background();
                let _ = self.save();
                self.log(if value {
                    "W3 in background on · hidden until a match starts"
                } else {
                    "W3 in background off · Warcraft III shown"
                });
                self.sync_joiner();
            }
            Message::PlaySounds(value) => {
                self.form.profile.play_sounds = value;
                let _ = self.save();
            }
            Message::UploadWc3stats(value) => {
                self.form.profile.upload_wc3stats = value;
                let _ = self.save();
            }
            Message::OpenSoundsFolder => {
                let folder = super::sounds::folder(&self.data_directory);
                super::sounds::prepare(&self.data_directory);
                let _ = std::process::Command::new("explorer").arg(&folder).spawn();
            }
            Message::Speed(value) => {
                self.form.profile.speed = value;
                self.motion.close_menus();
            }
            Message::RequireFull(value) => {
                self.motion.close_menus();
                self.form.profile.require_full = value;
                self.apply_settings();
            }
            Message::MapName => {
                if let Some(map) = &self.form.profile.map {
                    self.form.profile.lobby_pattern = super::map_name::pattern(map);
                    self.form.profile.automatic_name = true;
                }
            }
            Message::Browse if !self.picking => {
                self.picking = true;
                return Task::perform(super::maps::pick(), Message::Picked);
            }
            Message::Picked(result) => {
                self.picking = false;
                match result {
                    Ok(Some(path)) => {
                        if self.form.profile.automatic_name {
                            self.form.profile.lobby_pattern = super::map_name::pattern(&path);
                        }
                        self.form.profile.map = Some(path);
                        self.notify(Ok(()), "Map selected.");
                    }
                    Err(error) => self.notify(Err(error), ""),
                    Ok(None) => {}
                }
            }
            Message::Save => {
                let result = self.save();
                if result.is_ok() {
                    self.log("Profile saved.");
                }
                self.notify(result, "Saved.");
            }
            Message::SelectProfile(index) if index < self.profiles.items.len() => {
                self.motion.close_menus();
                let result = self.save().and_then(|_| {
                    let mut updated = self.profiles.clone();
                    updated.selected = index;
                    self.store
                        .as_ref()
                        .ok_or("Profile storage is unavailable.")?
                        .save(&updated)
                        .map_err(|e| e.to_string())?;
                    self.profiles = updated;
                    self.form = Form::from(self.profiles.items[index].clone());
                    Ok(())
                });
                self.notify(result, "Profile loaded.");
            }
            Message::NewProfile if self.profiles.items.len() < 30 => {
                let result = self.save().and_then(|_| {
                    let mut updated = self.profiles.clone();
                    updated.items.push(Profile {
                        title: format!("Profile {}", updated.items.len() + 1),
                        ..Profile::default()
                    });
                    updated.selected = updated.items.len() - 1;
                    self.store
                        .as_ref()
                        .ok_or("Profile storage is unavailable.")?
                        .save(&updated)
                        .map_err(|e| e.to_string())?;
                    self.profiles = updated;
                    self.form = Form::from(self.profiles.items[self.profiles.selected].clone());
                    Ok(())
                });
                self.notify(result, "Profile created.");
            }
            Message::PollProcess if !self.probing => {
                // Bans can also come from the hosting worker or a hand edit.
                if self.page == Page::Options {
                    self.refresh_ban_entries();
                }
                // "Today: …" follows the clock past midnight, hosting or not.
                if self.history.day_changed() {
                    self.history.refresh_days();
                }
                self.sync_background();
                // Chat and earlier matches are kept for today only.
                let today = super::journal::today();
                let live = self.lobby.is_some() || self.in_game;
                self.chat.prune(&today, live);
                self.earlier_games.retain(|game| game.day == today);
                self.probing = true;
                let game_list = self.game_list_poll();
                let catch_up = self.catch_up_poll();
                return Task::batch([
                    game_list,
                    catch_up,
                    Task::perform(async { process::observe() }, Message::ProcessObserved),
                    Task::perform(
                        async { ghost_reforged::battlenet::state() },
                        Message::BattleNetObserved,
                    ),
                ]);
            }
            Message::BattleNetObserved(state) => {
                if self.battlenet.is_some_and(|old| old != state) {
                    self.log(state.label());
                }
                self.battlenet = Some(state);
            }
            Message::OpenBattleNet => {
                match ghost_reforged::battlenet::find_launcher() {
                    Some(path) => {
                        let result = std::process::Command::new(path)
                            .spawn()
                            .map(|_| ())
                            .map_err(|_| "Battle.net could not be started.".to_string());
                        self.notify(result, "Battle.net opened. Sign in; hosting continues automatically.");
                    }
                    None => self.notify(Err("Battle.net was not found.".into()), ""),
                }
            }
            Message::ProcessObserved(game) => {
                if game.pid.is_some() || game.state == GameState::Stopped {
                    self.audio.target(if self.form.profile.player_host {
                        None
                    } else {
                        game.pid
                    });
                }
                if let Some(error) = self.audio.error() {
                    self.log(&error);
                    self.notify(Err(error), "");
                }
                self.probing = false;
                if self.worker.is_none() {
                    self.preview.target(game.pid);
                    if self.game != game.state {
                        self.preview.request();
                    }
                }
                // The game closed while hosting: the bot will start it again through
                // Battle.net, so bring the launcher back afterwards too.
                if self.worker.is_some()
                    && super::game_controls::game_running(self.game)
                    && game.state == GameState::Stopped
                    && !self.exiting_game
                {
                    self.game = game.state;
                    self.start_refocus();
                }
                self.game = game.state;
            }
            Message::ClearLog => self.logs.clear(),
            _ => {}
        }
        Task::none()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            super::tray::subscription().map(Message::Tray),
            if let Some(interval) = self
                .backdrop
                .interval(self.focused && !self.hidden && !self.motion.modal_visible())
            {
                iced::time::every(interval).map(|_| Message::PollBackdrop)
            } else {
                Subscription::none()
            },
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(iced::window::Event::Focused) => {
                    Some(Message::WindowFocus(true))
                }
                iced::Event::Window(iced::window::Event::Unfocused) => {
                    Some(Message::WindowFocus(false))
                }
                _ => None,
            }),
            if !self.hidden && self.motion.active() {
                iced::time::every(Duration::from_millis(16)).map(Message::Animate)
            } else {
                Subscription::none()
            },
            iced::time::every(Duration::from_secs(3)).map(|_| Message::PollProcess),
            iced::time::every(Duration::from_secs(60)).map(|_| Message::CheckUpdates),
            iced::time::every(Duration::from_secs(15 * 60)).map(|_| Message::AutoCheckDsMap),
            if self.worker.is_some()
                || self.game_list.joiner_active()
                || self.uploads.busy()
                || (!self.hidden && self.preview.needs_poll())
                || self.settings_due.is_some()
                || self.replay_job.is_some()
                || self.map_preview.busy()
            {
                iced::time::every(Duration::from_millis(250)).map(|_| Message::PollHost)
            } else {
                Subscription::none()
            },
            if self.preview.expanded {
                iced::event::listen_with(|event, _, _| match event {
                    iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                        ..
                    }) => Some(Message::ClosePreview),
                    _ => None,
                })
            } else {
                Subscription::none()
            },
            iced::window::close_requests().map(Message::CloseRequested),
        ])
    }
}
