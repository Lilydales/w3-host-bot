use crate::{commands::CommandSettings, engine::Engine, welcome::Welcome};

/// Settings that the controller can change without replacing the current lobby.
#[derive(Debug, Clone, PartialEq)]
pub struct LiveSettings {
    pub minimum: u8,
    pub full: bool,
    pub rehost: bool,
    pub rehost_delay: u64,
    pub empty_refresh: u64,
    /// List refresh interval in seconds (0 = off, else 30..=3600).
    pub list_refresh: u64,
    pub commands: CommandSettings,
    pub welcome: Welcome,
    /// Direct Strike filter minimums (0 = off). Changing them re-checks the current lobby.
    pub min_ds_level: u32,
    pub min_ds_matches: u32,
    /// Player mode, Direct Strike: the host's position. A change moves the host now.
    pub seat: crate::config::Seat,
}

impl LiveSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=23).contains(&self.minimum)
            || !(5..=3600).contains(&self.rehost_delay)
            || self.empty_refresh > 86400
            || !crate::config::valid_list_refresh(self.list_refresh)
            || self.min_ds_level > 100_000
            || self.min_ds_matches > 1_000_000
            || matches!(self.seat, crate::config::Seat::Color(c) if c as usize >= crate::commands::COLORS.len())
        {
            return Err("Hosting settings are outside supported bounds.".into());
        }
        self.welcome.validate()
    }

    pub(super) fn apply(&self, engine: &mut Engine, now: u64) -> Result<(), String> {
        self.validate()?;
        engine.update_start_rule(self.minimum, self.full);
        engine.update_rehost(self.rehost, self.rehost_delay, now);
        engine.config.empty_rehost_seconds = self.empty_refresh;
        engine.config.list_refresh_seconds = self.list_refresh;
        engine.config.commands = self.commands.clone();
        engine.config.welcome = self.welcome.clone();
        engine.config.min_ds_level = self.min_ds_level;
        engine.config.min_ds_matches = self.min_ds_matches;
        engine.config.seat = self.seat;
        Ok(())
    }
}
