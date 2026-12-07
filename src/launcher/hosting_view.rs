use super::{
    app::{App, Field, Message, SideTab},
    art::{self, Icon},
    backdrop_view as bg,
    effects,
    frame_art::Frame,
    motion::Menu,
    palette as p,
    select::select,
    widgets::{action, field, field_enabled, label, muted},
};
use ghost_reforged::ds_report::{self, DsStats, Lookup};
use iced::{
    Alignment, Element, Fill, Length,
    widget::{button, column, container, row, scrollable, space, text, text_input},
};

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let idle = app.worker.is_none();
    let editable = idle && !app.picking && app.store.is_some();
    let selector: Element<'_, Message> = if editable {
        select(
            app,
            Menu::Profile,
            app.form.profile.title.clone(),
            app.profiles
                .items
                .iter()
                .enumerate()
                .map(|(index, p)| (p.title.clone(), Message::SelectProfile(index))),
        )
    } else {
        effects::skin(
            container(text(&app.form.profile.title).size(16))
                .padding([8, 14])
                .width(Fill)
                .style(p::panel),
            Frame::Input,
        )
    };
    let map = effects::skin(
        container(text(app.form.profile.map_label()).size(15))
            .padding([10, 14])
            .width(Fill)
            .style(p::panel),
        Frame::Input,
    );
    let threshold = select(
        app,
        Menu::StartRule,
        if app.form.profile.require_full {
            "Full"
        } else {
            "Minimum players"
        }
        .into(),
        [
            ("Full".into(), Message::RequireFull(true)),
            ("Minimum players".into(), Message::RequireFull(false)),
        ],
    );
    let mut start_rule = column![label("Auto start", Icon::Power), threshold].spacing(2);
    if !app.form.profile.require_full {
        start_rule = start_rule.push(space().height(3)).push(field(
            "Minimum players",
            &app.form.players,
            Field::Players,
        ));
    }
    let controls = if idle {
        row![action("Host", Message::Host, editable)]
    } else {
        let stopping = app.hosting_status == "Stopping…";
        // One contextual button, like W3Champions' single Play/Cancel button: Force
        // start in the lobby, Leave game during a match.
        let first = if app.in_game {
            action(
                if super::game_controls::armed(app.leave_armed) {
                    "Confirm leave"
                } else {
                    "Leave game"
                },
                Message::LeaveGame,
                !stopping,
            )
        } else {
            action(
                "Force start",
                Message::Start,
                !stopping && app.lobby.as_ref().is_some_and(|l| l.can_start),
            )
        };
        row![first, action("Stop Hosting", Message::Stop, !stopping)]
    }
    .spacing(12);
    let settings: Element<'_, Message> = if app.settings_open {
        column![
            column![
                // The toggle shares the Profile label row, so the expanded layout
                // keeps its original height and positions.
                row![
                    container(label("Profile", Icon::User)).width(Fill),
                    toggle("Hide host settings ▴"),
                ]
                .align_y(Alignment::Center),
                row![
                    selector,
                    action(
                        "New",
                        Message::NewProfile,
                        editable && app.profiles.items.len() < 30
                    )
                ]
                .spacing(9)
                .align_y(Alignment::Center)
            ]
            .spacing(2),
            column![
                label("Map", Icon::Map),
                row![map, action("Browse", Message::Browse, idle && !app.picking)]
                    .spacing(9)
                    .align_y(Alignment::Center)
            ]
            .spacing(2),
            row![
                field_enabled(
                    "Game name",
                    &app.form.profile.lobby_pattern,
                    Field::Pattern,
                    idle
                ),
                column![
                    space().height(20),
                    action(
                        "Use map name",
                        Message::MapName,
                        editable && app.form.profile.map.is_some()
                    )
                ]
            ]
            .spacing(8)
            .align_y(Alignment::End),
            super::name_edit::tools(app),
            row![
                field_enabled("Next number", &app.form.number, Field::Number, idle),
                start_rule
            ]
            .spacing(24),
            ds_filter(app),
            seat_picker(app),
        ]
        .spacing(12)
        .into()
    } else {
        column![
            row![
                text("Host settings").size(16).color(p::GOLD).width(Fill),
                toggle("Edit ▾"),
            ]
            .align_y(Alignment::Center),
            settings_grid(app),
        ]
        .spacing(6)
        .into()
    };
    let padded = |content: Element<'a, Message>| {
        container(content).padding(iced::Padding {
            right: 10.0,
            ..Default::default()
        })
    };
    // While editing, the form takes the whole panel. Folded settings and the
    // selected lower tab scroll independently.
    let top = scrollable(padded(settings).width(Fill)).style(p::scrollbar);
    let (top, activity): (Element<'_, Message>, Element<'_, Message>) = if app.settings_open {
        (
            container(top).height(Fill).into(),
            space().height(0).into(),
        )
    } else {
        (
            container(top.height(Length::Shrink))
                .max_height(TOP_FOLDED_MAX)
                .into(),
            {
                let mut panel = column![iced::widget::rule::horizontal(1), side_tabs(app)]
                    .spacing(8)
                    .height(Fill);
                let selected = if app.side_tab == SideTab::LastGame && !has_post_game_tab(app) {
                    SideTab::Activity
                } else {
                    app.side_tab
                };
                panel = match selected {
                    SideTab::Activity => panel.push(
                        scrollable(padded(activity_list(app)).width(Fill))
                            .style(p::scrollbar)
                            .height(Fill),
                    ),
                    SideTab::Chat => panel
                        .push(
                            scrollable(padded(chat_list(app)).width(Fill))
                                .style(p::scrollbar)
                                .height(Fill),
                        )
                        .push(chat_input(app)),
                    SideTab::LastGame => panel.push(
                        scrollable(padded(post_game(app)).width(Fill))
                            .style(p::scrollbar)
                            .height(Fill),
                    ),
                };
                panel.into()
            },
        )
    };
    let left = effects::frame(
        container(
            // No big panel title: the status bar already names what is hosted, so the
            // settings start right under the border.
            container(column![top, activity].spacing(12).height(Fill))
                .padding(PANEL_PADDING)
                .height(Fill),
        )
        .height(Fill)
        .style(p::panel),
    );
    // Game View is optional: the lobby gets the full height unless it is switched on.
    let right_body: Element<'_, Message> = if app.show_game_list {
        container(super::game_list_view::view(app))
            .padding(PANEL_PADDING)
            .width(Fill)
            .height(Fill)
            .style(p::panel)
            .into()
    } else if app.show_preview {
        column![lobby(app), super::preview_view::thumbnail(app)]
            .spacing(bg::PREVIEW_GAP)
            .height(Fill)
            .into()
    } else {
        lobby(app)
    };
    let tab = |label: &'static str, show: bool| {
        let active = app.show_game_list == show;
        button(text(label).size(15).color(if active { p::GOLD } else { p::MUTED }))
            .padding([4, 10])
            .style(p::inset)
            .on_press_maybe((!active).then_some(Message::GameListTab(show)))
    };
    let right = column![row![tab("Lobby", false), tab("Game list", true)].spacing(8), right_body]
        .spacing(6)
        .height(Fill);
    column![
        status_bar(app, controls),
        row![
            container(left).width(Length::FillPortion(bg::SETTINGS_PORTION)).height(Fill),
            container(right).width(Length::FillPortion(bg::LOBBY_PORTION)).height(Fill)
        ]
        .spacing(bg::COLUMNS_GAP)
        .height(Fill)
    ]
    .spacing(bg::ROW_GAP)
    .into()
}

