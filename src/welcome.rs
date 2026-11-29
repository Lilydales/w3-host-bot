use crate::protocol::{Command, Lobby};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Welcome {
    pub enabled: bool,
    pub message: String,
    /// Direct Strike: also send "Name - Lv. X (N matches)" as its own line. Off by
    /// default; use #{level} / #{matches} in the message instead.
    pub level_line: bool,
    /// Opt in to the experimental Warcraft III slash-command route.
    pub whisper: bool,
}

impl Default for Welcome {
    fn default() -> Self {
        Self {
            enabled: true,
            message: "Welcome to this automatic lobby #{playername}, please type !help to see the different options".into(),
            level_line: false,
            whisper: false,
        }
    }
}

impl Welcome {
    pub fn validate(&self) -> Result<(), String> {
        if self.message.trim().is_empty()
            || self.message.chars().any(char::is_control)
            || self.message.len() > 200
        {
            return Err("Welcome message must contain 1 to 200 bytes on one line.".into());
        }
        Ok(())
    }

    /// Deliver only via the selected route. Do not retry an unacknowledged whisper
    /// as public chat: writing a WebSocket frame does not confirm delivery.
    pub(crate) fn delivery(&self, player: &str, text: &str) -> Option<Command> {
        if !self.whisper {
            return Some(Command::new("SendGameChatMessage", json!({"content": text})));
        }
        // A recipient must be one token, with no command delimiters.
        if player.is_empty() || player.len() > 64
            || !player.chars().all(|c| c.is_alphanumeric() || matches!(c, '#' | '_' | '-'))
        {
            return None;
        }
        let prefix = format!("/w {player} ");
        let body: String = text.chars().filter(|c| !c.is_control()).collect();
        let body = body.trim();
        let mut end = body.len().min(240 - prefix.len());
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        if end == 0 {
            return None;
        }
        // Experimental WebUI binding. Do not send /w through public game chat.
        Some(Command::new("SendChatCommand", json!({"command": format!("{prefix}{}", &body[..end])})))
    }

    fn render(&self, player: &str) -> String {
        self.render_with(player, "N/A", "N/A")
    }

    /// Whether the message shows the Direct Strike level itself (`#{level}`).
    pub fn shows_level(&self) -> bool {
        self.message.contains("#{level}")
    }

    /// The message for `player`, with `#{level}` and `#{matches}` filled in.
    pub fn render_with(&self, player: &str, level: &str, matches: &str) -> String {
        let name: String = player
            .chars()
            .filter(|c| !c.is_control())
            .take(32)
            .collect();
        let text = self
            .message
            .replace("#{playername}", &name)
            .replace("#{level}", level)
            .replace("#{matches}", matches);
        let end = (0..=text.len().min(250))
            .rev()
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        // A slash at the beginning would invoke a native chat command.
        let text = &text[..end];
        if text.starts_with('/') {
            format!(" {text}")
        } else {
            text.into()
        }
    }
}

#[derive(Default)]
pub struct Announcements {
    queue: VecDeque<String>,
    last_sent: Option<u64>,
}

impl Announcements {
    pub fn joined(&mut self, player: &str) {
        if self.queue.len() < 24 && !self.queue.iter().any(|name| name == player) {
            self.queue.push_back(player.into());
        }
    }

    pub fn left(&mut self, player: &str) {
        self.queue.retain(|name| name != player);
    }

    pub fn next(&mut self, lobby: &Lobby, settings: &Welcome, now: u64) -> Option<Command> {
        if !settings.enabled {
            self.queue.clear();
            return None;
        }
        if self.last_sent.is_some_and(|last| now <= last) {
            return None;
        }
        while let Some(name) = self.queue.pop_front() {
            if lobby
                .players
                .iter()
                .any(|p| p.name == name && p.slot_status == 2 && p.slot_type == 0 && !p.is_self)
            {
                if let Some(command) = settings.delivery(&name, &settings.render(&name)) {
                    self.last_sent = Some(now);
                    return Some(command);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_whispers_use_the_command_route_and_reject_unsafe_recipients() {
        let mut settings: Welcome = serde_json::from_value(json!({"enabled": true})).unwrap();
        assert!(!settings.whisper);
        let public = settings.delivery("Guest#42", "Welcome!").unwrap();
        assert_eq!(public.message, "SendGameChatMessage");
        assert_eq!(public.payload["content"], "Welcome!");
        settings.whisper = true;
        let whisper = settings.delivery("Guest#42", "Welcome!").unwrap();
        assert_eq!(whisper.message, "SendChatCommand");
        assert_eq!(whisper.payload["command"], "/w Guest#42 Welcome!");
        assert!(settings.delivery("Guest#42 /command", "Welcome!").is_none());
        assert!(settings.delivery("Guest#42", " ").is_none());
        let capped = settings.delivery("Guest#42", &"é".repeat(200)).unwrap();
        assert!(capped.payload["command"].as_str().unwrap().len() <= 240);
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
}
