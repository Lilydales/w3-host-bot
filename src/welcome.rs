use crate::protocol::{Command, Lobby};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::VecDeque;

/// Marks where the welcome continues in a new chat message (never sent to the game).
pub const BREAK: &str = "|n";
/// Most chat messages one welcome may use.
pub const MAX_MESSAGES: usize = 3;
pub const DEFAULT_MAX_CHARS: usize = 240;
/// Range offered for "Max characters per message".
pub const MAX_CHARS_RANGE: std::ops::RangeInclusive<usize> = 60..=250;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Welcome {
    pub enabled: bool,
    pub message: String,
    /// Direct Strike: also send "Name - Lv. X (N matches)" as its own line. Off by
    /// default; use #{level} / #{matches} in the message instead.
    pub level_line: bool,
    /// Read old profiles without re-enabling the retired whisper experiment.
    #[serde(skip_serializing)]
    pub whisper: bool,
    /// Longest chat message, colour codes included. Lower it if the game cuts the end off.
    pub max_chars: usize,
    /// Only welcome players on Direct Strike maps (the message is usually written for it).
    pub ds_only: bool,
}

impl Default for Welcome {
    fn default() -> Self {
        Self {
            enabled: true,
            message: "Welcome to this automatic lobby #{playername}, please type !help to see the different options".into(),
            level_line: false,
            whisper: false,
            max_chars: DEFAULT_MAX_CHARS,
            ds_only: true,
        }
    }
}

impl Welcome {
    pub fn validate(&self) -> Result<(), String> {
        if !MAX_CHARS_RANGE.contains(&self.max_chars) {
            return Err("Max characters per message must be 60 to 250.".into());
        }
        let pieces = self.pieces();
        if pieces.is_empty()
            || pieces.len() > MAX_MESSAGES
            || self.message.chars().any(char::is_control)
        {
            return Err(format!("Welcome message must have 1 to {MAX_MESSAGES} messages on one line each."));
        }
        if let Some(index) = pieces.iter().position(|p| crate::colors::plain(p).len() > self.max_chars) {
            return Err(format!(
                "Welcome message {} is longer than {} characters (colours count too). \
                 Start a new message on a later part, or shorten it.",
                index + 1,
                self.max_chars
            ));
        }
        Ok(())
    }

    /// The welcome that actually applies to a map: off on other maps when `ds_only`.
    pub fn for_map(&self, direct_strike: bool) -> Self {
        let mut welcome = self.clone();
        if self.ds_only && !direct_strike {
            welcome.enabled = false;
            welcome.level_line = false;
        }
        welcome
    }

    /// The welcome split into chat messages, without empty ones.
    pub fn pieces(&self) -> Vec<&str> {
        self.message
            .split(BREAK)
            .filter(|piece| !crate::colors::plain(piece).trim().is_empty())
            .collect()
    }

    /// Every chat message for `player`, with `#{level}` and `#{matches}` filled in.
    /// Each is cut to `max_chars` without breaking a colour code.
    pub fn render_lines(&self, player: &str, level: &str, matches: &str) -> Vec<String> {
        let max = if MAX_CHARS_RANGE.contains(&self.max_chars) { self.max_chars } else { DEFAULT_MAX_CHARS };
        self.pieces()
            .into_iter()
            .take(MAX_MESSAGES)
            .map(|piece| fill(piece, player, level, matches, max))
            .collect()
    }

    pub(crate) fn delivery(&self, text: &str) -> Command {
        Command::new("SendGameChatMessage", json!({"content": text}))
    }

    #[cfg(test)]
    fn render(&self, player: &str) -> String {
        self.render_with(player, "N/A", "N/A")
    }

    /// Whether the message shows the Direct Strike level itself (`#{level}`).
    pub fn shows_level(&self) -> bool {
        self.message.contains("#{level}")
    }

