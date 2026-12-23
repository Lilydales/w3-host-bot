//! Joining someone else's lobby by its room name (`JoinGameByGameName`), the same way
//! as typing the name in the game's custom-game join box.
//!
//! The worker watches the running game (if any) so the launcher knows whether you are
//! at a menu, in a lobby or in a match. A join is only sent with positive evidence that
//! the game is at a menu (it answered the game list request or reported a menu screen)
//! and online on Battle.net, and never while you are in a lobby or a match.
//! When Warcraft III is not running and a join is requested, it is started through
//! Battle.net first, like hosting does, and left visible.
//!
//! While you are in someone else's lobby, joining another room leaves it first
//! (`LeaveGame`), then joins. Your own hosted lobby is never left this way.
//!
//! The joined lobby's roster and chat are reported to the launcher, and launcher chat is
//! sent to the lobby. With "W3 in background" the game stays hidden except while a
//! match runs; at the results screen it is closed and hidden again.
//!
//! Not confirmed on a live client yet: the payload names (`gameName`, `gamePass`) come
//! from the game's own key table next to `JoinGameByGameName`; every answer the game
//! gives is reported so a mismatch shows up as a clear failure, not a silent one.
use crate::{
    background,
    discovery::{self, DiscoveryError},
    protocol::{self, Command, Lobby},
    transport::Client,
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// Seconds to reach the Battle.net menu after a join is requested.
const READY_SECONDS: u64 = 120;
/// Seconds for the game to answer the join itself.
const ANSWER_SECONDS: u64 = 25;
/// Seconds allowed for a map download started by the join.
const DOWNLOAD_SECONDS: u64 = 300;
const DOWNLOAD_IDLE_SECONDS: u64 = 45;
const POST_DOWNLOAD_SECONDS: u64 = 10;
/// Seconds between game list probes while waiting for the menu.
const PROBE_SECONDS: u64 = 5;
/// Seconds to wait for Battle.net online confirmation after asking for it.
const ONLINE_SECONDS: u64 = 45;
/// Time to find the requested room in the native list after sign-in.
const LISTING_SECONDS: u64 = 30;
/// Native list absence does not prove a public room closed.
pub const ROOM_NOT_LISTED: &str = "Warcraft III did not list this room.";
/// Seconds to start Warcraft III through Battle.net.
const LAUNCH_SECONDS: u64 = 150;
/// The hidden results screen is closed again when it is still open after this long.
const SCORE_CLOSE_RETRY: Duration = Duration::from_secs(5);
/// Most times the results screen is closed per match (the first close included).
const SCORE_CLOSE_TRIES: u8 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinTarget {
    /// wc3stats room id (to tell attempts apart).
    pub id: u64,
    /// Exact room name as listed.
    pub room: String,
}

/// Where the game is, as far as the bot can tell.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Place {
    /// Warcraft III is not running.
    #[default]
    NoGame,
    /// Starting, or running but not answering yet (loading, or in a match).
    Unknown,
    Menu,
    /// In a lobby (yours or someone else's), by lobby name.
    Lobby(String),
    /// Loading or playing a match, or on the results screen.
    InGame,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JoinEvent {
    Place(Place),
    Status(String),
    /// The joined lobby's roster; `None` once you are no longer in a lobby.
    Lobby(Option<crate::hosting::Snapshot>),
    /// A lobby chat line; `own` for your own messages.
    Chat { sender: String, text: String, own: bool },
    Joined { id: u64, lobby: String },
    /// The match results screen opened (`true`) or is gone (`false`).
    Results(bool),
    /// `permanent`: retrying other rooms will not help (signed out, wrong build…).
    Failed { id: u64, reason: String, permanent: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Provider {
    Unknown,
    Initializing(u64),
    Ready,
    SignedOut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// Waiting for the menu and Battle.net; since.
    Ready(u64),
    /// Join sent; since.
    Sent(u64),
    /// The game is downloading the map; start and last download event.
    Downloading { since: u64, last_event: u64 },
    /// Download modal closed; wait briefly for the lobby or a failure.
    FinishingDownload(u64),
}

#[derive(Debug)]
struct Attempt {
    target: JoinTarget,
    stage: Stage,
    listing_since: Option<u64>,
    room_listed: bool,
    /// When `LeaveGame` was sent to leave the current (joined) lobby first.
    left: Option<u64>,
}

/// Decisions for one connection to the game. Pure: driven by events and a clock.
#[derive(Debug)]
pub(crate) struct Flow {
    place: Place,
    menu_seen: bool,
    provider: Provider,
    /// The client was started or not ready when found: wait for its own online callback.
    fresh: bool,
    attempt: Option<Attempt>,
    last_probe: u64,
    /// The lobby you are in is your own (you host it).
    own_lobby: bool,
    /// The results screen is open.
    score: bool,
}

pub(crate) type Output = (Vec<Command>, Vec<JoinEvent>);

fn join_command(room: &str) -> Command {
    Command::new(
        "JoinGameByGameName",
        json!({"gameName": room, "gamePass": "", "password": "", "checkForGamePass": false}),
    )
}

const MENUS: [&str; 3] = ["MAIN_MENU", "CUSTOM_LOBBIES", "MULTIPLAYER_CUSTOM_GAMES_SETUP"];

impl Flow {
    pub fn new(fresh: bool, now: u64) -> (Self, Vec<Command>) {
        (
            Self {
                place: Place::Unknown,
                menu_seen: false,
                provider: Provider::Unknown,
                fresh,
                attempt: None,
                last_probe: now,
                own_lobby: false,
                score: false,
            },
            vec![
                Command::empty("SendGameLobbySetup"),
                Command::empty("SendGameListing"),
                Command::empty("GetGameList"),
            ],
        )
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    /// A match is loading or running (the results screen does not count).
    pub fn in_match(&self) -> bool {
        self.place == Place::InGame && !self.score
    }

    /// Leaves the lobby you joined. Your own hosted lobby is never left from here.
    pub fn leave(&self) -> Vec<Command> {
        if matches!(self.place, Place::Lobby(_)) && !self.own_lobby {
            vec![Command::empty("LeaveGame")]
        } else {
            Vec::new()
        }
    }

    #[cfg(test)]
    pub fn joining(&self) -> bool {
        self.attempt.is_some()
    }

    fn fail(&mut self, reason: &str, permanent: bool) -> JoinEvent {
        let id = self.attempt.take().map_or(0, |a| a.target.id);
        JoinEvent::Failed { id, reason: reason.into(), permanent }
    }

    /// The connection is gone; a join in progress fails.
    pub fn lost(&mut self) -> Option<JoinEvent> {
        self.attempt
            .is_some()
            .then(|| self.fail("Lost the connection to Warcraft III.", false))
    }

    pub fn request(&mut self, target: JoinTarget, now: u64) -> Output {
        let mut events = Vec::new();
        if let Some(previous) = self.attempt.take() {
            events.push(JoinEvent::Failed {
                id: previous.target.id,
                reason: "Replaced by another join.".into(),
                permanent: false,
            });
        }
        self.attempt = Some(Attempt {
            target,
            stage: Stage::Ready(now),
            listing_since: None,
            room_listed: false,
            left: None,
        });
        let (commands, more) = self.advance(now);
        events.extend(more);
        (commands, events)
    }

    pub fn on_event(&mut self, event: &Value, now: u64) -> Output {
        let kind = event["messageType"].as_str().unwrap_or("");
        let payload = &event["payload"];
        let mut events = Vec::new();
        match kind {
            "GameLobbySetup" => {
                if let Ok(lobby) = serde_json::from_value::<Lobby>(payload.clone())
                    && !crate::recovery::incomplete_lobby(&lobby)
                    && !lobby.lobby_name.trim().is_empty()
                    && lobby.local().is_some_and(|me| me.slot_status == 2)
                {
                    self.place = Place::Lobby(lobby.lobby_name.clone());
                    self.own_lobby = lobby.is_host;
                    self.score = false;
                    if let Some(attempt) = &self.attempt
                        && matches!(attempt.stage, Stage::Sent(_) | Stage::Downloading { .. } | Stage::FinishingDownload(_))
                    {
                        let id = attempt.target.id;
                        self.attempt = None;
                        events.push(JoinEvent::Joined { id, lobby: lobby.lobby_name });
                    }
                }
            }
            "SetGlueScreen" => match payload["screen"].as_str() {
                Some(screen @ ("LOADING_SCREEN" | "SCORE_SCREEN")) => {
                    self.place = Place::InGame;
                    self.score = screen == "SCORE_SCREEN";
                }
                Some(screen) if MENUS.contains(&screen) => {
                    self.menu_seen = true;
                    self.place = Place::Menu;
                    self.score = false;
                }
                _ => {}
            },
            "MultiplayerGameLeave" => {
                self.menu_seen = true;
                self.place = Place::Menu;
            }
            "GameList" => {
                self.menu_seen = true;
                if self.place == Place::Unknown {
                    self.place = Place::Menu;
                }
                // Some already-signed-in clients do not repeat the initialization
                // callback. A native online listing can confirm readiness instead.
                if (matches!(self.provider, Provider::Initializing(_))
                    || (!self.fresh && self.provider == Provider::Unknown))
                    && protocol::has_online_listing(payload)
                {
                    self.provider = Provider::Ready;
                }
                if self.provider == Provider::Ready
                    && let Some(attempt) = &mut self.attempt
                    && matches!(attempt.stage, Stage::Ready(_))
                    && attempt.listing_since.is_some()
                {
                    // The wc3stats ID is not a native game ID. Match the exact name
                    // used by JoinGameByGameName, not an unrelated online listing.
                    attempt.room_listed = payload["games"].as_array().is_some_and(|games| {
                        games.iter().any(|game| {
                            game["name"].as_str() == Some(attempt.target.room.as_str())
                                && game["id"].as_u64().is_some_and(|id| id > 0)
                        })
                    });
                }
            }
            "OnNetProviderChanged" | "OnNetProviderInitialized" => {
                match protocol::bnet_confirmation(event) {
                    Some(true) => self.provider = Provider::Ready,
                    // A non-BNET provider or an offline initialization result can
                    // be transient during startup. Only LoggedOut proves sign-out.
                    Some(false) if self.provider == Provider::Ready => {
                        self.provider = Provider::Unknown;
                        if let Some(attempt) = &mut self.attempt {
                            attempt.listing_since = None;
                            attempt.room_listed = false;
                        }
                    }
                    _ => {}
                }
            }
            "LoggedOut" => self.provider = Provider::SignedOut,
            "GameSearchGameNotFound" if self.sent() => {
                events.push(self.fail("Room not found (it may have started or closed).", false));
            }
            "GameSearchFailedToJoinGame" | "GameSearchFailedToJoinGameNoSaveFile" if self.sent() => {
                events.push(self.fail("Warcraft III could not join this room (full, started or not allowed).", false));
            }
            "RequestForPassword" if self.sent() => {
                events.push(self.fail("Warcraft III requested a password. If this room is public, try joining it from Custom Games.", false));
            }
            "ShowDownloadModal" | "ProgressDownloadModal" if self.sent() => {
                if let Some(attempt) = &mut self.attempt {
                    match &mut attempt.stage {
                        Stage::Sent(_) => {
                            attempt.stage = Stage::Downloading { since: now, last_event: now };
                            events.push(JoinEvent::Status("Downloading the map from the host...".into()));
                        }
                        Stage::Downloading { last_event, .. } => *last_event = now,
                        _ => {}
                    }
                }
            }
            "HideDownloadModal" => {
                if let Some(attempt) = &mut self.attempt
                    && matches!(attempt.stage, Stage::Downloading { .. })
                {
                    attempt.stage = Stage::FinishingDownload(now);
                    events.push(JoinEvent::Status("Map download dialog closed. Waiting for the lobby...".into()));
                }
            }
            "FailDownloadModal" if self.sent() => {
                events.push(self.fail("The map download failed.", false));
            }
            _ => {}
        }
        let (commands, more) = self.advance(now);
        events.extend(more);
        (commands, events)
    }

    pub fn tick(&mut self, now: u64) -> Output {
        self.advance(now)
    }

    fn sent(&self) -> bool {
        self.attempt
            .as_ref()
            .is_some_and(|a| matches!(a.stage, Stage::Sent(_) | Stage::Downloading { .. } | Stage::FinishingDownload(_)))
    }

    fn advance(&mut self, now: u64) -> Output {
        let mut commands = Vec::new();
        let mut events = Vec::new();
        let Some(attempt) = &mut self.attempt else {
            return (commands, events);
        };
        match attempt.stage.clone() {
            Stage::Ready(since) => {
                match self.place.clone() {
                    Place::Lobby(name) if self.own_lobby => {
                        let reason = format!("You are already in the lobby \"{name}\".");
                        events.push(self.fail(&reason, false));
                        return (commands, events);
                    }
                    Place::Lobby(name) if name == attempt.target.room => {
                        let reason = format!("You are already in \"{name}\".");
                        events.push(self.fail(&reason, false));
                        return (commands, events);
                    }
                    // Someone else's lobby: leave it, then join once back at the menu.
                    Place::Lobby(name) => {
                        match attempt.left {
                            None => {
                                attempt.left = Some(now);
                                commands.push(Command::empty("LeaveGame"));
                                events.push(JoinEvent::Status(format!(
                                    "Leaving \"{name}\" to join \"{}\"…",
                                    attempt.target.room
                                )));
                            }
                            Some(at) if now.saturating_sub(at) >= ANSWER_SECONDS => {
                                events.push(self.fail(
                                    "Warcraft III did not leave the current lobby. Leave it in the game, then try again.",
                                    false,
                                ));
                            }
                            _ => {}
                        }
                        return (commands, events);
                    }
                    Place::InGame => {
                        events.push(self.fail("You are in a match.", false));
                        return (commands, events);
                    }
                    _ => {}
                }
                if self.provider == Provider::SignedOut {
                    events.push(self.fail("Sign in to Battle.net in Warcraft III first.", true));
                    return (commands, events);
                }
                if now.saturating_sub(since) >= READY_SECONDS {
                    let reason = if attempt.listing_since.is_some() {
                        ROOM_NOT_LISTED
                    } else if self.menu_seen {
                        "Battle.net did not come online in time."
                    } else {
                        "Warcraft III did not reach its menu in time (in a match or still loading?)."
                    };
                    events.push(self.fail(reason, false));
                    return (commands, events);
                }
                if self.place != Place::Menu || !self.menu_seen {
                    if now.saturating_sub(self.last_probe) >= PROBE_SECONDS {
                        self.last_probe = now;
                        commands.push(Command::empty("GetGameList"));
                    }
                    return (commands, events);
                }
                match self.provider {
                    Provider::Ready if attempt.room_listed => {
                        let room = attempt.target.room.clone();
                        attempt.stage = Stage::Sent(now);
                        commands.push(join_command(&room));
                        events.push(JoinEvent::Status(format!("Joining \"{room}\"…")));
                    }
                    Provider::Ready => match attempt.listing_since {
                        None => {
                            attempt.listing_since = Some(now);
                            self.last_probe = now;
                            commands.push(Command::empty("SendGameListing"));
                            commands.push(Command::empty("GetGameList"));
                            events.push(JoinEvent::Status(
                                "Signed in. Waiting for the room in Warcraft III's Custom Games list...".into(),
                            ));
                        }
                        Some(at) if now.saturating_sub(at) >= LISTING_SECONDS => {
                            events.push(self.fail(
                                ROOM_NOT_LISTED,
                                false,
                            ));
                        }
                        Some(_) if now.saturating_sub(self.last_probe) >= PROBE_SECONDS => {
                            self.last_probe = now;
                            commands.push(Command::empty("GetGameList"));
                        }
                        _ => {}
                    },
                    Provider::Unknown => {
                        self.provider = Provider::Initializing(now);
                        self.last_probe = now;
                        commands.push(Command::empty("InitializeNetProvider"));
                        events.push(JoinEvent::Status("Connecting to Battle.net…".into()));
                    }
                    Provider::Initializing(asked) if now.saturating_sub(asked) >= ONLINE_SECONDS => {
                        events.push(self.fail("Battle.net did not confirm you are online. Open Multiplayer > Custom Games in Warcraft III, then retry Join.", false));
                        self.provider = Provider::Unknown;
                    }
                    Provider::Initializing(_) if now.saturating_sub(self.last_probe) >= PROBE_SECONDS => {
                        self.last_probe = now;
                        commands.push(Command::empty("GetGameList"));
                    }
                    _ => {}
                }
            }
            Stage::Sent(since) if now.saturating_sub(since) >= ANSWER_SECONDS => {
                events.push(self.fail("No answer from Warcraft III to the join.", false));
            }
            Stage::Downloading { since, last_event }
                if now.saturating_sub(since) >= DOWNLOAD_SECONDS
                    || now.saturating_sub(last_event) >= DOWNLOAD_IDLE_SECONDS =>
            {
                events.push(self.fail("Warcraft III stopped reporting the map download or the download timed out. Dismiss any in-game message before trying another room.", false));
            }
            Stage::FinishingDownload(since) if now.saturating_sub(since) >= POST_DOWNLOAD_SECONDS => {
                events.push(self.fail("The map download dialog closed, but Warcraft III did not confirm the join. The room may be full or have started. Dismiss any in-game message before trying another room.", false));
            }
            _ => {}
        }
        (commands, events)
    }
}

pub enum JoinControl {
    Join(JoinTarget),
    /// Say something in the joined lobby's chat.
    Chat(String),
    /// Leave the joined lobby (for example to host instead).
    Leave,
    Stop,
}

/// Background worker that watches the game and joins rooms on request.
pub struct Joiner {
    commands: Sender<JoinControl>,
    events: Receiver<JoinEvent>,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for Joiner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Joiner")
    }
}

impl Joiner {
    pub fn start() -> Result<Self, String> {
        // The player plays in the joined lobby: the game is only hidden (and muted)
        // between matches, and only with "W3 in background" on.
        background::KEEP_VISIBLE.store(true, Ordering::SeqCst);
        background::SHOW_GAME.store(false, Ordering::SeqCst);
        let (commands, rx) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        thread::Builder::new()
            .name("ghost-joining".into())
            .spawn(move || run(&rx, &tx, &cancelled))
            .map_err(|_| "The join worker could not be started.")?;
        Ok(Self { commands, events, stop })
    }

    pub fn join(&self, target: JoinTarget) {
        let _ = self.commands.send(JoinControl::Join(target));
    }

    pub fn chat(&self, text: String) {
        let _ = self.commands.send(JoinControl::Chat(text));
    }

    pub fn leave(&self) {
        let _ = self.commands.send(JoinControl::Leave);
    }

    pub fn receive(&self) -> Option<JoinEvent> {
        self.events.try_recv().ok()
    }
}

impl Drop for Joiner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.commands.send(JoinControl::Stop);
    }
}

struct Connected {
    client: Client,
    flow: Flow,
    pid: u32,
    /// Hides the game between matches when "W3 in background" is on.
    window: Option<background::Background>,
    /// Last roster reported to the launcher.
    lobby: Option<crate::hosting::Snapshot>,
    own_name: Option<String>,
    roster_asked: Instant,
    /// The results screen of this match was closed already.
    score_closed: bool,
    /// When it was last asked to close, and how many times.
    score_closed_at: Option<Instant>,
    score_tries: u8,
    /// Brought to the front for this match already.
    focused: bool,
    hide_error: Option<String>,
}

impl Connected {
    fn new(client: Client, flow: Flow, pid: u32) -> Self {
        Self {
            client,
            flow,
            pid,
            window: background::Background::attach(pid).ok(),
            lobby: None,
            own_name: None,
            roster_asked: Instant::now(),
            score_closed: false,
            score_closed_at: None,
            score_tries: 0,
            focused: false,
            hide_error: None,
        }
    }

    /// Roster, chat and results screen handling for one game event.
    fn observe(&mut self, event: &Value, tx: &Sender<JoinEvent>, commands: &mut Vec<Command>) {
        let payload = &event["payload"];
        match event["messageType"].as_str() {
            Some("GameLobbySetup") => {
                if let Ok(lobby) = serde_json::from_value::<Lobby>(payload.clone())
                    && !crate::recovery::incomplete_lobby(&lobby)
                    && !lobby.lobby_name.trim().is_empty()
                    && let Some(me) = lobby.local().filter(|me| me.slot_status == 2)
                {
                    if !me.name.trim().is_empty() {
                        self.own_name = Some(me.name.clone());
                    }
                    let snapshot = crate::hosting::summarize(&lobby, false, false);
                    if self.lobby.as_ref() != Some(&snapshot) {
                        self.lobby = Some(snapshot.clone());
                        let _ = tx.send(JoinEvent::Lobby(Some(snapshot)));
                    }
                }
            }
            Some("ChatMessage") if payload["message"]["source"] == "gameChat" => {
                if let (Some(sender), Some(text)) = (
                    payload["message"]["sender"].as_str(),
                    payload["message"]["content"].as_str(),
                ) {
                    let base = |name: &str| name.split('#').next().unwrap_or(name).to_owned();
                    let own = self
                        .own_name
                        .as_deref()
                        .is_some_and(|me| me == sender || base(me) == base(sender));
                    let _ = tx.send(JoinEvent::Chat {
                        sender: sender.to_owned(),
                        text: text.to_owned(),
                        own,
                    });
                }
            }
            Some("SetGlueScreen") => match payload["screen"].as_str() {
                // In the background, nobody is there to close the results screen.
                Some("SCORE_SCREEN")
                    if !self.score_closed
                        && background::RUN_IN_BACKGROUND.load(Ordering::SeqCst) =>
                {
                    self.score_closed = true;
                    self.score_closed_at = Some(Instant::now());
                    self.score_tries = 1;
                    commands.push(Command::empty("ScoreScreenClose"));
                    let _ = tx.send(JoinEvent::Status(
                        "Match finished · results closed, Warcraft III back in the background".into(),
                    ));
                }
                Some("LOADING_SCREEN") => self.score_closed = false,
                _ => {}
            },
            _ => {}
        }
    }

    /// Every loop: roster refresh, roster cleared after leaving, window visibility.
    fn housekeeping(&mut self, tx: &Sender<JoinEvent>, commands: &mut Vec<Command>) {
        let in_lobby = matches!(self.flow.place(), Place::Lobby(_));
        if !in_lobby && self.lobby.take().is_some() {
            let _ = tx.send(JoinEvent::Lobby(None));
        }
        if in_lobby && self.roster_asked.elapsed() >= Duration::from_secs(3) {
            self.roster_asked = Instant::now();
            commands.push(Command::empty("SendGameLobbySetup"));
        }
        // The game sometimes ignores the first close and stays on the (hidden) results
        // screen: ask again, a few times.
        if self.flow.score && self.score_closed && background::RUN_IN_BACKGROUND.load(Ordering::SeqCst) {
            if self.score_tries < SCORE_CLOSE_TRIES
                && self.score_closed_at.is_some_and(|at| at.elapsed() >= SCORE_CLOSE_RETRY)
            {
                self.score_tries += 1;
                self.score_closed_at = Some(Instant::now());
                commands.push(Command::empty("ScoreScreenClose"));
                let _ = tx.send(JoinEvent::Status(format!(
                    "Results screen still open · closing it again ({}/{SCORE_CLOSE_TRIES})",
                    self.score_tries
                )));
            }
        } else if !self.flow.score {
            self.score_closed = false;
            self.score_closed_at = None;
            self.score_tries = 0;
        }
        let in_match = self.flow.in_match();
        background::SHOW_GAME.store(in_match, Ordering::SeqCst);
        if let Some(window) = &mut self.window {
            match window.hide() {
                Ok(()) => self.hide_error = None,
                Err(error) if self.hide_error.as_deref() != Some(error.as_str()) => {
                    let _ = tx.send(JoinEvent::Status(format!("W3 in background · {error}")));
                    self.hide_error = Some(error);
                }
                Err(_) => {}
            }
        }
        if !in_match {
            self.focused = false;
        } else if !self.focused && background::RUN_IN_BACKGROUND.load(Ordering::SeqCst) {
            // The game was hidden until now: bring it forward once it reappears.
            self.focused = true;
            let pid = self.pid;
            let _ = thread::Builder::new().name("ghost-join-focus".into()).spawn(move || {
                thread::sleep(Duration::from_millis(800));
                for _ in 0..10 {
                    match crate::end_panel::focus(pid) {
                        Ok(_) => return,
                        Err(_) => thread::sleep(Duration::from_millis(500)),
                    }
                }
            });
        }
    }
}

/// One chat line for the lobby: no control characters, at most 240 bytes, and a leading
/// slash is kept as text (it would run a native chat command).
fn chat_text(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim();
    let mut end = clean.len().min(240);
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    let line = &clean[..end];
    if line.starts_with('/') { format!(" {line}") } else { line.to_owned() }
}

/// Tells the launcher when the results screen opens or goes away.
fn report_score(tx: &Sender<JoinEvent>, reported: &mut bool, score: bool) {
    if *reported != score {
        *reported = score;
        let _ = tx.send(JoinEvent::Results(score));
    }
}

fn send_all(client: &mut Client, commands: Vec<Command>) -> Result<(), ()> {
    for command in commands {
        client.send(command.message, command.payload).map_err(|_| ())?;
    }
    Ok(())
}

fn run(rx: &Receiver<JoinControl>, tx: &Sender<JoinEvent>, stop: &AtomicBool) {
    let started = Instant::now();
    let clock = || started.elapsed().as_secs();
    let expected = crate::config::Config::default().expected_version;
    let mut launcher = background::LauncherLaunch::default();
    let mut launched: Option<background::Background> = None;
    let mut launch_since: Option<Instant> = None;
    let mut fresh = false;
    let mut pending: Option<JoinTarget> = None;
    let mut connected: Option<Connected> = None;
    let mut next_probe = Instant::now();
    let mut reported = None;
    let mut reported_score = false;
    let emit = |event: JoinEvent| {
        let _ = tx.send(event);
    };
    let report = |place: &Place, reported: &mut Option<Place>| {
        if reported.as_ref() != Some(place) {
            *reported = Some(place.clone());
            let _ = tx.send(JoinEvent::Place(place.clone()));
        }
    };
    while !stop.load(Ordering::SeqCst) {
        loop {
            match rx.try_recv() {
                Ok(JoinControl::Stop) | Err(mpsc::TryRecvError::Disconnected) => return,
                Ok(JoinControl::Chat(text)) => {
                    if let Some(c) = &mut connected
                        && matches!(c.flow.place(), Place::Lobby(_))
                    {
                        let text = chat_text(&text);
                        if !text.is_empty()
                            && send_all(&mut c.client, vec![Command::new("SendGameChatMessage", json!({"content": text}))]).is_err()
                        {
                            if let Some(e) = c.flow.lost() {
                                emit(e);
                            }
                            connected = None;
                        }
                    } else {
                        emit(JoinEvent::Status("Chat is only available in a lobby.".into()));
                    }
                }
                Ok(JoinControl::Leave) => {
                    if let Some(c) = &mut connected {
                        let commands = c.flow.leave();
                        if !commands.is_empty() {
                            emit(JoinEvent::Status("Leaving the lobby…".into()));
                        }
                        if send_all(&mut c.client, commands).is_err() {
                            if let Some(e) = c.flow.lost() {
                                emit(e);
                            }
                            connected = None;
                        }
                    }
                }
                Ok(JoinControl::Join(target)) => match &mut connected {
                    Some(c) => {
                        let (commands, events) = c.flow.request(target, clock());
                        events.into_iter().for_each(emit);
                        if send_all(&mut c.client, commands).is_err() {
                            if let Some(e) = c.flow.lost() {
                                emit(e);
                            }
                            connected = None;
                        }
                    }
                    None => {
                        if let Some(old) = pending.replace(target) {
                            emit(JoinEvent::Failed { id: old.id, reason: "Replaced by another join.".into(), permanent: false });
                        }
                        next_probe = Instant::now();
                    }
                },
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if let Some(c) = &mut connected {
            let now = clock();
            let received = c.client.receive_with_timeout(Duration::from_millis(100));
            let (mut commands, events) = match received {
                Ok(Some(event)) if !event.is_null() => {
                    let output = c.flow.on_event(&event, now);
                    let mut extra = Vec::new();
                    c.observe(&event, tx, &mut extra);
                    (output.0.into_iter().chain(extra).collect(), output.1)
                }
                Ok(_) => c.flow.tick(now),
                Err(_) => {
                    if let Some(e) = c.flow.lost() {
                        emit(e);
                    }
                    if c.lobby.is_some() {
                        emit(JoinEvent::Lobby(None));
                    }
                    connected = None;
                    report(&Place::Unknown, &mut reported);
                    report_score(tx, &mut reported_score, false);
                    next_probe = Instant::now() + Duration::from_secs(2);
                    continue;
                }
            };
            let joined = events.iter().any(|e| matches!(e, JoinEvent::Joined { .. }));
            events.into_iter().for_each(emit);
            // In the background the game stays hidden until the match starts.
            if joined && !background::RUN_IN_BACKGROUND.load(Ordering::SeqCst) {
                let _ = crate::end_panel::focus(c.pid);
            }
            c.housekeeping(tx, &mut commands);
            if send_all(&mut c.client, commands).is_err() {
                if let Some(e) = c.flow.lost() {
                    emit(e);
                }
                connected = None;
                continue;
            }
            let place = c.flow.place().clone();
            report(&place, &mut reported);
            report_score(tx, &mut reported_score, c.flow.score);
            continue;
        }
        // Not connected: look for the game, start it when a join is waiting.
        report_score(tx, &mut reported_score, false);
        if Instant::now() < next_probe {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        next_probe = Instant::now() + Duration::from_secs(if pending.is_some() { 1 } else { 3 });
        let deadline = Instant::now() + Duration::from_secs(5);
        let _ = launcher.poll(stop, deadline);
        if launched.as_ref().is_some_and(|game| !game.running()) {
            launched = None;
        }
        match discovery::discover() {
            Ok(endpoint) => {
                if endpoint.version.as_deref() != Some(expected.as_str()) {
                    report(&Place::Unknown, &mut reported);
                    if let Some(target) = pending.take() {
                        emit(JoinEvent::Failed {
                            id: target.id,
                            reason: "This Warcraft III build has not been verified yet.".into(),
                            permanent: true,
                        });
                    }
                    next_probe = Instant::now() + Duration::from_secs(30);
                    continue;
                }
                let Ok(mut client) = Client::connect(&endpoint) else {
                    report(&Place::Unknown, &mut reported);
                    continue;
                };
                let now = clock();
                let (mut flow, mut commands) = Flow::new(fresh, now);
                fresh = false;
                launch_since = None;
                launcher.complete();
                if let Some(target) = pending.take() {
                    let (more, events) = flow.request(target, now);
                    commands.extend(more);
                    events.into_iter().for_each(emit);
                }
                if send_all(&mut client, commands).is_ok() {
                    report(flow.place(), &mut reported);
                    connected = Some(Connected::new(client, flow, endpoint.pid));
                }
            }
            Err(DiscoveryError::NotRunning) => {
                report(&Place::NoGame, &mut reported);
                fresh = true;
                if pending.is_some() && launch_since.is_none() {
                    emit(JoinEvent::Status("Starting Warcraft III through Battle.net…".into()));
                    launch_since = Some(Instant::now());
                    let deadline = Instant::now() + Duration::from_secs(LAUNCH_SECONDS);
                    match background::launch(&mut launcher, stop, deadline) {
                        Ok(game) => launched = game,
                        Err(error) => {
                            launch_since = None;
                            if let Some(target) = pending.take() {
                                emit(JoinEvent::Failed { id: target.id, reason: error, permanent: true });
                            }
                        }
                    }
                } else if launch_since.is_some() {
                    let deadline = Instant::now() + Duration::from_secs(5);
                    let _ = launcher.retry_if_needed(launched.is_none(), stop, deadline);
                }
            }
            Err(DiscoveryError::NoEndpoint) => {
                report(&Place::Unknown, &mut reported);
                fresh = true;
            }
            Err(DiscoveryError::Ambiguous) => {
                report(&Place::Unknown, &mut reported);
                if let Some(target) = pending.take() {
                    emit(JoinEvent::Failed {
                        id: target.id,
                        reason: "More than one Warcraft III is running; close the extra one.".into(),
                        permanent: true,
                    });
                }
            }
            Err(error) => {
                report(&Place::Unknown, &mut reported);
                if let Some(target) = pending.take() {
                    emit(JoinEvent::Failed { id: target.id, reason: error.to_string(), permanent: true });
                }
            }
        }
        if launch_since.is_some_and(|at| at.elapsed() >= Duration::from_secs(LAUNCH_SECONDS)) {
            launch_since = None;
            if let Some(target) = pending.take() {
                emit(JoinEvent::Failed {
                    id: target.id,
                    reason: "Warcraft III did not start in time.".into(),
                    permanent: false,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, payload: Value) -> Value {
        json!({"messageType": kind, "payload": payload})
    }

    fn names(commands: &[Command]) -> Vec<&'static str> {
        commands.iter().map(|c| c.message).collect()
    }

    fn target() -> JoinTarget {
        JoinTarget { id: 7, room: "ds mixx".into() }
    }

    fn online_list() -> Value {
        ev("GameList", json!({"games":[{"id":1,"name":"ds mixx","region":"eu","currentPlayers":1,"maxPlayers":6}]}))
    }

    fn lobby(name: &str, host: bool) -> Value {
        ev("GameLobbySetup", json!({"isHost":host,"lobbyName":name,"mapData":{"mapPath":"Maps/x.w3x"},
            "players":[{"slot":0,"slotStatus":2,"slotType":0,"team":0,"isSelf":true,"isObserver":false,
                        "teamChangeEnabled":true,"name":"Me#1","id":5}]}))
    }

    #[test]
    fn joins_only_after_menu_and_online_evidence() {
        let (mut flow, first) = Flow::new(false, 0);
        assert_eq!(names(&first), ["SendGameLobbySetup", "SendGameListing", "GetGameList"]);
        let (commands, _) = flow.request(target(), 0);
        assert!(commands.is_empty(), "no menu evidence yet");
        assert_eq!(names(&flow.on_event(&online_list(), 1).0), ["SendGameListing", "GetGameList"]);
        let mut unrelated = online_list();
        unrelated["payload"]["games"][0]["name"] = json!("another room");
        assert!(flow.on_event(&unrelated, 1).0.is_empty());
        let (commands, events) = flow.on_event(&online_list(), 2);
        assert_eq!(names(&commands), ["JoinGameByGameName"]);
        assert_eq!(commands[0].payload["gameName"], "ds mixx");
        assert_eq!(commands[0].payload["gamePass"], "");
        assert!(matches!(&events[0], JoinEvent::Status(s) if s.contains("ds mixx")));
        let (_, events) = flow.on_event(&lobby("ds mixx", false), 3);
        assert_eq!(events, [JoinEvent::Joined { id: 7, lobby: "ds mixx".into() }]);
        assert_eq!(flow.place(), &Place::Lobby("ds mixx".into()));
        assert!(!flow.joining());
    }

    #[test]
    fn an_empty_list_or_fresh_client_asks_battle_net_first() {
        for fresh in [false, true] {
            let (mut flow, _) = Flow::new(fresh, 0);
            flow.request(target(), 0);
            let list = if fresh { online_list() } else { ev("GameList", json!({"games":[]})) };
            let (commands, _) = flow.on_event(&list, 1);
            assert_eq!(names(&commands), ["InitializeNetProvider"]);
            let (commands, _) = flow.on_event(&ev("OnNetProviderInitialized", json!({"message":{"isOnline":true}})), 2);
            assert_eq!(names(&commands), ["SendGameListing", "GetGameList"]);
            assert_eq!(names(&flow.on_event(&online_list(), 3).0), ["JoinGameByGameName"]);
        }
        let (mut flow, _) = Flow::new(false, 0);
        flow.request(target(), 0);
        flow.on_event(&ev("GameList", json!({"games":[]})), 1);
        let (_, events) = flow.on_event(&ev("LoggedOut", json!({})), 2);
        assert!(matches!(&events[0], JoinEvent::Failed { permanent: true, .. }));
    }

    #[test]
    fn a_native_listing_can_finish_initialization_without_a_callback() {
        for fresh in [false, true] {
            let (mut flow, _) = Flow::new(fresh, 0);
            flow.request(target(), 0);
            let (commands, _) = flow.on_event(&ev("SetGlueScreen", json!({"screen":"MAIN_MENU"})), 1);
            assert_eq!(names(&commands), ["InitializeNetProvider"]);
            let (commands, events) = flow.on_event(&ev("OnNetProviderChanged", json!({"providerId":"LAN"})), 2);
            assert!(commands.is_empty() && events.is_empty());
            assert_eq!(names(&flow.tick(1 + PROBE_SECONDS).0), ["GetGameList"]);
            assert!(flow.on_event(&ev("GameList", json!({"games":[]})), 7).0.is_empty());
            assert_eq!(names(&flow.on_event(&online_list(), 8).0), ["SendGameListing", "GetGameList"]);
            assert_eq!(names(&flow.on_event(&online_list(), 9).0), ["JoinGameByGameName"]);
            assert!(flow.on_event(&online_list(), 10).0.is_empty(), "do not send a second join");
        }
    }

    #[test]
    fn never_joins_from_a_lobby_or_a_match() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&lobby("My game", true), 0);
        let (commands, events) = flow.request(target(), 1);
        assert!(commands.is_empty());
        assert!(matches!(&events[0], JoinEvent::Failed { reason, .. } if reason.contains("My game")));

        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&online_list(), 0);
        flow.on_event(&ev("SetGlueScreen", json!({"screen":"LOADING_SCREEN"})), 1);
        let (commands, events) = flow.request(target(), 2);
        assert!(commands.is_empty());
        assert!(matches!(&events[0], JoinEvent::Failed { reason, .. } if reason.contains("match")));
        // Back at the menu: allowed again.
        flow.on_event(&ev("SetGlueScreen", json!({"screen":"MAIN_MENU"})), 3);
        let (commands, _) = flow.request(target(), 4);
        assert_eq!(names(&commands), ["SendGameListing", "GetGameList"]);
        assert_eq!(names(&flow.on_event(&online_list(), 5).0), ["JoinGameByGameName"]);
    }

    #[test]
    fn signed_in_without_the_room_times_out_without_joining() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&online_list(), 0);
        flow.request(target(), 0);
        assert!(flow.on_event(&ev("GameList", json!({"games":[]})), 1).0.is_empty());
        assert_eq!(names(&flow.tick(PROBE_SECONDS).0), ["GetGameList"]);
        let (commands, events) = flow.tick(LISTING_SECONDS);
        assert!(commands.is_empty());
        assert!(matches!(&events[0], JoinEvent::Failed { reason, .. } if reason.contains("did not list")));
    }

    #[test]
    fn a_silent_client_is_probed_and_finally_given_up() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.request(target(), 0);
        assert!(flow.tick(2).0.is_empty());
        assert_eq!(names(&flow.tick(5).0), ["GetGameList"]);
        let (_, events) = flow.tick(READY_SECONDS);
        assert!(matches!(&events[0], JoinEvent::Failed { reason, .. } if reason.contains("menu")));
    }

    #[test]
    fn game_answers_end_the_attempt_with_a_reason() {
        for (kind, words) in [
            ("GameSearchGameNotFound", "not found"),
            ("GameSearchFailedToJoinGame", "could not join"),
            ("RequestForPassword", "password"),
            ("FailDownloadModal", "download"),
        ] {
            let (mut flow, _) = Flow::new(false, 0);
            flow.on_event(&online_list(), 0);
            flow.request(target(), 0);
            assert_eq!(names(&flow.on_event(&online_list(), 0).0), ["JoinGameByGameName"]);
            if kind == "FailDownloadModal" {
                flow.on_event(&ev("ShowDownloadModal", json!({})), 1);
            }
            let (_, events) = flow.on_event(&ev(kind, json!({})), 2);
            assert!(matches!(&events[0], JoinEvent::Failed { id: 7, reason, permanent: false } if reason.contains(words)), "{kind}");
            assert!(!flow.joining());
        }
        // No answer at all.
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&online_list(), 0);
        flow.request(target(), 0);
        assert_eq!(names(&flow.on_event(&online_list(), 0).0), ["JoinGameByGameName"]);
        assert!(flow.tick(ANSWER_SECONDS - 1).1.is_empty());
        assert!(matches!(&flow.tick(ANSWER_SECONDS).1[0], JoinEvent::Failed { .. }));
        // A download extends the wait.
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&online_list(), 0);
        flow.request(target(), 0);
        assert_eq!(names(&flow.on_event(&online_list(), 0).0), ["JoinGameByGameName"]);
        flow.on_event(&ev("ProgressDownloadModal", json!({})), 1);
        assert!(flow.tick(30).1.is_empty());
        assert!(flow.joining());
    }

    fn downloading_flow() -> Flow {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&online_list(), 0);
        flow.request(target(), 0);
        flow.on_event(&online_list(), 1);
        flow.on_event(&ev("ShowDownloadModal", json!({})), 2);
        flow
    }

    #[test]
    fn closed_download_can_join_or_fail_without_waiting_five_minutes() {
        let mut flow = downloading_flow();
        let (_, events) = flow.on_event(&ev("HideDownloadModal", json!({})), 3);
        assert!(matches!(&events[..], [JoinEvent::Status(_)]));
        let (_, events) = flow.on_event(&lobby("ds mixx", false), 4);
        assert!(matches!(&events[..], [JoinEvent::Joined { id: 7, .. }]));

        let mut flow = downloading_flow();
        flow.on_event(&ev("HideDownloadModal", json!({})), 3);
        let (_, events) = flow.on_event(&ev("GameSearchFailedToJoinGame", json!({})), 4);
        assert!(matches!(&events[..], [JoinEvent::Failed { id: 7, .. }]));
        assert!(!flow.joining());

        let mut flow = downloading_flow();
        flow.on_event(&ev("HideDownloadModal", json!({})), 3);
        flow.on_event(&ev("HideDownloadModal", json!({})), 8);
        assert!(flow.tick(3 + POST_DOWNLOAD_SECONDS - 1).1.is_empty());
        let (_, events) = flow.tick(3 + POST_DOWNLOAD_SECONDS);
        assert!(matches!(&events[..], [JoinEvent::Failed { id: 7, .. }]));
        assert!(!flow.joining());
    }

    #[test]
    fn download_activity_extends_the_idle_deadline() {
        let mut flow = downloading_flow();
        flow.on_event(&ev("ProgressDownloadModal", json!({"downloadPercentage": 50})), 30);
        assert!(flow.tick(30 + DOWNLOAD_IDLE_SECONDS - 1).1.is_empty());
        let (_, events) = flow.tick(30 + DOWNLOAD_IDLE_SECONDS);
        assert!(matches!(&events[..], [JoinEvent::Failed { id: 7, .. }]));
        assert!(!flow.joining());
    }

    #[test]
    fn the_flow_knows_when_the_results_screen_is_open() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&ev("SetGlueScreen", json!({"screen": "LOADING_SCREEN"})), 1);
        assert!(flow.in_match() && !flow.score);
        flow.on_event(&ev("SetGlueScreen", json!({"screen": "SCORE_SCREEN"})), 2);
        assert_eq!(flow.place(), &Place::InGame);
        assert!(flow.score && !flow.in_match(), "the results screen is not a running match");
        flow.on_event(&ev("SetGlueScreen", json!({"screen": "MAIN_MENU"})), 3);
        assert!(!flow.score);
        assert_eq!(flow.place(), &Place::Menu);
    }

    #[test]
    fn report_score_sends_only_changes() {
        let (tx, rx) = mpsc::channel();
        let mut reported = false;
        report_score(&tx, &mut reported, false);
        report_score(&tx, &mut reported, true);
        report_score(&tx, &mut reported, true);
        report_score(&tx, &mut reported, false);
        let events: Vec<JoinEvent> = rx.try_iter().collect();
        assert_eq!(events, [JoinEvent::Results(true), JoinEvent::Results(false)]);
    }

    #[test]
    fn joining_from_someone_elses_lobby_leaves_it_first() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&online_list(), 0);
        flow.on_event(&lobby("Other room", false), 1);
        assert_eq!(names(&flow.leave()), ["LeaveGame"]);
        let (commands, events) = flow.request(target(), 2);
        assert_eq!(names(&commands), ["LeaveGame"]);
        assert!(matches!(&events[0], JoinEvent::Status(s) if s.contains("Other room")));
        // Waiting for the game to leave: nothing is sent again.
        assert!(flow.tick(3).0.is_empty());
        let (commands, _) = flow.on_event(&ev("MultiplayerGameLeave", json!({})), 4);
        assert_eq!(flow.place(), &Place::Menu);
        assert_eq!(names(&commands), ["SendGameListing", "GetGameList"]);
        assert_eq!(names(&flow.on_event(&online_list(), 6).0), ["JoinGameByGameName"]);

        // Already in the requested room, or the game never leaves: a clear failure.
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&lobby("ds mixx", false), 0);
        let (_, events) = flow.request(target(), 1);
        assert!(matches!(&events[0], JoinEvent::Failed { reason, .. } if reason.contains("already")));
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&lobby("Other room", false), 0);
        flow.request(target(), 1);
        let (_, events) = flow.tick(1 + ANSWER_SECONDS);
        assert!(matches!(&events[0], JoinEvent::Failed { reason, .. } if reason.contains("did not leave")));
        // Your own hosted lobby is never left.
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&lobby("My game", true), 0);
        assert!(flow.leave().is_empty());
    }

    #[test]
    fn launcher_chat_is_bounded_and_never_a_command() {
        assert_eq!(chat_text("  hi\n there "), "hi there");
        assert_eq!(chat_text("/w Bob hi"), " /w Bob hi");
        assert!(chat_text(&"é".repeat(300)).len() <= 240);
    }

    #[test]
    fn the_results_screen_is_not_part_of_the_match() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&ev("SetGlueScreen", json!({"screen":"LOADING_SCREEN"})), 0);
        assert!(flow.in_match());
        flow.on_event(&ev("SetGlueScreen", json!({"screen":"SCORE_SCREEN"})), 1);
        assert_eq!(flow.place(), &Place::InGame);
        assert!(!flow.in_match());
        flow.on_event(&ev("SetGlueScreen", json!({"screen":"CUSTOM_LOBBIES"})), 2);
        assert!(!flow.in_match());
    }

    #[test]
    fn leaving_the_lobby_returns_to_the_menu() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&lobby("Someone's", false), 0);
        flow.on_event(&ev("MultiplayerGameLeave", json!({})), 1);
        assert_eq!(flow.place(), &Place::Menu);
        assert!(flow.lost().is_none());
    }
}
