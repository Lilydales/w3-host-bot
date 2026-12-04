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
/// Seconds to start Warcraft III through Battle.net.
const LAUNCH_SECONDS: u64 = 150;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinEvent {
    Place(Place),
    Status(String),
    Joined { id: u64, lobby: String },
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
        self.attempt = Some(Attempt { target, stage: Stage::Ready(now), listing_since: None, room_listed: false });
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
                Some("LOADING_SCREEN" | "SCORE_SCREEN") => self.place = Place::InGame,
                Some(screen) if MENUS.contains(&screen) => {
                    self.menu_seen = true;
                    self.place = Place::Menu;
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
                match &self.place {
                    Place::Lobby(name) => {
                        let reason = format!("You are already in the lobby \"{name}\".");
                        events.push(self.fail(&reason, false));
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
                        "Warcraft III did not list this room. Open Multiplayer > Custom Games, then retry Join if the room is still present."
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
                                "Warcraft III did not list this room. Open Multiplayer > Custom Games, then retry Join if the room is still present.",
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
        // The player plays in the joined lobby: never hide or mute the game.
        background::KEEP_VISIBLE.store(true, Ordering::SeqCst);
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
            let (commands, events) = match received {
                Ok(Some(event)) if !event.is_null() => c.flow.on_event(&event, now),
                Ok(_) => c.flow.tick(now),
                Err(_) => {
                    if let Some(e) = c.flow.lost() {
                        emit(e);
                    }
                    connected = None;
                    report(&Place::Unknown, &mut reported);
                    next_probe = Instant::now() + Duration::from_secs(2);
                    continue;
                }
            };
            let joined = events.iter().any(|e| matches!(e, JoinEvent::Joined { .. }));
            events.into_iter().for_each(emit);
            if joined {
                let _ = crate::end_panel::focus(c.pid);
            }
            if send_all(&mut c.client, commands).is_err() {
                if let Some(e) = c.flow.lost() {
                    emit(e);
                }
                connected = None;
                continue;
            }
            let place = c.flow.place().clone();
            report(&place, &mut reported);
            continue;
        }
        // Not connected: look for the game, start it when a join is waiting.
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
                    connected = Some(Connected { client, flow, pid: endpoint.pid });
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
    fn leaving_the_lobby_returns_to_the_menu() {
        let (mut flow, _) = Flow::new(false, 0);
        flow.on_event(&lobby("Someone's", false), 0);
        flow.on_event(&ev("MultiplayerGameLeave", json!({})), 1);
        assert_eq!(flow.place(), &Place::Menu);
        assert!(flow.lost().is_none());
    }
}
