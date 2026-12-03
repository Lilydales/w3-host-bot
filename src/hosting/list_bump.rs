//! "List refresh": close one empty slot and open it again, so Warcraft III re-lists
//! the lobby in the custom game list (the trick hosts do by hand).
//!
//! Safety rules, all checked against a roster fetched just before acting:
//! - only an **open, empty** player slot that the host may change, never a player,
//!   computer, observer or the host's own slot;
//! - only when at least two player slots are open, so the lobby never looks full
//!   (nothing can auto-start because of it) and a joiner always has a slot;
//! - the **highest-numbered** open slot is used, because joiners take the first open
//!   slot; this keeps the short close away from where players are arriving;
//! - only in a public lobby (private games are not listed), with no kick, slot edit or
//!   start in progress, and after the roster has been quiet for the whole interval;
//! - the slot is reopened as soon as the game confirms it closed. If the game does not
//!   confirm in time, it is retried, and a slot this feature closed is reopened later
//!   (also after a reconnect) if the same lobby is still open.
use super::kick::{Refresh, RefreshGate};
use crate::protocol::{Command, Lobby, OBSERVER_TEAM, Player};
use serde_json::json;

/// Seconds to wait for the game to confirm a close or an open before retrying.
const CONFIRM_SECONDS: u64 = 4;
/// Open attempts before giving up and telling the host.
const OPEN_TRIES: u8 = 3;
/// Smallest allowed interval (also enforced by the settings validation).
pub const MIN_INTERVAL: u64 = 30;

#[derive(Debug, Default)]
enum Stage {
    #[default]
    Idle,
    /// Waiting for a fresh roster before choosing the slot.
    Check(RefreshGate),
    Closing { slot: u8, since: u64 },
    Opening { slot: u8, since: u64, tries: u8 },
}

#[derive(Debug, Default)]
pub(super) struct ListBump {
    stage: Stage,
    /// Who is in the lobby; a change (join/leave) restarts the quiet time.
    people: String,
    lobby: String,
    quiet_since: u64,
    last_bump: u64,
    /// A slot this feature closed and has not seen open again: (lobby name, slot).
    reopen: Option<(String, u8)>,
    /// Refreshes done in the current lobby (only the first one is logged).
    done: u32,
}

fn player_slot(p: &Player) -> bool {
    !p.is_observer && p.team != OBSERVER_TEAM
}

fn open_player_slots(lobby: &Lobby) -> usize {
    lobby
        .players
        .iter()
        .filter(|p| player_slot(p) && p.slot_status == 0)
        .count()
}

/// The slot to close: highest-numbered open, empty, changeable player slot,
/// and only when at least two player slots are open.
pub(super) fn pick_slot(lobby: &Lobby) -> Option<u8> {
    if open_player_slots(lobby) < 2 {
        return None;
    }
    lobby
        .players
        .iter()
        .filter(|p| {
            player_slot(p)
                && p.slot_status == 0
                && p.slot_type == 0
                && !p.is_self
                && p.slot_type_change_enabled
        })
        .map(|p| p.slot)
        .max()
}

fn status_of(lobby: &Lobby, slot: u8) -> Option<u8> {
    lobby.players.iter().find(|p| p.slot == slot).map(|p| p.slot_status)
}

fn people(lobby: &Lobby) -> String {
    lobby
        .players
        .iter()
        .filter(|p| p.slot_status == 2)
        .map(|p| format!("{}:{:?}:{};", p.slot, p.id, p.name))
        .collect()
}

fn close(slot: u8) -> Vec<Command> {
    vec![
        Command::new("CloseSlot", json!({"slot":slot})),
        Command::empty("SendGameLobbySetup"),
    ]
}

fn open(slot: u8) -> Vec<Command> {
    vec![
        Command::new("OpenSlot", json!({"slot":slot})),
        Command::empty("SendGameLobbySetup"),
    ]
}

/// What the controller knows this tick.
pub(super) struct Inputs<'a> {
    /// Seconds between refreshes; 0 = off.
    pub interval: u64,
    pub lobby: Option<&'a Lobby>,
    /// The engine is in the plain lobby phase (no countdown, start or recovery).
    pub lobby_phase: bool,
    pub public: bool,
    /// A `GameLobbySetup` arrived this tick.
    pub roster: bool,
    /// No kick, slot edit or start is in progress, and no event is waiting.
    pub idle: bool,
    /// The host identity is confirmed for this lobby.
    pub ready: bool,
    pub now: u64,
}

