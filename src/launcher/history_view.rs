use super::{app::{App, Message, Page}, journal::duration, palette as p, widgets::action};
use ghost_reforged::bans::BanList;
use iced::{Element, Fill, Length, widget::{column, container, row, scrollable, text, text_input, toggler}};

#[derive(Debug, Clone)]
pub enum HistoryAction {
    Filter(String),
    Older,
    Newer,
    Select(i64),
    Ban(String),
    Reason(String),
    Confirm,
    Cancel,
    /// Show the Errors list (true) or the match roster (false).
    Errors(bool),
    ClearErrors,
}

fn msg(action: HistoryAction) -> Message { Message::History(action) }

impl App {
    pub(super) fn refresh_history(&mut self) {
        self.history.refresh_errors();
        self.history.refresh_days();
        self.history.refresh_games();
        self.refresh_history_players();
    }

    pub(super) fn history_changed(&mut self) {
        if self.page == Page::History { self.refresh_history(); } else { self.history.refresh_days(); }
    }

    fn refresh_history_players(&mut self) {
        if self.history.selected.is_some() {
            let bans = BanList::open(Some(&self.ban_path()));
            self.history.refresh_players(&bans);
        }
    }

    pub(super) fn history_action(&mut self, command: HistoryAction) {
        if self.page != Page::History { return; }
        match command {
            HistoryAction::Filter(query) => {
                self.history.filter = query.chars().take(100).collect();
                self.history.page = 0;
                self.history.selected = None;
                self.history.players.clear();
                self.history.pending_ban = None;
                self.history.refresh_games();
            }
            HistoryAction::Older | HistoryAction::Newer => {
                match command {
                    HistoryAction::Older if self.history.more => self.history.page = self.history.page.saturating_add(1),
                    HistoryAction::Newer => self.history.page = self.history.page.saturating_sub(1),
                    _ => return,
                }
                self.history.selected = None;
                self.history.players.clear();
                self.history.pending_ban = None;
                self.history.refresh_games();
            }
            HistoryAction::Select(id) => {
                if self.history.games.iter().any(|g| g.id == id) {
                    self.history.selected = Some(id);
                    self.history.pending_ban = None;
                    self.history.notice.clear();
                    self.refresh_history_players();
                }
            }
            HistoryAction::Ban(name) => {
                if self.history.players.iter().any(|p| p.name == name && !p.own && !p.banned && p.name.contains('#')) {
                    self.history.pending_ban = Some(name);
                    self.history.ban_reason.clear();
                    self.history.notice.clear();
                }
            }
            HistoryAction::Errors(show) => {
                self.history.show_errors = show;
                if show {
                    self.history.refresh_errors();
                }
            }
            HistoryAction::ClearErrors => self.history.clear_errors(),
            HistoryAction::Reason(reason) => self.history.ban_reason = reason.chars().take(160).collect(),
            HistoryAction::Cancel => self.history.pending_ban = None,
            HistoryAction::Confirm => {
                let Some(name) = self.history.pending_ban.take() else { return; };
                if !self.history.players.iter().any(|p| p.name == name && !p.own && !p.banned && p.name.contains('#')) { return; }
                // Protect the current host even after changing Battle.net accounts.
                if self.own_name.as_deref().is_some_and(|own| own.eq_ignore_ascii_case(&name)) {
                    self.history.notice = "Cannot ban your own BattleTag.".into();
                    return;
                }
                let typed = self.history.ban_reason.trim().to_owned();
                let reason = if typed.is_empty() {
                    super::ban_list::EARLY_LEAVE_REASON.to_owned()
                } else {
                    typed
                };
                self.history.notice = match self.ban_name_with(&name, &reason) {
                    Ok(()) => self.notice.clone(),
                    Err(error) => error,
                };
                self.refresh_history_players();
            }
        }
    }
}

/// Space between a panel's ornate border and its content (same as Hosting).
const PANEL_PADDING: iced::Padding = iced::Padding { top: 18.0, right: 22.0, bottom: 18.0, left: 22.0 };

