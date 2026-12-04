//! Startup recovery keeps an unrelated or still-playing session intact.
use crate::{
    config::{Config, HostMode},
    protocol::{self, Lobby},
};

/// Native placeholder left by an incomplete map/lobby setup, not a one-player map.
pub fn incomplete_lobby(lobby: &Lobby) -> bool {
    let [slot] = lobby.players.as_slice() else {
        return false;
    };
    lobby.is_host
        && slot.slot == 0
        && slot.slot_status == 0
        && slot.slot_type == 0
        && slot.team == u8::MAX
        && !slot.is_self
        && !slot.is_observer
}

pub fn resumable_lobby(config: &Config, lobby: &Lobby) -> Option<(u32, usize)> {
    let number = config.previous_number(config.first_number);
    let map_index = config.maps.iter().position(|map| {
        protocol::same_map_path(&lobby.map_data.map_path, &protocol::client_path(map))
    })?;
    (config.resume_lobby
        && lobby.is_host
        && crate::config::same_lobby_name(&lobby.lobby_name, &config.name(number))
        && lobby
            .local()
            .is_some_and(|p| {
                (p.is_observer || config.host_mode == HostMode::Player)
                    && p.slot_type == 0
                    && p.slot_status == 2
            }))
    .then_some((number, map_index))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn resuming_requires_opt_in_and_the_previous_profile_lobby_with_host_authority() {
        let mut config = Config {
            first_number: 8,
            maps: vec!["map.w3x".into()],
            lobby_name: "Test #{n}".into(),
            ..Config::default()
        };
        let mut lobby: Lobby = serde_json::from_value(json!({"isHost":true,"lobbyName":"Test #7","mapData":{"mapPath":"map.w3x"},
            "players":[{"slot":0,"slotStatus":2,"slotType":0,"team":24,"isSelf":true,"isObserver":true,"teamChangeEnabled":true}]})).unwrap();
        assert_eq!(resumable_lobby(&config, &lobby), None);
        config.resume_lobby = true;
        assert_eq!(resumable_lobby(&config, &lobby), Some((7, 0)));
        lobby.is_host = false;
        assert_eq!(resumable_lobby(&config, &lobby), None);
        lobby.is_host = true;
        lobby.lobby_name = "Test #8".into();
        assert_eq!(resumable_lobby(&config, &lobby), None);
        lobby.lobby_name = "Test #7".into();
        lobby.map_data.map_path = "another.w3x".into();
        assert_eq!(resumable_lobby(&config, &lobby), None);
        config.maps.push("another.w3x".into());
        assert_eq!(resumable_lobby(&config, &lobby), Some((7, 1)));
        // After the counter wrapped (2 digits: 99 → 1), the lobby before 1 is 99.
        config.counter_digits = 2;
        config.first_number = 1;
        // (The lobby is still on the second map, "another.w3x", so its map index is 1.)
        lobby.lobby_name = "Test #99".into();
        assert_eq!(resumable_lobby(&config, &lobby), Some((99, 1)));
        // A name the game reports without its colour codes is still ours.
        config.lobby_name = "|cffFF0303Test|r #{n}".into();
        assert_eq!(resumable_lobby(&config, &lobby), Some((99, 1)));
    }
}