/// Full-width bar above both columns: what is being hosted, its state, and the main
/// buttons, so the essentials are visible without reading either panel.
fn status_bar<'a>(app: &'a App, controls: iced::widget::Row<'a, Message>) -> Element<'a, Message> {
    let idle = app.worker.is_none();
    // What is hosted: the live lobby, the running match, or the next game's name.
    let joined = app.worker.is_none().then_some(app.game_list.joined_lobby.as_ref()).flatten();
    let title = if let Some(lobby) = &app.lobby {
        lobby.name.clone()
    } else if let Some(lobby) = joined {
        lobby.name.clone()
    } else if app.in_game {
        app.last_game
            .as_ref()
            .map(|game| game.lobby.clone())
            .unwrap_or_else(|| "Match".into())
    } else {
        let number = app
            .form
            .number
            .trim()
            .parse()
            .unwrap_or(app.form.profile.next_number);
        app.form.profile.lobby_name(number)
    };
    // Colour codes are part of the name sent to the game; show the plain text here.
    let title = ghost_reforged::colors::plain(&title);
    let caption = if joined.is_some() {
        "Joined"
    } else if idle && app.lobby.is_none() && !app.in_game {
        "Next game"
    } else {
        ""
    };
    // Line 1: name and live state. Line 2: today's totals and the single most
    // important message. The player count lives in the lobby panel only.
    let mut first = row![text(title).font(art::LABEL).size(21).color(p::GOLD)]
        .spacing(12)
        .align_y(Alignment::Center);
    if !caption.is_empty() {
        first = first.push(muted(caption));
    }
    first = first.push(status_line(app));
    let notice = (!app.notice.is_empty() && app.notice != app.hosting_status)
        .then(|| (app.notice.as_str(), if app.notice_error { p::ERROR } else { p::MUTED }));
    // Only actionable map news reaches the bar; the version is in Host settings.
    let ds = super::ds_maps::status_action(app);
    let today = text(today_line(app)).size(13).color(p::TEXT);
    let second: Element<'_, Message> = if app.battlenet == Some(ghost_reforged::battlenet::State::SignedOut) {
        row![
            today,
            muted("·"),
            text("Battle.net is not signed in.").size(13).color(p::GOLD),
            effects::hover(
                button(text("Open Battle.net ▸").size(13).color(p::GOLD))
                    .padding([0, 4])
                    .style(p::inset)
                    .on_press(Message::OpenBattleNet),
                true,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    } else {
        // Priority: error notice, Direct Strike map action, other notice.
        let error = notice.filter(|(_, c)| *c == p::ERROR);
        let extra: Option<Element<'_, Message>> = match (error, ds) {
            (Some((line, color)), _) => Some(one_line(line, 13, color)),
            (None, Some(action)) => Some(action),
            (None, None) => notice.map(|(line, color)| one_line(line, 13, color)),
        };
        match extra {
            Some(extra) => row![today, muted("·"), extra]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            None => today.into(),
        }
    };
    let info = column![first, second].spacing(4);
    let preview = effects::hover(
        button(
            row![
                art::icon(Icon::Eye, 22.0),
                text(if app.show_preview { "Hide view" } else { "Game view" })
                    .size(14)
                    .color(p::GOLD)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([6, 10])
        .style(p::inset)
        .on_press(Message::TogglePreview),
        true,
    );
    // Keep the main actions beside the status, with session controls below them.
    let side = row![preview, controls.spacing(12)].spacing(14).align_y(Alignment::Center);
    let status = effects::frame(
        container(
            row![container(info).width(Fill).clip(true), side]
                .spacing(14)
                .align_y(Alignment::Center),
        )
        .padding([12, 22])
        .width(Fill)
        .height(bg::STATUS_HEIGHT)
        .center_y(bg::STATUS_HEIGHT)
        .style(p::panel),
    );
    column![status, game_tools(app)].spacing(6).into()
}

/// "Today: 3 games · 1:12:05 in game" (games started as a player, time in a match only).
fn today_line(app: &App) -> String {
    let history = &app.history;
    let today = history
        .days
        .iter()
        .find(|day| Some(day.date.as_str()) == history.today.as_deref());
    match today {
        Some(day) => format!(
            "Today: {} {} · {} in game",
            day.games,
            if day.games == 1 { "game" } else { "games" },
            super::journal::duration(day.playing)
        ),
        None if history.error.is_some() => "Today: play totals unavailable (see History)".into(),
        None => "Today: 0 games · 0:00 in game".into(),
    }
}

/// "Your seat" only matters when playing as host on a Direct Strike map.
fn seat_applies(app: &App) -> bool {
    let profile = &app.form.profile;
    profile.player_host
        && profile
            .map
            .as_deref()
            .is_some_and(ghost_reforged::config::is_direct_strike_map)
}

/// Host settings → Your seat (Direct Strike, Play as host). Live: a change moves you now.
fn seat_picker(app: &App) -> Element<'_, Message> {
    if !seat_applies(app) {
        return column![].into();
    }
    column![
        muted("Your seat (Direct Strike)"),
        select(
            app,
            Menu::Seat,
            app.form.profile.seat.label(),
            super::options_view::seat_choices(),
        ),
        muted("Random = any free colour, picked again for each lobby (red = stay put)."),
    ]
    .spacing(4)
    .into()
}

/// Space between a panel's ornate border and its content.
const PANEL_PADDING: iced::Padding = iced::Padding {
    top: 18.0,
    right: 22.0,
    bottom: 18.0,
    left: 22.0,
};

fn welcome_switch(app: &App) -> Element<'_, Message> {
    let welcome = &app.form.profile.welcome;
    let applies = app.form.profile.effective_welcome().enabled;
    let label = match (welcome.enabled, applies) {
        (true, true) => "Welcome",
        (true, false) => "Welcome (off: not Direct Strike)",
        (false, _) => "Welcome",
    };
    iced::widget::toggler(welcome.enabled)
        .label(label)
        .size(16)
        .text_size(13)
        .on_toggle(Message::Welcome)
        .into()
}

/// Top session controls, visible independently of the Lobby and Game list tabs.
/// Exit W3 retains its existing confirmation behavior during a match.
fn game_tools(app: &App) -> Element<'_, Message> {
    use super::game_controls::{armed, game_running};
    let mut tools = row![].spacing(18).align_y(Alignment::Center);
    if app.form.profile.player_host && app.worker.is_some() && app.hosting_requested {
        tools = tools.push(
            iced::widget::toggler(app.stop_after_match)
                .label("Stop hosting after this match")
                .size(20)
                .text_size(14)
                .on_toggle(Message::StopAfterMatch),
        );
    }
    // Play as host and joining only: the observer bot always keeps the game hidden.
    if app.form.profile.player_host || app.worker.is_none() {
        tools = tools.push(iced::widget::tooltip(
            iced::widget::toggler(app.form.profile.run_in_background)
                .label("W3 in background")
                .size(20)
                .text_size(14)
                .on_toggle(Message::RunInBackground),
            container(
                text(
                    "Hide Warcraft III until a match starts, and hide it again when the match ends. \
                     Turn off to show it now.",
                )
                .size(13),
            )
            .padding(8)
            .max_width(320)
            .style(p::panel),
            iced::widget::tooltip::Position::Bottom,
        ));
    }
    tools = tools.push(
        iced::widget::toggler(app.form.profile.exit_game_on_stop)
            .label("Stop also exits W3")
            .size(20)
            .text_size(14)
            .on_toggle(Message::ExitOnStop),
    );
    tools = tools.push(space().width(Fill));
    if game_running(app.game) || app.exiting_game {
        let caption = if app.exiting_game {
            "Closing W3…"
        } else if armed(app.exit_armed) {
            "Click again to exit ▸"
        } else {
            "Exit W3 ▸"
        };
        let link = button(text(caption).size(14).color(p::GOLD))
            .padding([6, 12])
            .style(p::inset)
            .on_press_maybe((!app.exiting_game).then_some(Message::ExitGame));
        tools = tools.push(effects::hover(link, !app.exiting_game));
    }
    container(tools)
        .padding([6, 22])
        .width(Fill)
        .style(p::panel)
        .into()
}

/// One lobby row: number, name, level, slot menu, Kick/Ban; the host's own row is plain.
fn slot_row<'a>(
    app: &'a App,
    lobby: &'a ghost_reforged::hosting::Snapshot,
    slot: &'a ghost_reforged::hosting::Slot,
) -> Element<'a, Message> {
    if slot.own {
        return container(
            row![
                muted(format!("{:02}", slot.number + 1)).width(30),
                color_dot(slot.color),
                text(format!("{} (you)", slot.name)).size(15).color(p::GOLD).width(Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([9, 0])
        .into();
    }
    let name = if slot.status == 0 {
        "Open slot".into()
    } else if slot.status == 1 {
        "Closed slot".into()
    } else if slot.computer {
        "Computer".into()
    } else if slot.name.is_empty() {
        format!("Player {}", slot.number + 1)
    } else {
        slot.name.clone()
    };
    // Levels are shown in the Players section, not squeezed beside the name.
    let name = text(name).size(15).width(Fill);
    let dot = if slot.status == 2 { slot.color } else { None };
    let mut item = row![muted(format!("{:02}", slot.number + 1)).width(30), color_dot(dot), name]
    .spacing(8)
    .align_y(Alignment::Center);
    if slot.status == 2 && !slot.computer && !slot.name.is_empty() {
        item = item.push(together_badge(app, &slot.name));
        item = item.push(level_badge(app, &slot.name));
    }
    if slot.observer {
        item = item.push(muted("Observer"));
    }
    let choices = lobby.slot_actions(slot.number);
    if !choices.is_empty() {
        item = item.push(
            container(select(
                app,
                Menu::Slot(slot.number),
                "Slot".into(),
                choices.into_iter().map(|(action, request)| {
                    (action.label().into(), Message::Slot(request))
                }),
            ))
            .width(88),
        );
    }
    if slot.status == 2 && !slot.computer {
        let target = lobby.kick_target(slot.number);
        item = item.push(super::widgets::optional_action(
            "Kick",
            target.clone().map(Message::Kick),
        ));
        item = item.push(super::widgets::optional_action(
            "Ban",
            target.map(Message::Ban),
        ));
    }
    let mut entry = column![item].spacing(8);
    if let Some((pending, reason)) = &app.ban_prompt
        && slot.status == 2
        && lobby.kick_target(slot.number).as_ref() == Some(pending)
    {
        entry = entry.push(ban_prompt(pending.name(), reason));
    }
    container(entry).padding([9, 0]).into()
}

/// Warcraft III player colours, `commands::COLORS` order.
pub(super) const PLAYER_RGB: [(u8, u8, u8); 24] = [
    (255, 3, 3), (0, 66, 255), (28, 230, 185), (84, 0, 129), (255, 252, 0), (254, 138, 14),
    (32, 192, 0), (229, 91, 176), (149, 150, 151), (126, 191, 241), (16, 98, 70), (78, 42, 4),
    (155, 0, 0), (0, 0, 195), (0, 234, 255), (190, 0, 254), (235, 205, 135), (248, 164, 139),
    (191, 255, 128), (220, 185, 235), (40, 40, 40), (235, 240, 255), (0, 120, 30), (164, 111, 51),
];

/// A small round swatch in the player's colour (empty space when unknown).
fn color_dot<'a>(color: Option<u8>) -> Element<'a, Message> {
    let Some(&(r, g, b)) = color.and_then(|c| PLAYER_RGB.get(c as usize)) else {
        return space().width(12).into();
    };
    let fill = iced::Color::from_rgb8(r, g, b);
    container(space())
        .width(12)
        .height(12)
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: iced::Border {
                radius: 6.0.into(),
                width: 1.0,
                color: iced::Color::from_rgba(1.0, 1.0, 1.0, 0.35),
            },
            ..Default::default()
        })
        .into()
}

