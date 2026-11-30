use super::{app::{App, Message, Page}, journal::duration, palette as p, widgets::action};
use ghost_reforged::bans::BanList;
use iced::{Element, Fill, widget::{column, container, row, scrollable, text, text_input, toggler}};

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
}

fn msg(action: HistoryAction) -> Message { Message::History(action) }

impl App {
    pub(super) fn refresh_history(&mut self) {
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
                let reason = self.history.ban_reason.trim().to_owned();
                self.history.notice = match self.ban_name_with(&name, &reason) {
                    Ok(()) => self.notice.clone(),
                    Err(error) => error,
                };
                self.refresh_history_players();
            }
        }
    }
}

pub(super) fn view(app: &App) -> Element<'_, Message> {
    let h = &app.history;
    let mut days = column![].spacing(4);
    for day in &h.days {
        days = days.push(text(format!("{}  |  Hosting {}  |  In game {}  |  {} games started",
            day.date, duration(day.hosting), duration(day.playing), day.games)).size(14));
    }
    let mut games = column![].spacing(7);
    if h.games.is_empty() {
        games = games.push(text("No matching games. History starts when you play your first match with this build.").size(14));
    }
    for game in &h.games {
        let title = if app.form.profile.daily_match_numbers {
            format!("Match #{} | {}", game.daily_number, game.room)
        } else {
            game.room.clone()
        };
        let seconds = game.duration.map(duration).unwrap_or_default();
        games = games.push(row![
            column![text(title).size(16), text(format!("{} | {} | {} {}", game.started, game.map, game.state, seconds)).size(13)].width(Fill),
            action(if h.selected == Some(game.id) { "Selected" } else { "Roster" }, msg(HistoryAction::Select(game.id)), h.selected != Some(game.id)),
        ].spacing(8));
    }
    let mut players = column![text("Match roster").size(18)].spacing(7);
    if h.selected.is_none() {
        players = players.push(text("Choose Roster on a match to see its players.").size(14));
    } else if h.players.is_empty() {
        players = players.push(text("No roster was captured for this match.").size(14));
    }
    for player in &h.players {
        let heading = if player.own { format!("{} (you)", player.name) } else { player.name.clone() };
        let mut detail = column![text(heading).size(15)].width(Fill);
        if !player.own && let Some((games, last)) = h.together(&player.name) {
            detail = detail.push(text(format!("Played {games} {} with you · last {last}",
                if games == 1 { "game" } else { "games" })).size(13));
        }
        if !player.early_reason.is_empty() {
            detail = detail.push(text(format!("Auto-ban: Early leave | {}", player.early_reason)).size(13));
        }
        let mut entry = row![detail].spacing(6);
        if !player.own && player.name.contains('#') {
            entry = entry.push(action(if player.banned { "Banned" } else { "Ban" },
                msg(HistoryAction::Ban(player.name.clone())), !player.banned));
        }
        players = players.push(entry);
    }
    let mut right = column![scrollable(players).height(Fill)].spacing(8).height(Fill).width(Fill);
    if let Some(name) = &h.pending_ban {
        right = right.push(text(format!("Ban {name} from future lobbies?")).size(15))
            .push(text_input("Reason (optional)", &h.ban_reason).on_input(|s| msg(HistoryAction::Reason(s))))
            .push(row![action("Cancel", msg(HistoryAction::Cancel), true), action("Confirm ban", msg(HistoryAction::Confirm), true)].spacing(8));
    }
    if !h.notice.is_empty() { right = right.push(text(&h.notice).size(14)); }
    let left = column![
        text_input("Search by BattleTag or room", &h.filter).on_input(|s| msg(HistoryAction::Filter(s))),
        scrollable(games).height(Fill),
        row![action("Newer", msg(HistoryAction::Newer), h.page > 0), text(format!("Page {}", h.page + 1)).size(14), action("Older", msg(HistoryAction::Older), h.more)].spacing(8)
    ].spacing(8).height(Fill).width(Fill);
    let today = h.days.iter().find(|day| Some(day.date.as_str()) == h.today.as_deref());
    let summary = today.map_or_else(|| "Today: play totals unavailable".to_owned(), |day| {
        format!("Today: {} {} | {} in game", day.games,
            if day.games == 1 { "game" } else { "games" }, duration(day.playing))
    });
    let mut body = column![
        text(summary).size(22).color(p::GOLD),
        toggler(app.form.profile.daily_match_numbers)
            .label("Number recorded matches from #1 each day")
            .on_toggle(Message::DailyMatchNumbers),
        text("Daily usage (local time)").size(16),
        scrollable(days).height(64)
    ].spacing(8);
    if let Some(error) = &h.error {
        body = body.push(text(format!("History storage: {error}")).size(14).color(p::ERROR));
    }
    container(body.push(row![left, right].spacing(18).height(Fill)))
        .padding(18).width(Fill).height(Fill).style(p::panel).into()
}