fn styled_input<'a>(placeholder: &'a str, value: &'a str, on: fn(String) -> HistoryAction) -> Element<'a, Message> {
    super::effects::skin(
        text_input(placeholder, value)
            .on_input(move |s| msg(on(s)))
            .padding([6, 12])
            .size(14)
            .style(p::input),
        super::frame_art::Frame::Input,
    )
}

fn header<'a>(title: &'a str, detail: String) -> Element<'a, Message> {
    column![
        row![text(title).size(16).color(p::GOLD).width(Fill), super::widgets::muted(detail)]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        iced::widget::rule::horizontal(1),
    ]
    .spacing(6)
    .into()
}

pub(super) fn view(app: &App) -> Element<'_, Message> {
    use super::widgets::muted;
    let h = &app.history;
    // Top strip: today, the numbering switch, then a compact daily table.
    let today = h.days.iter().find(|day| Some(day.date.as_str()) == h.today.as_deref());
    let summary = today.map_or_else(|| "Today: play totals unavailable".to_owned(), |day| {
        format!("Today: {} {} · {} in game · {} hosting", day.games,
            if day.games == 1 { "game" } else { "games" }, duration(day.playing), duration(day.hosting))
    });
    let mut days = column![
        row![
            muted("Date").width(110), muted("Games").width(70), muted("In game").width(90), muted("Hosting").width(90),
        ].spacing(8)
    ].spacing(3);
    for day in h.days.iter().filter(|d| Some(d.date.as_str()) != h.today.as_deref()).take(30) {
        days = days.push(row![
            text(day.date.clone()).size(13).width(110),
            text(day.games.to_string()).size(13).width(70),
            text(duration(day.playing)).size(13).width(90),
            text(duration(day.hosting)).size(13).width(90),
        ].spacing(8));
    }
    let top = row![
        column![
            text(summary).size(18).color(p::GOLD),
            toggler(app.form.profile.daily_match_numbers)
                .label("Number matches from #1 each day")
                .size(18)
                .text_size(13)
                .on_toggle(Message::DailyMatchNumbers),
            row![
                action(
                    if h.importing { "Importing…" } else { "Import replays…" },
                    Message::ImportReplays,
                    !h.importing,
                ),
                iced::widget::button(
                    text(if h.show_errors {
                        "Matches".to_owned()
                    } else {
                        format!("Errors ({})", h.error_count)
                    })
                    .size(14)
                    .color(if h.error_count > 0 && !h.show_errors { p::ERROR } else { p::GOLD }),
                )
                .padding([0, 4])
                .style(p::inset)
                .on_press(msg(HistoryAction::Errors(!h.show_errors))),
                muted(if h.import_note.is_empty() {
                    "Adds matches you hosted from a replay folder; duplicates are skipped."
                } else {
                    h.import_note.as_str()
                }),
            ].spacing(10).align_y(iced::Alignment::Center),
        ].spacing(8).width(Fill),
        container(scrollable(days).style(p::scrollbar).height(80)).width(380),
    ].spacing(18);

    // Left: matches.
    let mut games = column![].spacing(4);
    if h.games.is_empty() {
        games = games.push(muted("No matching games. History starts with your first match on v0.31.0 or later."));
    }
    for game in &h.games {
        let title = if app.form.profile.daily_match_numbers {
            format!("#{} · {}", game.daily_number, ghost_reforged::colors::plain(&game.room))
        } else {
            ghost_reforged::colors::plain(&game.room)
        };
        let length = game.duration.map(duration).unwrap_or_else(|| "–".into());
        let selected = h.selected == Some(game.id);
        let detail = format!("{} · {} · {} · {}", game.started.get(..16).unwrap_or(game.started.as_str()), length, game.state, game.map);
        let replay_failed = game.replay.starts_with("Replay not read");
        let line = iced::widget::button(
            column![
                text(title).size(15).color(if selected { p::GOLD } else { p::TEXT }),
                muted(detail).size(12),
                text(game.replay.clone()).size(12).color(if replay_failed { p::ERROR } else { p::MUTED }),
            ].spacing(1).width(Fill),
        )
        .padding([5, 8])
        .width(Fill)
        .style(p::inset)
        .on_press(msg(HistoryAction::Select(game.id)));
        games = games.push(super::effects::hover(line, !selected));
    }
    let pager = row![
        action("Newer", msg(HistoryAction::Newer), h.page > 0),
        muted(format!("Page {}", h.page + 1)),
        action("Older", msg(HistoryAction::Older), h.more),
    ].spacing(10).align_y(iced::Alignment::Center);
    let left = column![
        header("Matches", format!("{} shown", h.games.len())),
        styled_input("Search by BattleTag or room", &h.filter, HistoryAction::Filter),
        scrollable(games).style(p::scrollbar).height(Fill),
        pager,
    ].spacing(8).height(Fill).width(Length::FillPortion(2));

    // Right: the selected match's roster.
    let mut players = column![].spacing(8);
    if h.selected.is_none() {
        players = players.push(muted("Click a match to see who played."));
    } else if h.players.is_empty() {
        players = players.push(muted("No roster was captured for this match."));
    }
    for player in &h.players {
        let heading = if player.own { format!("{} (you)", player.name) } else { player.name.clone() };
        let mut detail = column![text(heading).size(15).color(if player.own { p::GOLD } else { p::TEXT })].spacing(1).width(Fill);
        if !player.own && let Some((games, last)) = h.together(&player.name) {
            detail = detail.push(muted(format!("{games}× with you · last {last}")).size(12));
        }
        if !player.early_reason.is_empty() {
            detail = detail.push(text(format!("Auto-ban: {}", player.early_reason)).size(12).color(p::ERROR));
        }
        let mut entry = row![detail].spacing(8).align_y(iced::Alignment::Center);
        if !player.own && player.name.contains('#') {
            entry = entry.push(action(if player.banned { "Banned" } else { "Ban" },
                msg(HistoryAction::Ban(player.name.clone())), !player.banned));
        }
        players = players.push(entry);
    }
    let mut right = if h.show_errors {
        let mut list = column![].spacing(6);
        if h.errors.is_empty() {
            list = list.push(muted("No errors recorded. Problems such as a replay that could not be read, \
                a refused wc3stats upload or a failed join are kept here."));
        }
        for error in &h.errors {
            list = list.push(column![
                row![
                    muted(error.at.get(..16).unwrap_or(error.at.as_str())).size(12).width(120),
                    text(error.source.clone()).size(12).color(p::GOLD),
                ].spacing(8),
                text(error.message.clone()).size(13).color(p::TEXT),
            ].spacing(1));
        }
        column![
            header("Errors", format!("{} kept (newest first, up to 2000)", h.error_count)),
            scrollable(list).style(p::scrollbar).height(Fill),
            action("Clear errors", msg(HistoryAction::ClearErrors), h.error_count > 0),
        ].spacing(8).height(Fill).width(Length::FillPortion(3))
    } else {
        column![
            header("Roster", format!("{} players", h.players.len())),
            scrollable(players).style(p::scrollbar).height(Fill),
        ].spacing(8).height(Fill).width(Length::FillPortion(3))
    };
    if let Some(name) = &h.pending_ban {
        right = right.push(
            container(column![
                text(format!("Ban {name} from future lobbies?")).size(14),
                styled_input("Reason (default: Left the game early)", &h.ban_reason, HistoryAction::Reason),
                row![action("Cancel", msg(HistoryAction::Cancel), true), action("Confirm ban", msg(HistoryAction::Confirm), true)].spacing(8),
            ].spacing(8)).padding(10).style(p::panel),
        );
    }
    if !h.notice.is_empty() { right = right.push(muted(&h.notice)); }
    let mut body = column![top, iced::widget::rule::horizontal(1)].spacing(10);
    if let Some(error) = &h.error {
        body = body.push(text(format!("History storage: {error}")).size(13).color(p::ERROR));
    }
    super::effects::frame(
        container(body.push(row![left, right].spacing(18).height(Fill)))
            .padding(PANEL_PADDING).width(Fill).height(Fill).style(p::panel),
    )
}