/// Show the lobby as Team 1 / Team 2 (Direct Strike maps).
fn ds_teams(app: &App) -> bool {
    app.form
        .profile
        .map
        .as_deref()
        .is_some_and(ghost_reforged::config::is_direct_strike_map)
}

fn lobby(app: &App) -> Element<'_, Message> {
    // Not hosting, but in a room you joined: show that lobby instead of the preview.
    if app.worker.is_none()
        && let Some(joined) = &app.game_list.joined_lobby
    {
        return joined_lobby(app, joined);
    }
    // While a match runs there is no lobby; show who is playing in the same panel.
    if app.in_game
        && app.lobby.is_none()
        && let Some(game) = app.last_game.as_ref().filter(|g| !g.players.is_empty())
    {
        return game_panel(app, game);
    }
    let mut players = column![].spacing(0).width(Fill);
    let (_name, count) = if let Some(lobby) = &app.lobby {
        if ds_teams(app) {
            // Direct Strike: odd positions (1, 3, 5…) are Team 1, even ones Team 2.
            for (team, title) in [(0u8, "Team 1"), (1u8, "Team 2")] {
                players = players.push(container(text(title).size(15).color(p::GOLD)).padding([6, 0]));
                for slot in lobby.slots.iter().filter(|s| !s.observer && s.number % 2 == team) {
                    players = players.push(slot_row(app, lobby, slot));
                }
            }
            let watchers: Vec<_> = lobby.slots.iter().filter(|s| s.observer && !s.own).collect();
            if !watchers.is_empty() {
                players = players.push(container(text("Observers").size(15).color(p::GOLD)).padding([6, 0]));
                for slot in watchers {
                    players = players.push(slot_row(app, lobby, slot));
                }
            }
        } else {
            for slot in lobby.slots.iter().filter(|s| !s.own) {
                players = players.push(slot_row(app, lobby, slot));
            }
        }
        (
            ghost_reforged::colors::plain(&lobby.name),
            format!("{} / {}", lobby.humans, lobby.player_capacity()),
        )
    } else {
        let capacity = app.form.players.parse::<u8>().unwrap_or(4).clamp(1, 23);
        for index in 0..capacity {
            players = players.push(
                container(
                    row![
                        muted(format!("{:02}", index + 1)).width(30),
                        text("Open slot").font(art::LABEL).size(15).color(p::MUTED)
                    ]
                    .spacing(8),
                )
                .padding([8, 0]),
            );
        }
        (
            ghost_reforged::colors::plain(
                &app.form.profile.lobby_name(app.form.number.parse().unwrap_or(1)),
            ),
            format!("0 / {capacity}"),
        )
    };
    let own = app
        .lobby
        .as_ref()
        .and_then(|l| l.slots.iter().find(|s| s.own));
    // In player mode your own row is in the list already; in observer mode it is not,
    // so the session bar names you there.
    let role = match own {
        Some(slot) if slot.observer => Some(format!("You: {} · Observer", slot.name)),
        Some(slot) => Some(format!("You: slot {}", slot.number + 1)),
        None => Some(host_role(None, app.form.profile.player_host)),
    };
    let caption = if app.lobby.is_some() {
        "Players"
    } else if app.worker.is_some() {
        "Waiting for the lobby…"
    } else {
        "Lobby preview"
    };
    // Small lobbies (Direct Strike: 6 players) leave the bottom half empty: the list
    // takes only the height it needs and the map's own preview picture fills the rest.
    let slots = app
        .lobby
        .as_ref()
        .map_or_else(|| app.form.players.parse::<usize>().unwrap_or(4), |l| l.slots.len());
    let list = scrollable(container(players).padding(iced::Padding {
        right: 10.0,
        ..Default::default()
    }))
    .style(p::scrollbar);
    let contents = with_map_card(app, panel_header(app, caption, count, role), list.into(), slots);
    effects::frame(
        container(contents)
            .padding(PANEL_PADDING)
            .height(Fill)
            .style(p::panel),
    )
}

/// A lobby you joined (someone else hosts it): read-only roster, colours and observers.
/// Kick, ban and slot controls only exist in lobbies you host.
fn joined_lobby<'a>(app: &'a App, lobby: &'a ghost_reforged::hosting::Snapshot) -> Element<'a, Message> {
    let mut players = column![].spacing(0).width(Fill);
    let row_for = |slot: &'a ghost_reforged::hosting::Slot| -> Element<'a, Message> {
        let (label, color) = if slot.status == 2 && !slot.computer {
            (slot.name.clone(), if slot.own { p::GOLD } else { p::TEXT })
        } else if slot.computer {
            ("Computer".to_string(), p::MUTED)
        } else if slot.status == 1 {
            ("Closed".to_string(), p::MUTED)
        } else {
            ("Open slot".to_string(), p::MUTED)
        };
        let mut line = row![
            muted(format!("{:02}", slot.number + 1)).width(30),
            text(label).font(art::LABEL).size(15).color(color).width(Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if slot.own {
            line = line.push(muted("You"));
        } else if slot.status == 2 && !slot.computer {
            line = line.push(together_badge(app, &slot.name));
        }
        container(line).padding([8, 0]).into()
    };
    for slot in lobby.slots.iter().filter(|s| !s.observer) {
        players = players.push(row_for(slot));
    }
    let watchers: Vec<_> = lobby.slots.iter().filter(|s| s.observer && s.status == 2).collect();
    if !watchers.is_empty() {
        players = players.push(container(text("Observers").size(15).color(p::GOLD)).padding([6, 0]));
        for slot in watchers {
            players = players.push(row_for(slot));
        }
    }
    let role = lobby.slots.iter().find(|s| s.own).map(|slot| {
        if slot.observer { "You: Observer".to_string() } else { format!("You: slot {}", slot.number + 1) }
    });
    let count = format!("{} / {}", lobby.humans, lobby.player_capacity());
    let header = column![
        row![
            text("Joined lobby").size(16).color(p::GOLD),
            space().width(Fill),
            muted(role.unwrap_or_default()),
            muted(count),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        muted("Someone else hosts this room. Chat from the Chat tab; Host leaves it first.").size(12),
        iced::widget::rule::horizontal(1),
    ]
    .spacing(6);
    let list = scrollable(container(players).padding(iced::Padding {
        right: 10.0,
        ..Default::default()
    }))
    .style(p::scrollbar)
    .height(Fill);
    effects::frame(
        container(column![header, list].spacing(9).height(Fill))
            .padding(PANEL_PADDING)
            .height(Fill)
            .style(p::panel),
    )
}

/// Up to this many slots the player list shrinks to fit and the map preview fills the
/// rest of the panel. Bigger lobbies keep the whole height for the list.
const MAP_CARD_MAX_SLOTS: usize = 12;

/// Header, player list and map preview (small lobbies only).
fn with_map_card<'a>(
    app: &'a App,
    header: Element<'a, Message>,
    list: Element<'a, Message>,
    slots: usize,
) -> iced::widget::Column<'a, Message> {
    let show_card = slots <= MAP_CARD_MAX_SLOTS && app.form.profile.map.is_some();
    let mut contents = column![header].spacing(9).height(Fill);
    if show_card {
        contents = contents
            .push(container(list).height(Length::Shrink))
            .push(iced::widget::rule::horizontal(1))
            .push(map_card(app));
    } else {
        contents = contents.push(container(list).height(Fill));
    }
    contents
}

/// The selected map's own preview picture (or minimap), with its file name.
fn map_card(app: &App) -> Element<'_, Message> {
    let preview = &app.map_preview;
    let picture: Element<'_, Message> = match (&preview.image, &preview.note) {
        (Some(handle), _) => iced::widget::image(handle.clone())
            .content_fit(iced::ContentFit::Contain)
            .width(Fill)
            .height(Fill)
            .into(),
        (None, Some(note)) => container(muted(note.clone())).center_x(Fill).center_y(Fill).into(),
        (None, None) => container(muted("Loading map preview…")).center_x(Fill).center_y(Fill).into(),
    };
    column![
        container(picture).width(Fill).height(Fill),
        container(muted(app.form.profile.map_label())).center_x(Fill),
    ]
    .spacing(6)
    .height(Fill)
    .into()
}

