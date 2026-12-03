//! "Game list" tab on the Hosting page: the game's custom game list, filtered to rooms
//! that look like the selected map (any version), with a count.
use super::{
    app::{App, Message},
    effects,
    palette as p,
    widgets::muted,
};
use ghost_reforged::hosting::{ListedGame, map_family, similar};
use iced::{
    Alignment, Element, Fill,
    widget::{button, column, container, row, scrollable, text, toggler},
};
use std::time::{Duration, Instant};

/// While the tab is open, the list is asked for again this often.
const AUTO_REFRESH: Duration = Duration::from_secs(20);
/// How long "Asking the game…" is shown before saying there was no answer.
const ANSWER_WAIT: Duration = Duration::from_secs(6);

#[derive(Debug, Default)]
pub struct GameListState {
    pub games: Vec<ListedGame>,
    pub received: Option<Instant>,
    pub requested: Option<Instant>,
    /// Why the list is not available right now (from the hosting worker).
    pub note: Option<String>,
    pub show_all: bool,
}

impl GameListState {
    pub fn due(&self) -> bool {
        self.requested.is_none_or(|at| at.elapsed() >= AUTO_REFRESH)
    }

    pub fn asked(&mut self) {
        self.requested = Some(Instant::now());
        self.note = None;
    }

    pub fn answered(&mut self, games: Vec<ListedGame>) {
        self.games = games;
        self.received = Some(Instant::now());
        self.note = None;
    }

    fn waiting(&self) -> bool {
        self.requested.is_some_and(|asked| {
            self.received.is_none_or(|got| got < asked) && asked.elapsed() < ANSWER_WAIT
        })
    }

    fn unanswered(&self) -> bool {
        self.requested.is_some_and(|asked| {
            self.received.is_none_or(|got| got < asked) && asked.elapsed() >= ANSWER_WAIT
        })
    }
}

/// "Direct Strike" from the selected map's file name (version dropped).
fn family_label(words: &[String]) -> String {
    if words.is_empty() {
        return "Your map".into();
    }
    words
        .iter()
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn view(app: &App) -> Element<'_, Message> {
    let state = &app.game_list;
    let family = app
        .form
        .profile
        .map
        .as_deref()
        .map(|path| map_family(&path.to_string_lossy()))
        .unwrap_or_default();
    let label = family_label(&family);
    let mut matching: Vec<&ListedGame> = state.games.iter().filter(|g| similar(g, &family)).collect();
    matching.sort_by(|a, b| b.players.cmp(&a.players));
    let players: u32 = matching.iter().map(|g| g.players).sum();
    let summary = if state.received.is_none() {
        format!("{label} rooms")
    } else {
        format!(
            "{label}: {} {} · {players} {} · {} listed",
            matching.len(),
            if matching.len() == 1 { "room" } else { "rooms" },
            if players == 1 { "player" } else { "players" },
            state.games.len()
        )
    };
    let can_refresh = app.worker.is_some() && !state.waiting();
    let header = row![
        text(summary).size(14).color(p::GOLD).width(Fill),
        toggler(state.show_all)
            .label("Show all")
            .size(18)
            .text_size(13)
            .on_toggle(Message::GameListAll),
        effects::hover(
            button(text("Refresh").size(14).color(p::GOLD))
                .padding([0, 4])
                .style(p::inset)
                .on_press_maybe(can_refresh.then_some(Message::GameListRefresh)),
            can_refresh,
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let status = if app.worker.is_none() {
        "Start hosting to see the game list.".to_owned()
    } else if let Some(note) = &state.note {
        note.clone()
    } else if state.waiting() {
        "Asking the game…".to_owned()
    } else if state.unanswered() {
        "No answer from the game yet. It may only send the list on some screens.".to_owned()
    } else if let Some(at) = state.received {
        format!("Updated {} s ago · refreshes every {} s while this tab is open", at.elapsed().as_secs(), AUTO_REFRESH.as_secs())
    } else {
        String::new()
    };

    let own = app.lobby.as_ref().map(|lobby| lobby.name.as_str());
    let mut shown: Vec<(&ListedGame, bool)> = if state.show_all {
        let mut all: Vec<(&ListedGame, bool)> =
            state.games.iter().map(|g| (g, similar(g, &family))).collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.players.cmp(&a.0.players)));
        all
    } else {
        matching.iter().map(|g| (*g, true)).collect()
    };
    shown.truncate(200);
    let mut list = column![].spacing(6);
    if state.received.is_some() && shown.is_empty() {
        list = list.push(muted(if state.show_all {
            "No games listed.".to_owned()
        } else {
            format!("No {label} rooms listed right now. Turn on Show all to see every game.")
        }));
    }
    for (game, alike) in shown {
        let yours = own.is_some_and(|name| name == game.name);
        let name = match (game.name.is_empty(), yours) {
            (true, _) => "(no name)".to_owned(),
            (false, true) => format!("{} (yours)", game.name),
            (false, false) => game.name.clone(),
        };
        let details: Vec<&str> = [game.map.as_str(), game.host.as_str(), game.region.as_str()]
            .into_iter()
            .filter(|d| !d.is_empty())
            .collect();
        let mut info = column![text(name).size(14).color(if (alike && state.show_all) || yours {
            p::GOLD
        } else {
            p::TEXT
        })];
        if !details.is_empty() {
            info = info.push(muted(details.join(" · ")).size(12));
        }
        list = list.push(
            row![
                text(format!("{}/{}", game.players, game.max_players))
                    .size(14)
                    .color(p::MUTED)
                    .width(48),
                container(info).width(Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    column![
        header,
        muted(status).size(12),
        scrollable(container(list).padding(iced::Padding { right: 10.0, ..Default::default() }).width(Fill))
            .style(p::scrollbar)
            .height(Fill),
    ]
    .spacing(6)
    .height(Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_label_is_title_case_without_version() {
        assert_eq!(family_label(&map_family("Direct Strike 6.5.13f.w3x")), "Direct Strike");
        assert_eq!(family_label(&[]), "Your map");
    }

    #[test]
    fn waiting_then_unanswered_then_answered() {
        let mut state = GameListState::default();
        assert!(state.due());
        state.asked();
        assert!(state.waiting() && !state.unanswered() && !state.due());
        state.requested = Some(Instant::now() - ANSWER_WAIT);
        assert!(!state.waiting() && state.unanswered());
        state.answered(Vec::new());
        assert!(!state.waiting() && !state.unanswered());
    }
}