    /// The whole welcome for `player` as one line (messages joined by a space).
    pub fn render_with(&self, player: &str, level: &str, matches: &str) -> String {
        self.render_lines(player, level, matches).join(" ")
    }
}

fn fill(piece: &str, player: &str, level: &str, matches: &str, max: usize) -> String {
    let name: String = player
        .chars()
        .filter(|c| !c.is_control())
        .take(32)
        .collect();
    // Warcraft III shows the bot's lobby messages in one colour, so colour codes would
    // only use up characters. Old saved colours are dropped here.
    let text = crate::colors::plain(piece)
        .replace("#{playername}", &name)
        .replace("#{level}", level)
        .replace("#{matches}", matches);
    // A slash at the beginning would invoke a native chat command.
    let text = if text.starts_with('/') { format!(" {text}") } else { text };
    crate::colors::safe_cut(&text, max)
}

#[derive(Default)]
pub struct Announcements {
    queue: VecDeque<String>,
    /// Messages still to send for a split welcome: (player, text).
    lines: VecDeque<(String, String)>,
    last_sent: Option<u64>,
}

impl Announcements {
    pub(crate) fn has_pending(&self, lobby: &Lobby) -> bool {
        self.queue
            .iter()
            .chain(self.lines.iter().map(|(name, _)| name))
            .any(|name| present(lobby, name))
    }

    pub fn joined(&mut self, player: &str) {
        if self.queue.len() < 24 && !self.queue.iter().any(|name| name == player) {
            self.queue.push_back(player.into());
        }
    }

    pub fn left(&mut self, player: &str) {
        self.queue.retain(|name| name != player);
        self.lines.retain(|(name, _)| name != player);
    }

    pub fn next(&mut self, lobby: &Lobby, settings: &Welcome, now: u64) -> Option<Command> {
        if !settings.enabled {
            self.queue.clear();
            self.lines.clear();
            return None;
        }
        if self.last_sent.is_some_and(|last| now <= last) {
            return None;
        }
        // The rest of a split welcome goes first, one message per second.
        while self.lines.is_empty()
            && let Some(name) = self.queue.pop_front()
        {
            if present(lobby, &name) {
                for line in settings.render_lines(&name, "N/A", "N/A") {
                    self.lines.push_back((name.clone(), line));
                }
            }
        }
        while let Some((name, line)) = self.lines.pop_front() {
            if present(lobby, &name) {
                self.last_sent = Some(now);
                return Some(settings.delivery(&line));
            }
        }
        None
    }
}