/// Small gold panel title with a right-aligned detail (count, state).
fn panel_header<'a>(app: &'a App, title: &'a str, detail: String, role: Option<String>) -> Element<'a, Message> {
    let mut heading = row![text(title).size(16).color(p::GOLD), welcome_switch(app), space().width(Fill)]
        .spacing(12).align_y(Alignment::Center);
    if let Some(role) = role {
        heading = heading.push(muted(role));
    }
    column![
        heading.push(muted(detail)),
        iced::widget::rule::horizontal(1),
    ]
    .spacing(6)
    .into()
}

/// How the host's own slot is labelled: the live lobby wins over the profile setting.
fn host_role(own: Option<&ghost_reforged::hosting::Slot>, player_host: bool) -> String {
    match own {
        Some(slot) if slot.observer => "Observer".into(),
        Some(slot) => format!("Host · slot {}", slot.number + 1),
        None if player_host => "Host".into(),
        None => "Observer".into(),
    }
}

/// A small text link that shows or hides the host settings. Kept no taller than a label.
fn toggle<'a>(caption: &'static str) -> Element<'a, Message> {
    effects::hover(
        button(text(caption).size(14).color(p::GOLD))
            .padding([0, 4])
            .style(p::inset)
            .on_press(Message::ToggleHostSettings),
        true,
    )
}

/// Labelled rows shown while the host settings are folded: (label, value).
pub(super) fn settings_rows(app: &App) -> Vec<(&'static str, String)> {
    let profile = &app.form.profile;
    let start = if profile.require_full {
        "Full".to_string()
    } else {
        format!("{} players", app.form.players.trim())
    };
    let (level, matches) = filter_minimums(app);
    let filter = match (level, matches) {
        (0, 0) => "off".to_string(),
        (level, 0) => format!("level {level}+"),
        (0, matches) => format!("{matches}+ matches"),
        (level, matches) => format!("level {level}+ · {matches}+ matches"),
    };
    let rehost = if profile.rehosts() { "on" } else { "OFF (stops after 1 game)" }.to_string();
    let mut rows = vec![("Map", profile.map_label())];
    if let Some(version) = super::ds_maps::version_row(app) {
        rows.push(("Map version", version));
    }
    rows.extend([
        ("Auto start", start),
        ("DS filter", filter),
        ("Rehost", rehost),
    ]);
    if !profile
        .map
        .as_deref()
        .is_some_and(ghost_reforged::config::is_direct_strike_map)
    {
        rows.push(("Map type", "Other (DS features off)".into()));
    }
    if seat_applies(app) {
        rows.push(("Your seat", profile.seat.label()));
    }
    if profile.player_host {
        rows.push((
            "Auto-exit",
            if profile.auto_quit {
                format!("on · {} s", profile.auto_quit_delay_seconds)
            } else {
                "off".into()
            },
        ));
    }
    rows
}

/// The folded settings as two columns of label/value pairs.
fn settings_grid(app: &App) -> Element<'_, Message> {
    let rows = settings_rows(app);
    let cell = |(label, value): &(&'static str, String)| {
        row![
            muted(*label).width(88),
            text(value.clone()).size(14).width(Fill)
        ]
        .spacing(8)
        .align_y(Alignment::Center)
    };
    // Map and its version are long: full width. The short values pair up.
    let mut grid = column![].spacing(4);
    let wide_count = rows.iter().take_while(|(label, _)| label.starts_with("Map") && *label != "Map type").count();
    let (wide, short) = rows.split_at(wide_count);
    for item in wide {
        grid = grid.push(cell(item));
    }
    for pair in short.chunks(2) {
        let mut line = row![].spacing(16);
        for item in pair {
            line = line.push(container(cell(item)).width(Fill));
        }
        if pair.len() == 1 {
            line = line.push(space().width(Fill));
        }
        grid = grid.push(line);
    }
    grid.into()
}

/// Coloured dot and the bot's current state, next to Host / Stop.
fn status_line(app: &App) -> Element<'_, Message> {
    let (color, label) = if app.worker.is_none() {
        (p::MUTED, app.hosting_status.as_str())
    } else if app.in_game {
        (p::GOLD, "In game")
    } else if app.lobby.is_some() {
        (p::ACCENT, app.hosting_status.as_str())
    } else {
        (iced::Color::from_rgb8(96, 150, 235), app.hosting_status.as_str())
    };
    let dot = container(space())
        .width(10)
        .height(10)
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: iced::Border {
                radius: 5.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });
    let mut line = row![dot].spacing(8).align_y(Alignment::Center).width(Fill);
    // Running time while hosting: "● 1:23:45 · Lobby open".
    if let Some(since) = app.hosting_since.filter(|_| app.worker.is_some()) {
        line = line.push(
            text(format!("{} ·", super::journal::duration(since.elapsed().as_secs())))
                .size(14)
                .color(color),
        );
    }
    line.push(one_line(label, 14, color)).into()
}

/// Longest status or notice shown in the status bar before "…". The full text is in a
/// tooltip and on the Activity page.
const STATUS_CHARS: usize = 90;

/// `text` shortened to `STATUS_CHARS` on one line, never wrapping into a second line
/// that the fixed-height status bar would crop.
pub(super) fn shorten(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= STATUS_CHARS {
        flat
    } else {
        let cut: String = flat.chars().take(STATUS_CHARS - 1).collect();
        format!("{}…", cut.trim_end())
    }
}

fn one_line<'a>(value: &str, size: u32, color: iced::Color) -> Element<'a, Message> {
    let line = text(shorten(value))
        .size(size)
        .color(color)
        .wrapping(iced::widget::text::Wrapping::None)
        .width(Fill);
    if shorten(value) == value {
        return line.into();
    }
    iced::widget::tooltip(
        line,
        container(text(value.to_string()).size(13).width(Length::Fixed(420.0)))
            .padding(10)
            .style(p::panel),
        iced::widget::tooltip::Position::Bottom,
    )
    .into()
}

#[cfg_attr(not(test), allow(dead_code))]
/// One line describing the collapsed settings: game name, auto start and filter.
pub(super) fn settings_summary(app: &App) -> String {
    let number = app.form.number.trim().parse().unwrap_or(app.form.profile.next_number);
    let start = if app.form.profile.require_full {
        "Auto start: Full".to_string()
    } else {
        format!("Auto start: {} players", app.form.players.trim())
    };
    let (level, matches) = filter_minimums(app);
    let filter = match (level, matches) {
        (0, 0) => "Filter off".to_string(),
        (level, 0) => format!("Min level {level}"),
        (0, matches) => format!("Min {matches} matches"),
        (level, matches) => format!("Min level {level} · {matches} matches"),
    };
    let after = if app.form.profile.rehosts() {
        "Rehost: on"
    } else {
        "Rehost: OFF (stops after 1 game)"
    };
    format!(
        "{} · {start} · {filter} · {after}",
        ghost_reforged::colors::plain(&app.form.profile.lobby_name(number))
    )
}

/// One row of the Players section: (level, matches, status, colour).
pub(super) fn player_row(
    name: &str,
    lookup: Option<Option<DsStats>>,
    min_level: u32,
    min_matches: u32,
) -> (String, String, &'static str, iced::Color) {
    let filter_on = min_level > 0 || min_matches > 0;
    let dash = || ("—".to_string(), "—".to_string());
    match lookup {
        Some(Some(stats)) => {
            let status = if ds_report::rejects(min_level, min_matches, Lookup::Found(stats)) {
                ("Below minimum", p::ERROR)
            } else if filter_on {
                ("Passed", p::ACCENT)
            } else {
                ("Found", p::ACCENT)
            };
            (stats.level.to_string(), stats.matches.to_string(), status.0, status.1)
        }
        Some(None) => {
            let (level, matches) = dash();
            let color = if filter_on { p::ERROR } else { p::MUTED };
            (level, matches, "Not on W3C", color)
        }
        None if !name.contains('#') => {
            let (level, matches) = dash();
            (level, matches, "No BattleTag", p::MUTED)
        }
        None => {
            let (level, matches) = dash();
            (level, matches, "Checking…", p::MUTED)
        }
    }
}

