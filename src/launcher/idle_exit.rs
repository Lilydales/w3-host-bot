//! Closes an idle Warcraft III after you joined a room.
//!
//! After a joined match the game can be left running at the menu, or stuck on its
//! (hidden) results screen. When you are not hosting, nothing is being joined and the
//! game has been at the menu or the results screen for [`IDLE_WAIT`], a small popup
//! counts down [`COUNTDOWN`] (with a sound, and a tray notice when the launcher is in
//! the tray) and then closes the game. **Keep open** cancels it until the game is used
//! again; **Close now** closes it at once.
//!
//! Only for sessions where the bot joined a room (the launcher watches the game then),
//! and never while hosting, joining, or in a lobby or match.
use super::{
    app::{App, Message},
    palette as p,
    process::GameState,
    sounds::Sound,
    widgets::{action, muted},
};
use ghost_reforged::joining::Place;
use iced::{
    Element, Fill, Task,
    widget::{column, container, opaque, row, stack, text},
};
use std::time::{Duration, Instant};

/// The game must be idle this long before the popup appears.
pub const IDLE_WAIT: Duration = Duration::from_secs(45);
/// Seconds shown on the popup before the game is closed.
pub const COUNTDOWN: Duration = Duration::from_secs(30);
/// A second sound plays when this much time is left.
const WARN_AT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// The popup appears now.
    Show,
    /// Time is almost up (second sound).
    Warn,
    /// Close the game.
    Close,
}

/// The idle timer and the popup countdown. Pure: driven by "is it idle" and a clock.
#[derive(Debug, Default)]
pub struct IdleExit {
    since: Option<Instant>,
    until: Option<Instant>,
    /// Keep open was clicked, or the game was closed: no popup until the game is used.
    dismissed: bool,
    warned: bool,
}

impl IdleExit {
    pub fn step(&mut self, idle: bool, now: Instant) -> Step {
        if !idle {
            // Anything but idle (a lobby, a match, hosting…) starts over.
            *self = Self::default();
            return Step::Nothing;
        }
        let since = *self.since.get_or_insert(now);
        if let Some(until) = self.until {
            if now >= until {
                self.until = None;
                // Closing is under way; do not ask again if it fails.
                self.dismissed = true;
                return Step::Close;
            }
            if !self.warned && until.saturating_duration_since(now) <= WARN_AT {
                self.warned = true;
                return Step::Warn;
            }
            return Step::Nothing;
        }
        if !self.dismissed && now.saturating_duration_since(since) >= IDLE_WAIT {
            self.until = Some(now + COUNTDOWN);
            self.warned = false;
            return Step::Show;
        }
        Step::Nothing
    }

    /// Keep open: hide the popup and stay quiet until the game is used again.
    pub fn cancel(&mut self) {
        self.until = None;
        self.dismissed = true;
    }

    /// Close now (or after the countdown): the popup is gone and does not come back.
    pub fn finish(&mut self) {
        self.cancel();
    }

    #[cfg(test)]
    pub fn counting(&self) -> bool {
        self.until.is_some()
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.until.map(|until| until.saturating_duration_since(now))
    }
}

impl App {
    /// You joined a room, nothing is going on, and the game sits at the menu or the
    /// results screen.
    pub(super) fn game_is_idle(&self) -> bool {
        let list = &self.game_list;
        self.form.profile.idle_exit
            && self.worker.is_none()
            && !self.hosting_requested
            && !self.host_pending
            && self.host_after_leave.is_none()
            && !self.exiting_game
            && list.joined_session
            && list.join_idle()
            // One client only: with several it is not clear which one to close.
            && matches!(self.game, GameState::Background | GameState::Visible)
            && (list.place == Place::Menu || (list.place == Place::InGame && list.results))
    }

