//! Lobby chat for the Hosting page, grouped by lobby. Memory only: nothing is saved, so
//! it starts empty when the launcher starts, and lobbies from an earlier day are dropped.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Lobbies kept (newest first). Older ones are dropped.
pub const SECTIONS: usize = 40;
/// Lines kept per lobby.
pub const LINES: usize = 200;
/// How long a clicked automatic line stays expanded before it folds back.
pub const REVEAL: Duration = Duration::from_secs(8);

/// One lobby chat line shown in the launcher.
#[derive(Debug, Clone)]
pub struct ChatLine {
    pub id: u64,
    pub time: String,
    pub sender: String,
    pub text: String,
    pub own: bool,
    /// What kind of automatic line the bot sent ("Welcome message"…); `None` when typed.
    pub bot: Option<&'static str>,
}

/// The chat of one lobby.
#[derive(Debug, Clone)]
pub struct Section {
    pub id: u64,
    /// Lobby name without colour codes.
    pub title: String,
    /// Local time the lobby section started, "HH:MM:SS".
    pub opened: String,
    /// Local date "YYYY-MM-DD".
    pub day: String,
    /// Newest first.
    pub lines: VecDeque<ChatLine>,
    pub open: bool,
}

impl Section {
    /// Lines typed by people (not the bot's automatic lines).
    pub fn spoken(&self) -> usize {
        self.lines.iter().filter(|line| line.bot.is_none()).count()
    }
}

#[derive(Debug, Default)]
pub struct ChatLog {
    /// Newest first.
    sections: VecDeque<Section>,
    next: u64,
    revealed: Option<(u64, Instant)>,
}

impl ChatLog {
    pub fn sections(&self) -> impl Iterator<Item = &Section> {
        self.sections.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Makes `title` the current lobby. A different lobby starts a new section, open,
    /// and folds the earlier ones. A previous section nobody chatted in is replaced.
    /// Calling it again for the same lobby changes nothing.
    pub fn lobby(&mut self, title: &str, time: String, day: &str) {
        let title = ghost_reforged::colors::plain(title).trim().to_owned();
        if title.is_empty() || self.sections.front().is_some_and(|s| s.title == title) {
            return;
        }
        self.prune(day, false);
        if self.sections.front().is_some_and(|s| s.lines.is_empty()) {
            self.sections.pop_front();
        }
        for section in &mut self.sections {
            section.open = false;
        }
        let id = self.id();
        self.sections.push_front(Section {
            id,
            title,
            opened: time,
            day: day.to_owned(),
            lines: VecDeque::new(),
            open: true,
        });
        self.sections.truncate(SECTIONS);
    }

    /// Adds a line to the current lobby (a "Lobby" section if none is known yet).
    pub fn push(
        &mut self,
        time: String,
        sender: String,
        text: String,
        own: bool,
        bot: Option<&'static str>,
        day: &str,
    ) {
        if self.sections.is_empty() {
            self.lobby("Lobby", time.clone(), day);
        }
        let id = self.id();
        if let Some(section) = self.sections.front_mut() {
            section.lines.push_front(ChatLine { id, time, sender, text, own, bot });
            section.lines.truncate(LINES);
        }
    }

    /// Drops lobbies from an earlier day. `keep_current` keeps the newest one while its
    /// lobby or match is still running past midnight.
    pub fn prune(&mut self, day: &str, keep_current: bool) {
        let mut first = keep_current;
        self.sections
            .retain(|section| std::mem::take(&mut first) || section.day == day);
        if self.sections.is_empty() {
            self.revealed = None;
        }
    }

    pub fn toggle(&mut self, id: u64) {
        if let Some(section) = self.sections.iter_mut().find(|s| s.id == id) {
            section.open = !section.open;
        }
    }

    /// Click on an automatic line: show its text for `REVEAL`; a second click hides it.
    pub fn reveal(&mut self, line: u64, now: Instant) {
        self.revealed = if self.is_revealed(line, now) { None } else { Some((line, now)) };
    }

    pub fn is_revealed(&self, line: u64, now: Instant) -> bool {
        self.revealed
            .is_some_and(|(id, at)| id == line && now.saturating_duration_since(at) < REVEAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(log: &mut ChatLog, text: &str, bot: Option<&'static str>, day: &str) {
        log.push("12:00:00".into(), "Bob#1".into(), text.into(), false, bot, day);
    }

    #[test]
    fn each_lobby_gets_a_section_and_older_ones_fold() {
        let mut log = ChatLog::default();
        log.lobby("|cff03adfcDS #1|r", "12:00:00".into(), "2026-12-07");
        say(&mut log, "hi", None, "2026-12-07");
        log.lobby("DS #1", "12:00:05".into(), "2026-12-07");
        assert_eq!(log.sections().count(), 1, "same lobby, no new section");
        log.lobby("DS #2", "12:30:00".into(), "2026-12-07");
        let titles: Vec<_> = log.sections().map(|s| (s.title.clone(), s.open)).collect();
        assert_eq!(titles, [("DS #2".to_string(), true), ("DS #1".to_string(), false)]);
        // Nobody chatted in DS #2: the next lobby replaces it.
        log.lobby("DS #3", "13:00:00".into(), "2026-12-07");
        let titles: Vec<_> = log.sections().map(|s| s.title.clone()).collect();
        assert_eq!(titles, ["DS #3", "DS #1"]);
    }

    #[test]
    fn a_new_day_starts_empty_but_keeps_a_lobby_still_open() {
        let mut log = ChatLog::default();
        log.lobby("DS #1", "23:50:00".into(), "2026-12-06");
        say(&mut log, "hi", None, "2026-12-06");
        log.prune("2026-12-07", true);
        assert_eq!(log.sections().count(), 1);
        log.prune("2026-12-07", false);
        assert!(log.is_empty());
        say(&mut log, "early", None, "2026-12-07");
        assert_eq!(log.sections().next().unwrap().title, "Lobby");
    }

    #[test]
    fn automatic_lines_reveal_on_click_then_fold_back() {
        let mut log = ChatLog::default();
        say(&mut log, "Welcome Bob", Some("Welcome message"), "2026-12-07");
        say(&mut log, "gl", None, "2026-12-07");
        let section = log.sections().next().unwrap();
        assert_eq!(section.spoken(), 1);
        let id = section.lines.back().unwrap().id;
        let now = Instant::now();
        log.reveal(id, now);
        assert!(log.is_revealed(id, now + Duration::from_secs(1)));
        assert!(!log.is_revealed(id, now + REVEAL));
        log.reveal(id, now);
        assert!(!log.is_revealed(id, now));
    }
}
