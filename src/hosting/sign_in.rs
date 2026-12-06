//! When Warcraft III stays at its own sign-in screen, close it once and start it again
//! through Battle.net, so the Battle.net session signs it in instead of the player
//! having to log in on the Warcraft III login screen.
//!
//! Only while the engine is waiting for sign-in (no lobby, no match). One restart per
//! sign-in streak: if the fresh launch is not signed in either, the normal retries
//! continue and the status asks the player to sign in. A streak ends when a lobby is
//! reached.
use crate::engine::Phase;

/// The error the controller raises when sign-in has not completed.
pub(super) const PENDING: &str = "Battle.net sign-in has not completed yet.";

/// Shown instead of a silent retry once the restart was already used.
pub(super) const STILL_PENDING: &str =
    "Warcraft III is still waiting for Battle.net sign-in. Sign in and hosting will continue.";

#[derive(Debug, Default)]
pub(super) struct SignInRestart {
    used: bool,
}

impl SignInRestart {
    /// True once per streak, for the sign-in error while waiting for sign-in.
    pub fn should_restart(&mut self, error: &str, phase: &Phase) -> bool {
        if self.used || error != PENDING || *phase != Phase::AwaitSignIn {
            return false;
        }
        self.used = true;
        true
    }

    pub fn already_restarted(&self) -> bool {
        self.used
    }

    /// A phase that proves the client is signed in ends the streak.
    pub fn observe(&mut self, phase: &Phase) {
        if matches!(
            phase,
            Phase::Lobby | Phase::Countdown(_) | Phase::Starting(_) | Phase::InGame | Phase::Cooldown(_)
        ) {
            self.used = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_once_per_streak_and_only_while_waiting_for_sign_in() {
        let mut restart = SignInRestart::default();
        assert!(!restart.should_restart("Local UI connection closed or failed", &Phase::AwaitSignIn));
        assert!(!restart.should_restart(PENDING, &Phase::Lobby), "never with a lobby or match");
        assert!(!restart.should_restart(PENDING, &Phase::InGame));
        assert!(!restart.should_restart(PENDING, &Phase::AwaitMenu));
        assert!(!restart.already_restarted());
        assert!(restart.should_restart(PENDING, &Phase::AwaitSignIn));
        assert!(restart.already_restarted());
        assert!(!restart.should_restart(PENDING, &Phase::AwaitSignIn), "second time: retry only");
    }

    #[test]
    fn reaching_a_lobby_starts_a_new_streak() {
        let mut restart = SignInRestart::default();
        assert!(restart.should_restart(PENDING, &Phase::AwaitSignIn));
        restart.observe(&Phase::Initializing(3));
        restart.observe(&Phase::Creating(4));
        assert!(restart.already_restarted(), "still signing in");
        restart.observe(&Phase::Lobby);
        assert!(!restart.already_restarted());
        assert!(restart.should_restart(PENDING, &Phase::AwaitSignIn));
    }
}