fn present(lobby: &Lobby, name: &str) -> bool {
    lobby
        .players
        .iter()
        .any(|p| p.name == name && p.slot_status == 2 && p.slot_type == 0 && !p.is_self)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_whisper_profiles_use_lobby_chat() {
        let settings: Welcome = serde_json::from_value(json!({"whisper": true})).unwrap();
        let command = settings.delivery("Welcome!");
        assert_eq!(command.message, "SendGameChatMessage");
        assert_eq!(command.payload["content"], "Welcome!");
        assert!(serde_json::to_value(settings).unwrap().get("whisper").is_none());
    }

    #[test]
    fn joins_use_live_text_once_and_leave_cancels_pending_messages() {
        let roster: Lobby = serde_json::from_value(json!({"isHost":true,"lobbyName":"Test #1","mapData":{"mapPath":"map.w3x"},"players":[
            {"name":"One","slot":1,"slotStatus":2,"slotType":0,"team":0,"isSelf":false,"isObserver":false,"teamChangeEnabled":true},
            {"name":"Two","slot":2,"slotStatus":2,"slotType":0,"team":0,"isSelf":false,"isObserver":false,"teamChangeEnabled":true}
        ]}))
        .unwrap();
        let mut queue = Announcements::default();
        queue.joined("One");
        queue.joined("One");
        queue.joined("Two");
        let mut settings = Welcome {
            enabled: true,
            message: "Hi #{playername}".into(),
            level_line: false,
            whisper: false,
            max_chars: DEFAULT_MAX_CHARS,
            ds_only: true,
        };
        assert_eq!(
            queue.next(&roster, &settings, 0).unwrap().payload["content"],
            "Hi One"
        );
        assert!(queue.next(&roster, &settings, 0).is_none());
        queue.left("Two");
        assert!(queue.next(&roster, &settings, 1).is_none());
        queue.joined("Two");
        settings.message = "Hello #{playername}".into();
        assert_eq!(
            queue.next(&roster, &settings, 2).unwrap().payload["content"],
            "Hello Two"
        );
        queue.joined("One");
        settings.enabled = false;
        assert!(queue.next(&roster, &settings, 3).is_none());
        settings.enabled = true;
        assert!(queue.next(&roster, &settings, 4).is_none());
    }
    #[test]
    fn template_replaces_names_without_sending_commands_or_unbounded_text() {
        let mut welcome = Welcome::default();
        assert!(welcome.render("Player").contains("lobby Player,"));
        welcome.message = "/whisper #{playername}".into();
        assert!(welcome.render("Player").starts_with(" /whisper"));
        welcome.message = "#{playername}".repeat(10);
        assert!(welcome.render(&"é".repeat(32)).len() <= 250);
        welcome.message = "Hello\nWorld".into();
        assert!(welcome.validate().is_err());
    }

    #[test]
    fn a_split_welcome_is_sent_as_separate_messages_one_per_second() {
        let roster: Lobby = serde_json::from_value(json!({"isHost":true,"lobbyName":"Test #1","mapData":{"mapPath":"map.w3x"},"players":[
            {"name":"One","slot":1,"slotStatus":2,"slotType":0,"team":0,"isSelf":false,"isObserver":false,"teamChangeEnabled":true}
        ]}))
        .unwrap();
        let settings = Welcome {
            message: "Hi #{playername}|n|cffFF0000Rules:|r no leaving|n|nType !help".into(),
            ..Welcome::default()
        };
        assert_eq!(settings.pieces().len(), 3, "empty messages are dropped");
        let mut queue = Announcements::default();
        queue.joined("One");
        let sent: Vec<_> = (0..5)
            .filter_map(|now| queue.next(&roster, &settings, now))
            .map(|c| c.payload["content"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(sent, ["Hi One", "Rules: no leaving", "Type !help"], "colours are not sent");
        assert!(!queue.has_pending(&roster));
    }

    #[test]
    fn each_message_must_fit_the_limit() {
        let mut welcome = Welcome { max_chars: 60, ..Welcome::default() };
        welcome.message = "x".repeat(61);
        assert!(welcome.validate().unwrap_err().contains("message 1"));
        welcome.message = format!("{}|n{}", "x".repeat(60), "y".repeat(60));
        assert!(welcome.validate().is_ok());
        welcome.message = "a|nb|nc|nd".into();
        assert!(welcome.validate().is_err(), "at most 3 messages");
        welcome.max_chars = 20;
        assert!(welcome.validate().is_err(), "limit below 60 is rejected");
        // An old profile without the setting gets the default.
        let old: Welcome = serde_json::from_value(json!({"enabled": true, "message": "Hi"})).unwrap();
        assert_eq!(old.max_chars, DEFAULT_MAX_CHARS);
    }

    #[test]
    fn a_direct_strike_only_welcome_is_off_on_other_maps() {
        let welcome = Welcome { level_line: true, ..Welcome::default() };
        assert!(welcome.ds_only, "on by default, also for older profiles");
        assert!(welcome.for_map(true).enabled);
        let other = welcome.for_map(false);
        assert!(!other.enabled && !other.level_line);
        let everywhere = Welcome { ds_only: false, ..welcome };
        assert!(everywhere.for_map(false).enabled);
        let old: Welcome = serde_json::from_value(json!({"enabled": true, "message": "Hi"})).unwrap();
        assert!(old.ds_only);
    }
}