    pub(super) fn idle_message(&mut self, message: &Message) -> Option<Task<Message>> {
        match message {
            Message::PollHost => self.idle_tick(),
            Message::IdleExitKeep => {
                self.idle.cancel();
                self.log("Idle · Warcraft III kept open");
                Some(Task::none())
            }
            Message::IdleExitNow => {
                self.idle.finish();
                Some(self.close_idle_game("Close now clicked").unwrap_or_else(Task::none))
            }
            Message::IdleExitSetting(on) => {
                self.form.profile.idle_exit = *on;
                self.idle = IdleExit::default();
                let _ = self.save();
                self.log(if *on {
                    "Idle exit on · an idle Warcraft III is closed after a countdown"
                } else {
                    "Idle exit off"
                });
                self.sync_joiner();
                Some(Task::none())
            }
            _ => None,
        }
    }

    /// Runs with every poll; returns a task only when the game is to be closed.
    fn idle_tick(&mut self) -> Option<Task<Message>> {
        let idle = self.game_is_idle();
        match self.idle.step(idle, Instant::now()) {
            Step::Nothing => None,
            Step::Show => {
                self.log(&format!(
                    "Idle · Warcraft III is not in use · closing it in {} s unless you keep it open",
                    COUNTDOWN.as_secs()
                ));
                self.sound(Sound::IdleExit);
                if self.hidden {
                    // The popup is in the window; the tray notice tells you it is there.
                    super::tray::balloon(
                        "Warcraft III is idle",
                        &format!(
                            "It closes in {} s. Open GHost Reforged and click Keep open to stop it.",
                            COUNTDOWN.as_secs()
                        ),
                    );
                }
                None
            }
            Step::Warn => {
                self.sound(Sound::IdleExit);
                None
            }
            Step::Close => self.close_idle_game("countdown finished"),
        }
    }

    /// Closes the game, after one more check that it is still idle.
    fn close_idle_game(&mut self, why: &str) -> Option<Task<Message>> {
        if !self.game_is_idle() {
            self.idle.cancel();
            return None;
        }
        self.log(&format!("Idle · closing Warcraft III ({why})"));
        Some(self.exit_game_task())
    }
}