fn filter_minimums(app: &App) -> (u32, u32) {
    (
        app.form.min_ds_level.trim().parse().unwrap_or(0),
        app.form.min_ds_matches.trim().parse().unwrap_or(0),
    )
}

/// Live Direct Strike filter: editable while hosting, applied about half a second after typing.
fn ds_filter(app: &App) -> Element<'_, Message> {
    let (level, matches) = filter_minimums(app);
    let summary = match (level, matches) {
        (0, 0) => "Filter off".to_string(),
        (level, 0) => format!("Kicking below level {level}"),
        (0, matches) => format!("Kicking below {matches} matches"),
        (level, matches) => format!("Kicking below level {level} or {matches} matches"),
    };
    column![
        row![
            text("Direct Strike filter").size(16).color(p::GOLD).width(Fill),
            muted(summary)
        ]
        .align_y(Alignment::Center),
        row![
            field("Min level (0 = off)", &app.form.min_ds_level, Field::DsLevel),
            field("Min matches (0 = off)", &app.form.min_ds_matches, Field::DsMatches),
        ]
        .spacing(24),
        muted(if app.worker.is_some() {
            "Live: changes apply to the current lobby, including players already in it."
        } else {
            "Changes apply straight away, also while hosting."
        }),
    ]
    .spacing(6)
    .into()
}

fn stats_table<'a>(
    app: &'a App,
    names: impl Iterator<Item = String>,
    ban: bool,
) -> iced::widget::Column<'a, Message> {
    stats_table_with(app, names, ban, true, None, false)
}

/// `own_first`: put the host at the top (plain list). `seats`: colours to show.
fn stats_table_with<'a>(
    app: &'a App,
    names: impl Iterator<Item = String>,
    ban: bool,
    own_first: bool,
    seats: Option<&std::collections::HashMap<String, (u8, Option<u8>)>>,
    // Ended early without a replay: the ban button records an early leave.
    early: bool,
) -> iced::widget::Column<'a, Message> {
    let (min_level, min_matches) = filter_minimums(app);
    let mut table = column![].spacing(8);
    // The host comes first, so a working lookup is visible even with nobody else there.
    let own = app.own_name.clone().filter(|_| app.form.profile.player_host);
    let names: Vec<String> = if own_first {
        own.iter().cloned().chain(names.filter(|n| Some(n) != own.as_ref())).collect()
    } else {
        names.collect()
    };
    for name in names {
        let you = own.as_ref() == Some(&name);
        let (detail, color) = player_detail(
            &name,
            app.ds_stats.get(&name).copied(),
            app.ds_failed.contains(&name),
            min_level,
            min_matches,
        );
        let lookup = app.ds_stats.get(&name);
        let inactive = app.worker.is_none() || !app.hosting_requested;
        let unknown = matches!(lookup, Some(None)) || app.ds_failed.contains(&name)
            || (inactive && lookup.is_none());
        let (detail, color) = match app.history.ds_level(&name).filter(|_| unknown) {
            Some(level) => (format!("Lv {level} · from DS save"), p::MUTED),
            None if inactive && detail == "Checking level…" => ("Level unavailable".into(), p::MUTED),
            None => (detail, color),
        };
        let shown = if you { format!("{name} (you)") } else { name.clone() };
        let detail = match app.history.together(&name).filter(|_| !you) {
            Some((games, _)) => format!("{detail} · {games}× with you"),
            None => detail,
        };
        // Name on one line (never wrapped under the numbers), details underneath.
        let swatch = seats.and_then(|s| s.get(&name)).and_then(|(_, c)| *c);
        let mut line = row![
            color_dot(swatch),
            column![
                text(shown)
                    .size(14)
                    .wrapping(iced::widget::text::Wrapping::None)
                    .width(Fill),
                text(detail).size(13).color(color),
            ]
            .spacing(1)
            .width(Fill)
            .clip(true)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if ban && !you {
            let banned = app.is_recently_banned(&name);
            line = line.push(action(
                match (banned, early) {
                    (true, _) => "Banned",
                    (false, true) => "Left early",
                    (false, false) => "Ban",
                },
                if early { Message::BanEarlyLeaver(name) } else { Message::BanLastPlayer(name) },
                !banned,
            ));
        }
        table = table.push(line);
    }
    table
}

/// "Lv 804 · 107 matches · Passed" and its colour, for one player of a game.
pub(super) fn player_detail(
    name: &str,
    lookup: Option<Option<DsStats>>,
    failed: bool,
    min_level: u32,
    min_matches: u32,
) -> (String, iced::Color) {
    let (level, matches, status, color) = player_row(name, lookup, min_level, min_matches);
    match status {
        "Checking…" if failed => ("Level lookup failed".into(), p::GOLD),
        "Checking…" => ("Checking level…".into(), p::MUTED),
        "No BattleTag" => ("No BattleTag".into(), p::MUTED),
        "Not on W3C" => ("Not on W3C".into(), color),
        "Found" => (format!("Lv {level} · {matches} matches"), p::MUTED),
        _ => (format!("Lv {level} · {matches} matches · {status}"), color),
    }
}

/// Everyone in the lobby with their Direct Strike level and filter verdict.
#[allow(dead_code)]
fn players(app: &App) -> Element<'_, Message> {
    let guests: Vec<String> = app
        .lobby
        .iter()
        .flat_map(|lobby| lobby.slots.iter())
        .filter(|s| s.status == 2 && !s.computer && !s.own)
        .map(|s| {
            if s.name.is_empty() {
                format!("Player {}", s.number + 1)
            } else {
                s.name.clone()
            }
        })
        .collect();
    let count = guests.len() + usize::from(app.form.profile.player_host && app.own_name.is_some() && app.lobby.is_some());
    let mut section = column![
        text(if count > 0 { format!("Players ({count})") } else { "Players".into() })
            .size(16)
            .color(p::GOLD)
    ]
    .spacing(6);
    if guests.is_empty() && (app.own_name.is_none() || !app.form.profile.player_host || app.lobby.is_none()) {
        return section
            .push(muted(if app.in_game {
                "The game is running; its players are in the Current Game panel."
            } else {
                "No players in the lobby yet. Levels come from ds-report.com."
            }))
            .into();
    }
    section = section.push(stats_table(app, guests.into_iter(), false));
    section.into()
}

/// The right-hand panel during a match: the game's players with level and a Ban button.
/// Players of the running match: by team on Direct Strike maps (slot 1, 3, 5… = Team 1),
/// otherwise a plain list. Colours from the lobby when the match started.
fn game_players<'a>(app: &'a App, game: &'a super::ban_list::LastGame) -> Element<'a, Message> {
    if !ds_teams(app) || game.seats.is_empty() {
        return stats_table_with(app, game.players.iter().cloned(), true, true, Some(&game.seats), false).into();
    }
    let own = app.own_name.clone().filter(|_| app.form.profile.player_host);
    let everyone: Vec<String> = own
        .iter()
        .cloned()
        .chain(game.players.iter().filter(|n| Some(*n) != own.as_ref()).cloned())
        .collect();
    let mut by_slot: Vec<(u8, String)> = everyone
        .into_iter()
        .map(|name| (game.seats.get(&name).map(|(slot, _)| *slot).unwrap_or(u8::MAX), name))
        .collect();
    by_slot.sort();
    let mut list = column![].spacing(10);
    for (team, title) in [(0u8, "Team 1"), (1u8, "Team 2")] {
        let names: Vec<String> = by_slot
            .iter()
            .filter(|(slot, _)| *slot != u8::MAX && slot % 2 == team)
            .map(|(_, n)| n.clone())
            .collect();
        list = list
            .push(text(title).size(15).color(p::GOLD))
            .push(stats_table_with(app, names.into_iter(), true, false, Some(&game.seats), false));
    }
    let unknown: Vec<String> = by_slot
        .iter()
        .filter(|(slot, _)| *slot == u8::MAX)
        .map(|(_, n)| n.clone())
        .collect();
    if !unknown.is_empty() {
        list = list
            .push(text("Other").size(15).color(p::GOLD))
            .push(stats_table_with(app, unknown.into_iter(), true, false, Some(&game.seats), false));
    }
    list.into()
}

