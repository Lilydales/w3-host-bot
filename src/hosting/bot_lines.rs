//! Remembers the lobby chat lines the bot sent by itself (welcomes, kick and ban
//! notices, command replies) so their echo can be shown compactly in the launcher.
//! Lines typed in the launcher are never recorded; the host's own words stay normal chat.
use crate::protocol::Command;
use std::collections::VecDeque;

/// An echo normally arrives within a second; older entries are dropped.
const KEEP_MS: u64 = 20_000;
const MAX: usize = 64;
/// Shortest text that may match by prefix (the game can cut a long line).
const PREFIX_MIN: usize = 16;

pub(super) const WELCOME: &str = "Welcome message";
pub(super) const KICK: &str = "Kick notice";
pub(super) const BAN: &str = "Ban notice";
pub(super) const REPLY: &str = "Bot reply";

#[derive(Default)]
pub(super) struct BotLines {
    sent: VecDeque<(u64, String, &'static str)>,
}

impl BotLines {
    /// Records an automatic chat line about to be sent. Other commands are ignored.
    pub fn note(&mut self, command: &Command, label: &'static str, now_ms: u64) {
        if command.message != "SendGameChatMessage" {
            return;
        }
        let Some(text) = command.payload["content"].as_str() else {
            return;
        };
        let key = normalize(text);
        if key.is_empty() {
            return;
        }
        self.expire(now_ms);
        self.sent.push_back((now_ms, key, label));
        while self.sent.len() > MAX {
            self.sent.pop_front();
        }
    }

    /// The label of the automatic line this echo belongs to, if any. Each recorded
    /// line matches one echo only.
    pub fn take(&mut self, text: &str, now_ms: u64) -> Option<&'static str> {
        self.expire(now_ms);
        let key = normalize(text);
        if key.is_empty() {
            return None;
        }
        let index = self.sent.iter().position(|(_, sent, _)| same(sent, &key))?;
        self.sent.remove(index).map(|(_, _, label)| label)
    }

    pub fn clear(&mut self) {
        self.sent.clear();
    }

    fn expire(&mut self, now_ms: u64) {
        while self
            .sent
            .front()
            .is_some_and(|(at, _, _)| now_ms.saturating_sub(*at) > KEEP_MS)
        {
            self.sent.pop_front();
        }
    }
}

/// Kick lines read "Removing <name>: <reason>"; bans use "Banned: …" or
/// "On the ban list" as the reason.
pub(super) fn kick_label(reason: &str) -> &'static str {
    let reason = reason.trim_start();
    if reason.starts_with("Banned") || reason.starts_with("On the ban list") { BAN } else { KICK }
}

/// Plain text (no colour codes), single-spaced, for comparing a sent line with its echo.
fn normalize(text: &str) -> String {
    crate::colors::plain(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn same(sent: &str, echo: &str) -> bool {
    sent == echo
        || (echo.len() >= PREFIX_MIN && sent.starts_with(echo))
        || (sent.len() >= PREFIX_MIN && echo.starts_with(sent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn chat(text: &str) -> Command {
        Command::new("SendGameChatMessage", json!({ "content": text }))
    }

    #[test]
    fn echoes_of_automatic_lines_are_labelled_once() {
        let mut lines = BotLines::default();
        lines.note(&chat("|cff03adfcWelcome Bob!|r  Have fun"), WELCOME, 0);
        lines.note(&Command::empty("SendGameLobbySetup"), REPLY, 0);
        assert_eq!(lines.take("Welcome Bob! Have fun", 500), Some(WELCOME));
        assert_eq!(lines.take("Welcome Bob! Have fun", 600), None);
        assert_eq!(lines.take("gl hf", 600), None);
    }

    #[test]
    fn cut_echoes_match_and_old_lines_expire() {
        let mut lines = BotLines::default();
        lines.note(&chat("Removing Bob#1234: Banned: left early twice"), BAN, 0);
        assert_eq!(lines.take("Removing Bob#1234: Banned", 100), Some(BAN));
        lines.note(&chat("Use !yes, !yes start or !yes kick."), REPLY, 0);
        assert_eq!(lines.take("Use !yes, !yes start or !yes kick.", KEEP_MS + 1), None);
        assert_eq!(kick_label("Banned: spam"), BAN);
        assert_eq!(kick_label("On the ban list"), BAN);
        assert_eq!(kick_label("Below the DS level"), KICK);
    }
}