/// The countdown popup, in the lower right corner. The rest of the window keeps working.
pub fn card<'a>(app: &'a App, base: Element<'a, Message>) -> Element<'a, Message> {
    let Some(left) = app.idle.remaining(Instant::now()) else {
        return base;
    };
    // Round up, so it reads 30 first and never shows 0 before closing.
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    let content = column![
        text("Warcraft III is idle").size(18).color(p::GOLD),
        muted(format!("Not hosting or in a game. Closing it in {seconds} s.")),
        row![
            action("Keep open", Message::IdleExitKeep, true),
            action("Close now", Message::IdleExitNow, true),
        ]
        .spacing(10),
    ]
    .spacing(10);
    stack![
        base,
        container(opaque(container(content).padding(16).width(350).style(p::panel)))
            .align_right(Fill)
            .align_bottom(Fill)
            .padding(iced::Padding {
                right: 24.0,
                bottom: 34.0,
                ..Default::default()
            }),
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn the_popup_comes_after_the_idle_wait_then_counts_down_and_closes() {
        let t0 = Instant::now();
        let mut idle = IdleExit::default();
        assert_eq!(idle.step(true, at(t0, 0)), Step::Nothing);
        assert_eq!(idle.step(true, at(t0, IDLE_WAIT.as_secs() - 1)), Step::Nothing);
        let shown = at(t0, IDLE_WAIT.as_secs());
        assert_eq!(idle.step(true, shown), Step::Show);
        assert!(idle.counting());
        assert_eq!(idle.remaining(shown), Some(COUNTDOWN));
        // Quiet until the last 10 seconds, then one warning, then close.
        assert_eq!(idle.step(true, at(shown, 5)), Step::Nothing);
        let warn = COUNTDOWN.as_secs() - WARN_AT.as_secs();
        assert_eq!(idle.step(true, at(shown, warn)), Step::Warn);
        assert_eq!(idle.step(true, at(shown, warn + 1)), Step::Nothing, "warned once");
        assert_eq!(idle.step(true, at(shown, COUNTDOWN.as_secs())), Step::Close);
        assert!(!idle.counting());
        // A failed close does not bring the popup back.
        assert_eq!(idle.step(true, at(shown, COUNTDOWN.as_secs() + 60)), Step::Nothing);
    }

    #[test]
    fn keep_open_stays_quiet_until_the_game_is_used_again() {
        let t0 = Instant::now();
        let mut idle = IdleExit::default();
        idle.step(true, t0);
        let shown = at(t0, IDLE_WAIT.as_secs());
        assert_eq!(idle.step(true, shown), Step::Show);
        idle.cancel();
        assert!(!idle.counting() && idle.remaining(shown).is_none());
        assert_eq!(idle.step(true, at(shown, 3600)), Step::Nothing, "kept open for good");
        // A lobby or a match: not idle. The next idle period starts over.
        assert_eq!(idle.step(false, at(shown, 3601)), Step::Nothing);
        let again = at(shown, 3700);
        assert_eq!(idle.step(true, again), Step::Nothing);
        assert_eq!(idle.step(true, at(again, IDLE_WAIT.as_secs())), Step::Show);
    }

    #[test]
    fn anything_but_idle_resets_the_timer_and_hides_the_popup() {
        let t0 = Instant::now();
        let mut idle = IdleExit::default();
        idle.step(true, t0);
        assert_eq!(idle.step(true, at(t0, IDLE_WAIT.as_secs())), Step::Show);
        assert_eq!(idle.step(false, at(t0, IDLE_WAIT.as_secs() + 1)), Step::Nothing);
        assert!(!idle.counting(), "a new lobby or match hides the popup");
        // Idle again: a full wait is needed before the next popup.
        let back = at(t0, 100);
        idle.step(true, back);
        assert_eq!(idle.step(true, at(back, IDLE_WAIT.as_secs() - 1)), Step::Nothing);
        assert_eq!(idle.step(true, at(back, IDLE_WAIT.as_secs())), Step::Show);
    }

    fn idle_app(dir: &std::path::Path) -> App {
        let mut app = App::new(dir, None);
        app.game = GameState::Background;
        app.game_list.joined_session = true;
        app.game_list.place = Place::Menu;
        app
    }

    #[test]
    fn the_game_counts_as_idle_only_when_nothing_is_going_on() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = idle_app(dir.path());
        assert!(app.form.profile.idle_exit, "on by default");
        assert!(app.game_is_idle());
        // The results screen counts, a running match does not.
        app.game_list.place = Place::InGame;
        assert!(!app.game_is_idle());
        app.game_list.results = true;
        assert!(app.game_is_idle());
        app.game_list.results = false;
        app.game_list.place = Place::Menu;
        assert!(app.game_is_idle());
        // Not idle: in a lobby, hosting, the game not running or several of it, the
        // session was not a join, or the setting is off.
        app.game_list.place = Place::Lobby("Room".into());
        assert!(!app.game_is_idle());
        app.game_list.place = Place::Menu;
        app.hosting_requested = true;
        assert!(!app.game_is_idle());
        app.hosting_requested = false;
        for state in [GameState::Stopped, GameState::Multiple, GameState::Checking] {
            app.game = state;
            assert!(!app.game_is_idle(), "{state:?}");
        }
        app.game = GameState::Visible;
        assert!(app.game_is_idle());
        app.game_list.joined_session = false;
        assert!(!app.game_is_idle());
        app.game_list.joined_session = true;
        app.form.profile.idle_exit = false;
        assert!(!app.game_is_idle());
    }

    #[test]
    fn keep_open_and_the_setting_are_handled_without_closing_anything() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = idle_app(dir.path());
        app.idle.step(true, Instant::now());
        let _ = app.idle_message(&Message::IdleExitKeep);
        assert_eq!(app.idle.step(true, Instant::now() + IDLE_WAIT * 2), Step::Nothing);
        // Without "W3 in background" turning the setting off needs no joiner.
        app.form.profile.run_in_background = false;
        let _ = app.idle_message(&Message::IdleExitSetting(false));
        assert!(!app.form.profile.idle_exit);
        assert!(!app.game_is_idle());
        // Another message is not ours.
        assert!(app.idle_message(&Message::Save).is_none());
    }
}