fn game_panel<'a>(app: &'a App, game: &'a super::ban_list::LastGame) -> Element<'a, Message> {
    let list = scrollable(
        container(game_players(app, game)).padding(iced::Padding {
            right: 10.0,
            ..Default::default()
        }),
    )
    .style(p::scrollbar);
    let contents = with_map_card(
        app,
        panel_header(app, "Current game", format!("{} other players", game.players.len()), None),
        list.into(),
        game.players.len() + 1,
    );
    effects::frame(
        container(contents)
            .padding(PANEL_PADDING)
            .height(Fill)
            .style(p::panel),
    )
}

/// Players of the last game, with a Ban button each. During a match they are shown in the
/// Current Game panel on the right instead. After an early end, offers "left early" bans.
fn current_game(app: &App) -> Element<'_, Message> {
    let Some(game) = app
        .last_game
        .as_ref()
        .filter(|g| !g.players.is_empty() && !app.in_game)
    else {
        return space().height(0).into();
    };
    let reason = effects::skin(
        text_input("Reason for Ban buttons (default: Left the game early)", &app.ban_form_reason)
            .on_input(Message::BanFormReason)
            .padding([6, 12])
            .size(14)
            .style(p::input),
        Frame::Input,
    );
    // Folds like the earlier matches; a new review or auto-ban keeps it open.
    let open = !app.last_game_folded || app.last_game_attention;
    let started = app.last_game_started.as_ref().map(|(time, _)| time.as_str()).unwrap_or("");
    let header = match_header(&game.lobby, started, match_length(game), open, true, Message::LastGameFold);
    if !open {
        return header;
    }
    let mut section = column![header].spacing(10);
    if let Some((status, error)) = &app.replay_status {
        // Message full width, buttons on their own row underneath (no cramped column).
        section = section.push(
            text(status.clone())
                .size(13)
                .color(if *error { p::ERROR } else { p::MUTED })
                .width(Fill),
        );
        let idle = app.replay_job.is_none() && app.replay_last.is_some();
        let mut buttons = row![].spacing(8).align_y(Alignment::Center);
        let mut any = false;
        if idle && (*error || game.replay.is_none()) && !app.replay_wrong_map {
            buttons = buttons.push(action("Read again", Message::ReadReplayAgain, true));
            any = true;
        }
        if idle && *error {
            buttons = buttons
                .push(action("Choose replay…", Message::PickReplayFile, true))
                .push(action("Ignore", Message::IgnoreReplay, true));
            any = true;
        }
        if any {
            section = section.push(buttons);
        }
    }
    if let Some(summary) = &game.replay {
        section = section.push(replay_leavers(app, game, summary));
    } else if let Some(seconds) = game.ended_early {
        section = section.push(early_leavers(seconds));
    }
    if app.replay_missing && game.replay.is_none() {
        section = section.push(replay_folder_prompt());
    }
    section
        .push(muted("Players"))
        .push(stats_table_with(
            app,
            game.players.iter().cloned(),
            true,
            true,
            Some(&game.seats),
            game.replay.is_none() && game.ended_early.is_some(),
        ))
        .push(reason)
        .into()
}

/// Early leavers read from the match replay, with what the ban rule did about them.
fn replay_leavers<'a>(
    app: &App,
    game: &'a super::ban_list::LastGame,
    summary: &'a ghost_reforged::replay::Summary,
) -> Element<'a, Message> {
    use ghost_reforged::replay::clock;
    let window = app.early_window();
    let leavers = super::replays::early(summary, window);
    let near_end = super::replays::near_end(summary, window);
    let own = app.own_name.as_deref();
    let mut list = column![muted(format!(
        "Match length {} · from the replay",
        clock(summary.length_ms)
    ))]
    .spacing(6);
    if leavers.is_empty() {
        list = list.push(muted("Nobody left early."));
    }
    for leave in leavers {
        let you = own.is_some_and(|own| own.eq_ignore_ascii_case(&leave.name));
        let before_end = clock(summary.length_ms.saturating_sub(leave.at_ms));
        let mut line = row![
            column![
                text(leave.name.clone())
                    .size(14)
                    .wrapping(iced::widget::text::Wrapping::None)
                    .color(if leave.at_ms < window.limit_ms {
                        p::ERROR
                    } else {
                        p::TEXT
                    }),
                muted(format!(
                    "left at {} · {before_end} before the end",
                    clock(leave.at_ms)
                )),
            ]
            .spacing(1)
            .width(Fill)
            .clip(true)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if you {
            line = line.push(muted("You"));
        } else if game.auto_banned.iter().any(|name| name == &leave.name) {
            line = line.push(text("Banned automatically").size(13).color(p::GOLD));
        } else {
            let banned = app.is_recently_banned(&leave.name);
            line = line.push(action(
                if banned { "Banned" } else { "Ban" },
                Message::BanEarlyLeaver(leave.name.clone()),
                !banned,
            ));
        }
        list = list.push(line);
    }
    for leave in near_end {
        list = list.push(muted(format!(
            "{} left at {} · in the last {} min, not counted",
            leave.name,
            clock(leave.at_ms),
            window.buffer_ms / 60_000
        )));
    }
    container(list).padding(10).style(p::panel).into()
}

/// Shown when the replay of the last match could not be found.
fn replay_folder_prompt<'a>() -> Element<'a, Message> {
    container(
        column![
            text("LastReplay.w3g was not found, so early leavers could not be detected.")
                .size(14)
                .color(p::GOLD),
            muted("Usually Documents\\Warcraft III\\BattleNet\\<number>\\Replay."),
            row![
                action("Choose Replay folder", Message::PickReplayFolder, true),
                action("Find automatically", Message::AutoReplayFolder, true),
            ]
            .spacing(9),
        ]
        .spacing(6),
    )
    .padding(10)
    .style(p::panel)
    .into()
}

/// After an early end: who left cannot be read from the game, so the host picks them.
fn early_leavers<'a>(seconds: u64) -> Element<'a, Message> {
    let list = column![
        text(format!(
            "Match ended early ({}:{:02}): someone left before 7 minutes.",
            seconds / 60,
            seconds % 60
        ))
        .size(14)
        .color(p::ERROR),
        muted("The replay was not read, so the bot cannot tell who left. Use \"Left early\" in Players below; the reason is \"Left the game early\"."),
    ]
    .spacing(6);
    container(list).padding(10).style(p::panel).into()
}

/// "5× with you" (games started together under this bot), or "New" for a first meeting.
fn together_badge<'a>(app: &App, name: &str) -> Element<'a, Message> {
    if app.history.error.is_some() && app.history.together(name).is_none() {
        return space().width(0).into();
    }
    match app.history.together(name) {
        Some((games, last)) => iced::widget::tooltip(
            text(format!("{games}× with you")).size(13).color(p::GOLD),
            container(text(format!("Played {games} {} with you · last {last}",
                if games == 1 { "game" } else { "games" })).size(13))
                .padding(8)
                .style(p::panel),
            iced::widget::tooltip::Position::Bottom,
        )
        .into(),
        None => text("New").size(13).color(p::MUTED).into(),
    }
}

/// "Lv 804 · 107" for a player, coloured by the live DS filter. Empty while unknown.
fn level_badge<'a>(app: &App, name: &str) -> Element<'a, Message> {
    if name.trim().is_empty() {
        return space().width(0).into();
    }
    let (min_level, min_matches) = filter_minimums(app);
    let (level, matches, status, color) =
        player_row(name, app.ds_stats.get(name).copied(), min_level, min_matches);
    // Not on W3Champions (or the lookup failed): the level from their last replay save.
    let unknown = matches!(app.ds_stats.get(name), Some(None)) || app.ds_failed.contains(name);
    if unknown && let Some(saved) = app.history.ds_level(name) {
        return text(format!("Lv {saved} · DS save")).size(13).color(p::MUTED).into();
    }
    let label = match status {
        "Checking…" if app.ds_failed.contains(name) => "Lookup failed".to_string(),
        "Checking…" => "Lv …".to_string(),
        "No BattleTag" => String::new(),
        "Not on W3C" => "Not on W3C".to_string(),
        _ => format!("Lv {level} · {matches}"),
    };
    let color = if app.ds_failed.contains(name) && status == "Checking…" {
        p::GOLD
    } else if status == "Found" {
        p::MUTED
    } else {
        color
    };
    text(label).size(13).color(color).into()
}

/// Folded host settings, Last game and Recent kicks never take more than this height;
/// beyond it they scroll, so Recent activity always keeps room.
const TOP_FOLDED_MAX: f32 = 300.0;

/// Activity lines kept in the Hosting page list (the full log is on the Activity page).
const ACTIVITY_LINES: usize = 60;

/// "Recent activity | Lobby chat (n)" tabs, then Open log.
fn has_last_game(app: &App) -> bool {
    !app.in_game && app.last_game.as_ref().is_some_and(|game| !game.players.is_empty())
}

fn has_post_game_tab(app: &App) -> bool {
    has_last_game(app) || !app.earlier_games.is_empty() || !app.recent_kicks.is_empty()
}