impl ListBump {
    /// After a reconnect: forget the step in progress but remember a slot to reopen.
    pub fn reconnected(&mut self) {
        if let Stage::Closing { slot, .. } | Stage::Opening { slot, .. } = self.stage
            && !self.lobby.is_empty()
        {
            self.reopen = Some((self.lobby.clone(), slot));
        }
        self.stage = Stage::Idle;
    }

    pub fn step(&mut self, input: Inputs<'_>) -> (Vec<Command>, Option<String>) {
        let Some(lobby) = input.lobby else {
            // No current roster (stale or gone): remember a closed slot for later.
            self.reconnected();
            return (Vec::new(), None);
        };
        if lobby.lobby_name != self.lobby {
            // A new lobby: a slot closed in the old one does not matter any more.
            if self.reopen.as_ref().is_some_and(|(name, _)| *name != lobby.lobby_name) {
                self.reopen = None;
            }
            self.lobby = lobby.lobby_name.clone();
            self.people = people(lobby);
            self.quiet_since = input.now;
            self.last_bump = input.now;
            self.done = 0;
            self.stage = Stage::Idle;
        }
        let who = people(lobby);
        if who != self.people {
            self.people = who;
            self.quiet_since = input.now;
        }
        if !(input.lobby_phase && input.ready) {
            // Countdown/start/recovery: slots cannot be edited now. Keep a closed slot
            // to reopen if the lobby comes back.
            if let Stage::Closing { slot, .. } | Stage::Opening { slot, .. } = self.stage {
                self.reopen = Some((self.lobby.clone(), slot));
            }
            self.stage = Stage::Idle;
            return (Vec::new(), None);
        }
        // A slot this feature closed earlier and never saw open again.
        if matches!(self.stage, Stage::Idle)
            && let Some((_, slot)) = self.reopen.take()
        {
            if status_of(lobby, slot) == Some(1) {
                self.stage = Stage::Opening { slot, since: input.now, tries: 1 };
                return (
                    open(slot),
                    Some(format!("List refresh · reopening slot {}", slot + 1)),
                );
            }
            return (Vec::new(), None);
        }
        match &mut self.stage {
            Stage::Idle => {
                let quiet = input.now.saturating_sub(self.quiet_since.max(self.last_bump));
                if input.interval == 0
                    || !input.public
                    || !input.idle
                    || quiet < input.interval.max(MIN_INTERVAL)
                    || pick_slot(lobby).is_none()
                {
                    return (Vec::new(), None);
                }
                let mut gate = RefreshGate::default();
                let commands = match gate.advance(false, true, true) {
                    Refresh::Request => vec![Command::empty("SendGameLobbySetup")],
                    _ => Vec::new(),
                };
                self.stage = Stage::Check(gate);
                (commands, None)
            }
            Stage::Check(gate) => match gate.advance(input.roster, input.idle, input.ready) {
                Refresh::Confirm => match pick_slot(lobby) {
                    // Someone joined, a slot was changed, or settings changed meanwhile.
                    Some(slot) if input.public && input.interval > 0 => {
                        self.stage = Stage::Closing { slot, since: input.now };
                        (close(slot), None)
                    }
                    _ => {
                        self.last_bump = input.now;
                        self.stage = Stage::Idle;
                        (Vec::new(), None)
                    }
                },
                Refresh::Request => (vec![Command::empty("SendGameLobbySetup")], None),
                Refresh::Wait => (Vec::new(), None),
            },
            Stage::Closing { slot, since } => {
                let (slot, since) = (*slot, *since);
                match status_of(lobby, slot) {
                    Some(1) => {
                        self.stage = Stage::Opening { slot, since: input.now, tries: 1 };
                        (open(slot), None)
                    }
                    Some(0) if input.now.saturating_sub(since) < CONFIRM_SECONDS => (Vec::new(), None),
                    // Not closed in time, or the slot is no longer empty: stop here.
                    // Nothing to reopen: the game never reported it closed.
                    _ => {
                        self.last_bump = input.now;
                        self.stage = Stage::Idle;
                        (
                            Vec::new(),
                            Some(format!(
                                "List refresh · slot {} was not closed by the game; skipped",
                                slot + 1
                            )),
                        )
                    }
                }
            }
            Stage::Opening { slot, since, tries } => {
                let (slot, since, tries) = (*slot, *since, *tries);
                match status_of(lobby, slot) {
                    Some(0 | 2) => {
                        self.last_bump = input.now;
                        self.stage = Stage::Idle;
                        self.done += 1;
                        let line = (self.done == 1).then(|| {
                            format!(
                                "List refresh · closed and reopened empty slot {} to re-list the lobby",
                                slot + 1
                            )
                        });
                        (Vec::new(), line)
                    }
                    _ if input.now.saturating_sub(since) < CONFIRM_SECONDS => (Vec::new(), None),
                    _ if tries < OPEN_TRIES => {
                        self.stage = Stage::Opening { slot, since: input.now, tries: tries + 1 };
                        (open(slot), None)
                    }
                    _ => {
                        self.last_bump = input.now;
                        self.reopen = Some((self.lobby.clone(), slot));
                        self.stage = Stage::Idle;
                        (
                            Vec::new(),
                            Some(format!(
                                "List refresh · slot {} is still closed; open it from the lobby list",
                                slot + 1
                            )),
                        )
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// Direct Strike-like lobby: host observer in slot 6, players 0..5.
    /// `slots[i]` = (status, name) for player slot i.
    fn lobby(name: &str, slots: &[(u8, &str)]) -> Lobby {
        let mut players: Vec<Value> = slots
            .iter()
            .enumerate()
            .map(|(i, (status, who))| {
                let id = if *status == 2 { json!(i) } else { Value::Null };
                let team = i % 2;
                json!({"slot":i,"slotStatus":status,"slotType":0,"team":team,
                       "isSelf":false,"isObserver":false,"teamChangeEnabled":true,
                       "slotTypeChangeEnabled":true,"name":who,"id":id})
            })
            .collect();
        players.push(json!({"slot":6,"slotStatus":2,"slotType":0,"team":24,"isSelf":true,
            "isObserver":true,"teamChangeEnabled":false,"name":"Host#1","id":99}));
        serde_json::from_value(json!({"isHost":true,"lobbyName":name,
            "mapData":{"mapPath":"Maps/Direct Strike.w3x"},"players":players}))
        .unwrap()
    }

    fn input(lobby: &Lobby, roster: bool, now: u64) -> Inputs<'_> {
        Inputs {
            interval: 60,
            lobby: Some(lobby),
            lobby_phase: true,
            public: true,
            roster,
            idle: true,
            ready: true,
            now,
        }
    }

    fn names(commands: &[Command]) -> Vec<String> {
        commands
            .iter()
            .map(|c| match c.payload.get("slot") {
                Some(slot) => format!("{} {slot}", c.message),
                None => c.message.to_owned(),
            })
            .collect()
    }

    const OPEN3: &[(u8, &str)] = &[(2, "A#1"), (2, "B#2"), (2, "C#3"), (0, ""), (0, ""), (0, "")];

    #[test]
    fn picks_the_last_open_player_slot_and_needs_two_open() {
        assert_eq!(pick_slot(&lobby("DS #1", OPEN3)), Some(5));
        let one_open = [(2, "A"), (2, "B"), (2, "C"), (2, "D"), (2, "E"), (0, "")];
        assert_eq!(pick_slot(&lobby("DS #1", &one_open)), None);
        let closed_last = [(2, "A"), (0, ""), (0, ""), (2, "D"), (2, "E"), (1, "")];
        assert_eq!(pick_slot(&lobby("DS #1", &closed_last)), Some(2));
    }

    #[test]
    fn full_cycle_closes_then_reopens_the_same_empty_slot() {
        let mut bump = ListBump::default();
        let open = lobby("DS #1", OPEN3);
        assert!(bump.step(input(&open, true, 0)).0.is_empty()); // new lobby: start quiet time
        assert!(bump.step(input(&open, false, 59)).0.is_empty()); // not yet
        assert_eq!(names(&bump.step(input(&open, false, 60)).0), ["SendGameLobbySetup"]);
        assert!(bump.step(input(&open, false, 60)).0.is_empty()); // waits for the roster
        assert_eq!(
            names(&bump.step(input(&open, true, 61)).0),
            ["CloseSlot 5", "SendGameLobbySetup"]
        );
        let mut closed_slots = OPEN3.to_vec();
        closed_slots[5] = (1, "");
        let closed = lobby("DS #1", &closed_slots);
        assert_eq!(
            names(&bump.step(input(&closed, true, 61)).0),
            ["OpenSlot 5", "SendGameLobbySetup"]
        );
        let (commands, line) = bump.step(input(&open, true, 62));
        assert!(commands.is_empty());
        assert!(line.unwrap().contains("slot 6"));
        // Next one only after another full interval; no second log line.
        assert!(bump.step(input(&open, false, 100)).0.is_empty());
        assert_eq!(names(&bump.step(input(&open, false, 122)).0), ["SendGameLobbySetup"]);
    }

    #[test]
    fn a_join_restarts_the_quiet_time_and_a_full_ish_lobby_is_left_alone() {
        let mut bump = ListBump::default();
        let open = lobby("DS #1", OPEN3);
        bump.step(input(&open, true, 0));
        let mut joined = OPEN3.to_vec();
        joined[3] = (2, "D#4");
        let joined = lobby("DS #1", &joined);
        bump.step(input(&joined, true, 50));
        assert!(bump.step(input(&joined, false, 60)).0.is_empty());
        assert_eq!(names(&bump.step(input(&joined, false, 110)).0), ["SendGameLobbySetup"]);
        // The fresh roster shows only one open slot: do nothing.
        let one_open = lobby("DS #1", &[(2, "A"), (2, "B"), (2, "C"), (2, "D"), (2, "E"), (0, "")]);
        assert!(bump.step(input(&one_open, true, 111)).0.is_empty());
        assert!(bump.step(input(&one_open, false, 500)).0.is_empty());
    }

    #[test]
    fn off_private_busy_or_not_in_lobby_does_nothing() {
        let open = lobby("DS #1", OPEN3);
        for change in 0..4 {
            let mut bump = ListBump::default();
            bump.step(input(&open, true, 0));
            let mut i = input(&open, false, 1000);
            match change {
                0 => i.interval = 0,
                1 => i.public = false,
                2 => i.idle = false,
                _ => i.lobby_phase = false,
            }
            assert!(bump.step(i).0.is_empty(), "case {change}");
        }
    }

    #[test]
    fn a_slot_left_closed_by_a_countdown_or_reconnect_is_reopened_later() {
        let open = lobby("DS #1", OPEN3);
        let mut closed_slots = OPEN3.to_vec();
        closed_slots[5] = (1, "");
        let closed = lobby("DS #1", &closed_slots);
        for how in 0..3 {
            let mut bump = ListBump::default();
            bump.step(input(&open, true, 0));
            bump.step(input(&open, false, 60));
            assert_eq!(names(&bump.step(input(&open, true, 61)).0)[0], "CloseSlot 5");
            if how == 0 {
                bump.reconnected();
            } else if how == 1 {
                // The roster went stale for a moment.
                let mut gone = input(&open, false, 62);
                gone.lobby = None;
                assert!(bump.step(gone).0.is_empty());
            } else {
                let mut busy = input(&closed, true, 61);
                busy.lobby_phase = false;
                assert!(bump.step(busy).0.is_empty());
            }
            let (commands, line) = bump.step(input(&closed, true, 70));
            assert_eq!(names(&commands), ["OpenSlot 5", "SendGameLobbySetup"]);
            assert!(line.is_some());
            assert!(bump.step(input(&open, true, 71)).0.is_empty());
        }
        // A new lobby forgets the old slot.
        let mut bump = ListBump::default();
        bump.step(input(&open, true, 0));
        bump.step(input(&open, false, 60));
        bump.step(input(&open, true, 61));
        bump.reconnected();
        assert!(bump.step(input(&lobby("DS #2", &closed_slots), true, 70)).0.is_empty());
    }

    #[test]
    fn a_close_the_game_ignores_is_not_retried_and_an_open_is_retried() {
        let open = lobby("DS #1", OPEN3);
        let mut bump = ListBump::default();
        bump.step(input(&open, true, 0));
        bump.step(input(&open, false, 60));
        bump.step(input(&open, true, 61));
        assert!(bump.step(input(&open, false, 62)).0.is_empty());
        let (commands, line) = bump.step(input(&open, false, 65));
        assert!(commands.is_empty());
        assert!(line.unwrap().contains("not closed"));

        let mut closed_slots = OPEN3.to_vec();
        closed_slots[5] = (1, "");
        let closed = lobby("DS #1", &closed_slots);
        let mut bump = ListBump::default();
        bump.step(input(&open, true, 0));
        bump.step(input(&open, false, 60));
        bump.step(input(&open, true, 61));
        assert_eq!(names(&bump.step(input(&closed, true, 61)).0)[0], "OpenSlot 5");
        assert_eq!(names(&bump.step(input(&closed, false, 65)).0)[0], "OpenSlot 5");
        assert_eq!(names(&bump.step(input(&closed, false, 69)).0)[0], "OpenSlot 5");
        let (commands, line) = bump.step(input(&closed, false, 73));
        assert!(commands.is_empty());
        assert!(line.unwrap().contains("still closed"));
    }
}