/// Latest match (open), earlier matches of today (folded to a title line), then kicks.
fn post_game(app: &App) -> Element<'_, Message> {
    let mut content = column![].spacing(12);
    let mut any = false;
    if has_last_game(app) {
        content = content.push(current_game(app));
        any = true;
    }
    if !app.earlier_games.is_empty() {
        if any {
            content = content.push(iced::widget::rule::horizontal(1));
        }
        let mut earlier = column![muted("Earlier today")].spacing(6);
        for game in &app.earlier_games {
            earlier = earlier.push(earlier_game(app, game));
        }
        content = content.push(earlier);
        any = true;
    }
    if !app.recent_kicks.is_empty() {
        if any {
            content = content.push(iced::widget::rule::horizontal(1));
        }
        content = content.push(recent_kicks(app));
    }
    content.into()
}

/// "1:02:03" match length from the replay, or the early-end time when known.
fn match_length(game: &super::ban_list::LastGame) -> Option<String> {
    if let Some(summary) = &game.replay {
        return Some(ghost_reforged::replay::clock(summary.length_ms));
    }
    game.ended_early.map(super::journal::duration)
}

/// Fold button for a match: "▸ DS #1234 · 21:05 · 23:14".
fn match_header<'a>(
    lobby: &str,
    started: &str,
    length: Option<String>,
    open: bool,
    current: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let mut details = Vec::new();
    if let Some(time) = started.get(..5).filter(|t| !t.is_empty()) {
        details.push(format!("started {time}"));
    }
    if let Some(length) = length {
        details.push(length);
    }
    let details = if details.is_empty() { String::new() } else { format!("· {}", details.join(" · ")) };
    let mut title = row![text(if open { "▾" } else { "▸" }).size(13).color(p::GOLD)]
        .spacing(6)
        .align_y(Alignment::Center);
    if current {
        title = title.push(text("Last game").size(16).color(p::GOLD));
    }
    title = title
        .push(
            text(ghost_reforged::colors::plain(lobby))
                .size(14)
                .color(if current { p::MUTED } else { p::TEXT })
                .wrapping(iced::widget::text::Wrapping::None),
        )
        .push(muted(details).size(13).width(Fill));
    effects::hover(
        button(container(title).width(Fill).clip(true))
            .padding([2, 4])
            .width(Fill)
            .style(p::inset)
            .on_press(on_press),
        true,
    )
}

/// An earlier match of today: title line, and when open its players with Ban buttons
/// and who left early according to its replay.
fn earlier_game<'a>(app: &'a App, earlier: &'a super::app::EarlierGame) -> Element<'a, Message> {
    let game = &earlier.game;
    let header = match_header(
        &game.lobby,
        &earlier.started,
        match_length(game),
        earlier.open,
        false,
        Message::EarlierGame(earlier.id),
    );
    if !earlier.open {
        return header;
    }
    let mut body = column![].spacing(6);
    if let Some(summary) = &game.replay {
        let leavers = super::replays::early(summary, app.early_window());
        if leavers.is_empty() {
            body = body.push(muted("Replay: nobody left early."));
        }
        for leave in leavers {
            body = body.push(
                text(format!(
                    "{} left early at {}",
                    leave.name,
                    ghost_reforged::replay::clock(leave.at_ms)
                ))
                .size(13)
                .color(p::ERROR),
            );
        }
    } else if let Some(seconds) = game.ended_early {
        body = body.push(
            text(format!("Ended early ({}) · replay not read", super::journal::duration(seconds)))
                .size(13)
                .color(p::ERROR),
        );
    }
    for name in &game.players {
        let banned = app.is_recently_banned(name);
        let mut line = row![
            text(name.clone())
                .size(14)
                .wrapping(iced::widget::text::Wrapping::None)
                .width(Fill),
            together_badge(app, name),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if game.auto_banned.iter().any(|n| n == name) {
            line = line.push(text("Banned automatically").size(13).color(p::GOLD));
        } else {
            line = line.push(action(
                if banned { "Banned" } else { "Ban" },
                Message::BanLastPlayer(name.clone()),
                !banned,
            ));
        }
        body = body.push(line);
    }
    column![
        header,
        container(body).padding(iced::Padding { top: 0.0, right: 0.0, bottom: 4.0, left: 14.0 }),
    ]
    .spacing(6)
    .into()
}

fn side_tabs(app: &App) -> Element<'_, Message> {
    let tab = |caption: String, which: SideTab| {
        let current = app.side_tab == which
            || (which == SideTab::Activity && app.side_tab == SideTab::LastGame && !has_post_game_tab(app));
        let attention = which == SideTab::LastGame && app.last_game_attention;
        let clickable = !current || attention;
        effects::hover(
            button(text(caption).size(14).color(if current || attention { p::GOLD } else { p::MUTED }))
                .padding([2, 4])
                .style(move |theme, status| {
                    let mut style = p::inset(theme, status);
                    if attention {
                        style.border.color = p::GOLD;
                        style.border.width = 1.0;
                        style.border.radius = 3.0.into();
                    }
                    style
                })
                .on_press_maybe(clickable.then_some(Message::SideTab(which))),
            clickable,
        )
    };
    let chat = if app.chat_unread > 0 {
        format!("Chat ({})", app.chat_unread)
    } else {
        "Chat".into()
    };
    let mut tabs = row![tab("Activity".into(), SideTab::Activity), tab(chat, SideTab::Chat)];
    if has_post_game_tab(app) {
        let caption = if app.last_game_attention { "Last game !" } else { "Last game" };
        tabs = tabs.push(tab(caption.into(), SideTab::LastGame));
    }
    tabs.push(space().width(Fill))
        .push(effects::hover(
            button(text("Open log ▸").size(14).color(p::GOLD))
                .padding([0, 4])
                .style(p::inset)
                .on_press(Message::Page(super::app::Page::Activity)),
            true,
        ))
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

/// Lobby chat grouped by lobby, newest lobby first and open; earlier lobbies fold to
/// their title. Inside a lobby, newest line first. The host's own lines are gold.
/// The bot's automatic lines (welcome, kick notices, replies) show as a short grey
/// label: hover to read, or click to open it for a few seconds.
fn chat_list(app: &App) -> Element<'_, Message> {
    let mut list = column![].spacing(6);
    if app.chat.is_empty() {
        list = list.push(muted(if app.worker.is_some() {
            "No chat yet. Lobby messages appear here."
        } else {
            "Start hosting to see the lobby chat. Today's lobbies stay here until the launcher closes."
        }));
    }
    let now = std::time::Instant::now();
    for (index, section) in app.chat.sections().enumerate() {
        list = list.push(chat_section_header(section, index == 0));
        if !section.open {
            continue;
        }
        let mut lines = column![].spacing(4);
        if section.lines.is_empty() {
            lines = lines.push(muted("No chat in this lobby yet."));
        }
        for line in &section.lines {
            lines = lines.push(chat_line(app, line, now));
        }
        list = list.push(container(lines).padding(iced::Padding {
            top: 0.0,
            right: 0.0,
            bottom: 4.0,
            left: 14.0,
        }));
    }
    list.into()
}

/// "▾ DS #1234 · 21:05 · 6 messages", a button that folds the lobby.
fn chat_section_header<'a>(
    section: &'a super::chat_log::Section,
    current: bool,
) -> Element<'a, Message> {
    let spoken = section.spoken();
    let count = match spoken {
        0 => "no messages".to_string(),
        1 => "1 message".to_string(),
        n => format!("{n} messages"),
    };
    let time = section.opened.get(..5).unwrap_or(&section.opened);
    let title = row![
        text(if section.open { "▾" } else { "▸" }).size(13).color(p::GOLD),
        text(section.title.clone())
            .size(14)
            .color(if current || section.open { p::GOLD } else { p::TEXT })
            .wrapping(iced::widget::text::Wrapping::None),
        muted(format!("· {time} · {count}")).size(13).width(Fill),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    effects::hover(
        button(container(title).width(Fill).clip(true))
            .padding([2, 4])
            .width(Fill)
            .style(p::inset)
            .on_press(Message::ChatSection(section.id)),
        true,
    )
}

fn chat_line<'a>(
    app: &'a App,
    line: &'a super::chat_log::ChatLine,
    now: std::time::Instant,
) -> Element<'a, Message> {
    let name = line.sender.split('#').next().unwrap_or(&line.sender).to_owned();
    let Some(label) = line.bot else {
        return row![
            muted(&line.time).width(64),
            text(format!("{name}:"))
                .size(13)
                .color(if line.own { p::GOLD } else { p::MUTED }),
            container(super::color_edit::colored_line(&line.text, 13, p::TEXT)).width(Fill),
        ]
        .spacing(8)
        .into();
    };
    let italic = iced::Font {
        style: iced::font::Style::Italic,
        ..iced::Font::with_name("Segoe UI")
    };
    let revealed = app.chat.is_revealed(line.id, now);
    let summary = row![
        muted(&line.time).width(64),
        text(if revealed { format!("{label} ▴") } else { format!("{label} ▸") })
            .size(13)
            .font(italic)
            .color(p::MUTED),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let body: Element<'a, Message> = if revealed {
        column![
            summary,
            container(super::color_edit::colored_line(&line.text, 13, p::MUTED))
                .padding(iced::Padding { top: 0.0, right: 0.0, bottom: 0.0, left: 72.0 })
                .width(Fill),
        ]
        .spacing(2)
        .into()
    } else {
        summary.into()
    };
    let clickable = button(body)
        .padding(0)
        .width(Fill)
        .style(p::inset)
        .on_press(Message::ChatReveal(line.id));
    if revealed {
        return clickable.into();
    }
    iced::widget::tooltip(
        clickable,
        container(super::color_edit::colored_line(&line.text, 13, p::TEXT))
            .padding(8)
            .max_width(420)
            .style(p::panel),
        iced::widget::tooltip::Position::Bottom,
    )
    .into()
}

/// Message box + Send. Lobby only: Warcraft III does not allow it during a match.
fn chat_input(app: &App) -> Element<'_, Message> {
    let open = (app.worker.is_some() && !app.in_game && app.lobby.is_some())
        || (app.worker.is_none() && app.game_list.joined_lobby.is_some());
    let mut input = text_input(
        if open { "Say something in the lobby…" } else { "Chat is available in the lobby" },
        &app.chat_input,
    )
    .padding([6, 12])
    .size(14)
    .style(p::input);
    if open {
        input = input.on_input(Message::ChatInput).on_submit(Message::ChatSend);
    }
    row![
        effects::skin(input, Frame::Input),
        action("Send", Message::ChatSend, open && !app.chat_input.trim().is_empty()),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

#[allow(dead_code)]
fn activity_header<'a>() -> Element<'a, Message> {
    row![
        text("Recent activity").size(16).color(p::GOLD).width(Fill),
        effects::hover(
            button(text("Open log ▸").size(14).color(p::GOLD))
                .padding([0, 4])
                .style(p::inset)
                .on_press(Message::Page(super::app::Page::Activity)),
            true,
        )
    ]
    .align_y(Alignment::Center)
    .into()
}

/// Newest first, in its own scroll area so it never pushes the settings away.
fn activity_list(app: &App) -> Element<'_, Message> {
    let mut list = column![].spacing(4);
    if app.logs.is_empty() {
        list = list.push(muted("Nothing yet."));
    }
    for entry in app.logs.iter().take(ACTIVITY_LINES) {
        list = list.push(
            row![
                muted(&entry.time).width(64),
                text(&entry.message)
                    .size(13)
                    .color(if entry.highlight { p::GOLD } else { p::TEXT })
                    .width(Fill)
            ]
            .spacing(8),
        );
    }
    list.into()
}

/// Recent kicks shown before "Show all".
const KICKS_FOLDED: usize = 3;

/// Why players were removed, newest first. Fills the space under the hosting form.
fn recent_kicks(app: &App) -> Element<'_, Message> {
    let total = app.recent_kicks.len();
    let mut header = row![
        text(if total > 0 { format!("Recent kicks ({total})") } else { "Recent kicks".into() })
            .size(16)
            .color(p::GOLD)
            .width(Fill)
    ]
    .align_y(Alignment::Center);
    if total > KICKS_FOLDED {
        header = header.push(effects::hover(
            button(
                text(if app.kicks_expanded { "Show less ▴" } else { "Show all ▾" })
                    .size(14)
                    .color(p::GOLD),
            )
            .padding([0, 4])
            .style(p::inset)
            .on_press(Message::ToggleKicks),
            true,
        ));
    }
    let mut list = column![header].spacing(6);
    if total == 0 {
        list = list.push(muted("Nobody has been kicked yet. Reasons appear here and in lobby chat."));
    }
    let shown = if app.kicks_expanded { total } else { total.min(KICKS_FOLDED) };
    for entry in app.recent_kicks.iter().take(shown) {
        list = list.push(
            row![
                muted(&entry.time).width(64),
                column![text(&entry.name).size(14), muted(&entry.reason)].spacing(2)
            ]
            .spacing(8),
        );
    }
    list.into()
}

/// Inline confirmation shown under a player's row after clicking "Ban".
fn ban_prompt<'a>(player: &'a str, reason: &'a str) -> Element<'a, Message> {
    let input = text_input("Reason (optional)", reason)
        .on_input(Message::BanReason)
        .on_submit(Message::ConfirmBan)
        .padding([8, 14])
        .size(15)
        .style(p::input);
    column![
        muted(format!("Ban {player}? They will be removed and blocked from future lobbies.")),
        effects::skin(input, Frame::Input),
        row![
            super::widgets::action("Confirm Ban", Message::ConfirmBan, true),
            super::widgets::action("Cancel", Message::CancelBan, true),
        ]
        .spacing(9),
    ]
    .spacing(6)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapsed_settings_summarise_name_start_rule_and_filter() {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new(directory.path(), None);
        app.form.profile.lobby_pattern = "Mix Mode DS #{n}".into();
        app.form.number = "5".into();
        app.form.profile.require_full = true;
        app.form.profile.rehost = true;
        assert_eq!(
            settings_summary(&app),
            "Mix Mode DS #5 · Auto start: Full · Filter off · Rehost: on"
        );
        app.form.profile.require_full = false;
        app.form.players = "6".into();
        app.form.min_ds_level = "10".into();
        app.form.min_ds_matches = "100".into();
        assert_eq!(
            settings_summary(&app),
            "Mix Mode DS #5 · Auto start: 6 players · Min level 10 · 100 matches · Rehost: on"
        );
        app.form.profile.set_rehost(false);
        assert!(settings_summary(&app).ends_with("Rehost: OFF (stops after 1 game)"));
    }

    #[test]
    fn folded_settings_grid_lists_every_setting_and_auto_quit_only_for_player_hosts() {
        let directory = tempfile::tempdir().unwrap();
        let mut app = App::new(directory.path(), None);
        app.form.profile.lobby_pattern = "Mix Mode DS #{n}".into();
        app.form.number = "8".into();
        app.form.min_ds_level = "10".into();
        let rows = settings_rows(&app);
        let get = |rows: &[(&str, String)], key: &str| rows.iter().find(|r| r.0 == key).map(|r| r.1.clone());
        assert!(get(&rows, "Next game").is_none(), "the status bar shows the game name");
        assert!(get(&rows, "Map").is_some());
        assert_eq!(get(&rows, "DS filter").as_deref(), Some("level 10+"));
        assert!(get(&rows, "Auto-exit").is_none());
        assert!(get(&rows, "Map type").is_some(), "no map is not Direct Strike");
        app.form.profile.player_host = true;
        let rows = settings_rows(&app);
        assert_eq!(get(&rows, "Auto-exit").as_deref(), Some("on · 5 s"));
        assert_eq!(get(&rows, "Rehost").as_deref(), Some("on"));
    }

    #[test]
    fn status_text_is_one_short_line() {
        assert_eq!(shorten("Lobby  open\n now"), "Lobby open now");
        let long = "Start Warcraft III before hosting on this installation. Retrying automatically in 60 s… and more text here";
        let short = shorten(long);
        assert!(short.ends_with('…') && short.chars().count() <= STATUS_CHARS);
    }

    #[test]
    fn game_rows_read_as_one_short_detail_line() {
        let found = Some(Some(DsStats { level: 804, matches: 107 }));
        assert_eq!(player_detail("A#1", found, false, 0, 0).0, "Lv 804 · 107 matches");
        assert_eq!(player_detail("A#1", found, false, 900, 0).0, "Lv 804 · 107 matches · Below minimum");
        assert_eq!(player_detail("A#1", None, true, 0, 0).0, "Level lookup failed");
        assert_eq!(player_detail("A#1", None, false, 0, 0).0, "Checking level…");
    }

    #[test]
    fn player_rows_show_level_matches_and_filter_status() {
        let found = Some(Some(DsStats { level: 14, matches: 230 }));
        let low = Some(Some(DsStats { level: 3, matches: 12 }));
        assert_eq!(player_row("A#1", found, 10, 0).2, "Passed");
        assert_eq!(player_row("A#1", found, 0, 0).2, "Found");
        assert_eq!(player_row("A#1", found, 0, 0).0, "14");
        assert_eq!(player_row("A#1", found, 0, 0).1, "230");
        assert_eq!(player_row("A#1", low, 10, 100).2, "Below minimum");
        assert_eq!(player_row("A#1", Some(None), 10, 0).2, "Not on W3C");
        assert_eq!(player_row("A#1", None, 10, 0).2, "Checking…");
        assert_eq!(player_row("NoTag", None, 10, 0).2, "No BattleTag");
    }
}
