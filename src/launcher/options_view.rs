use super::{
    app::{App, Field, Message},
    effects,
    motion::Menu,
    palette as p,
    profile::GameSpeed,
    select::select,
    view::{field, muted},
};
use ghost_reforged::commands::ChatCommand;
use iced::{
    Alignment, Element, Fill,
    widget::{column, container, row, rule, scrollable, text, toggler},
};

/// Options sections, one shown at a time so nothing needs long scrolling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OptionsTab {
    #[default]
    Hosting,
    Welcome,
    Commands,
    Bans,
    EarlyLeavers,
    DirectStrike,
    App,
}

impl OptionsTab {
    pub const ALL: [Self; 7] = [
        Self::Hosting,
        Self::Welcome,
        Self::Commands,
        Self::Bans,
        Self::EarlyLeavers,
        Self::DirectStrike,
        Self::App,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hosting => "Hosting",
            Self::Welcome => "Welcome",
            Self::Commands => "Chat commands",
            Self::Bans => "Ban list",
            Self::EarlyLeavers => "Early leavers",
            Self::DirectStrike => "Direct Strike",
            Self::App => "App",
        }
    }
}

/// Small gold section title with a one-line explanation under it.
fn section_title<'a>(title: &'a str, help: &'a str) -> Element<'a, Message> {
    column![text(title).size(18).color(p::GOLD), muted(help)].spacing(4).into()
}

pub fn view<'a>(app: &'a App) -> Element<'a, Message> {
    let profile = &app.form.profile;
    // Section bar: profile on the left, sections as text tabs, like the lobby tabs.
    let mut tabs = row![].spacing(14).align_y(Alignment::Center);
    for tab in OptionsTab::ALL {
        let current = app.options_tab == tab;
        let mut label = tab.label().to_owned();
        if tab == OptionsTab::Bans && !app.ban_entries.is_empty() {
            label = format!("{label} ({})", app.ban_entries.len());
        }
        tabs = tabs.push(effects::hover(
            iced::widget::button(text(label).size(15).color(if current { p::GOLD } else { p::MUTED }))
                .padding([2, 4])
                .style(p::inset)
                .on_press_maybe((!current).then_some(Message::OptionsTab(tab))),
            !current,
        ));
    }
    let header = column![
        row![
            container(tabs).width(Fill),
            muted(format!("Profile · {}", profile.title)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        rule::horizontal(1),
    ]
    .spacing(8);
    let mut body = match app.options_tab {
        OptionsTab::Hosting => hosting_section(app),
        OptionsTab::Welcome => welcome_section(app),
        OptionsTab::Commands => commands_section(app),
        OptionsTab::Bans => super::ban_list::section(app),
        OptionsTab::EarlyLeavers => early_leavers(app),
        OptionsTab::DirectStrike => direct_strike_section(app),
        OptionsTab::App => app_section(app),
    };
    if !app.notice.is_empty() {
        body = column![
            body,
            text(&app.notice).size(13).color(if app.notice_error { p::ERROR } else { p::MUTED })
        ]
        .spacing(12)
        .into();
    }
    effects::frame(
        container(
            column![
                header,
                scrollable(
                    container(container(body).max_width(820)).padding(iced::Padding {
                        right: 16.0,
                        ..Default::default()
                    })
                )
                .style(p::scrollbar)
                .height(Fill),
            ]
            .spacing(14)
            .height(Fill),
        )
        .padding(PANEL_PADDING)
        .height(Fill)
        .style(p::panel),
    )
}

/// Space between a panel's ornate border and its content (same as Hosting).
const PANEL_PADDING: iced::Padding = iced::Padding {
    top: 18.0,
    right: 22.0,
    bottom: 18.0,
    left: 22.0,
};

fn hosting_section(app: &App) -> Element<'_, Message> {
    let profile = &app.form.profile;
    column![
        section_title("Hosting", "How lobbies are created and what happens after each match."),
        toggler(profile.rehosts())
            .label(if profile.player_host {
                "Host the next lobby after each match"
            } else {
                "Create next lobby after countdown"
            })
            .size(21)
            .text_size(14)
            .on_toggle(Message::Rehost),
        toggler(profile.run_in_background)
            .label("Keep Warcraft III in the background until a match starts (Play as host and joining)")
            .size(21)
            .text_size(14)
            .on_toggle(Message::RunInBackground),
        muted("The game is shown when a match starts loading and hidden again when it ends (the \
               results screen is closed for you). Turning this off shows the game right away. \
               The observer bot always keeps it hidden."),
        toggler(profile.idle_exit)
            .label("Close Warcraft III when it is idle after joining a room")
            .size(21)
            .text_size(14)
            .on_toggle(Message::IdleExitSetting),
        muted(format!(
            "When you are not hosting and Warcraft III has sat at the menu or the results screen \
             for {} s, a small popup counts down {} s (with a sound) and then closes the game. \
             Keep open stops it until the game is used again.",
            super::idle_exit::IDLE_WAIT.as_secs(),
            super::idle_exit::COUNTDOWN.as_secs()
        )),
        if app.worker.is_none() {
            column![
                toggler(profile.player_host)
                    .label("Play as host (you play in each lobby)")
                    .size(21)
                    .text_size(14)
                    .on_toggle(Message::PlayerHost),
                if profile.player_host {
                    Element::from(column![
                        observer_stepper(profile.observer_slots),
                        toggler(profile.focus_on_start)
                            .label("Bring Warcraft III to the front when a game starts")
                            .size(21)
                            .text_size(14)
                            .on_toggle(Message::FocusOnStart),
                        toggler(profile.refocus_after_launch)
                            .label("Bring GHost back to the front after Battle.net starts the game")
                            .size(21)
                            .text_size(14)
                            .on_toggle(Message::RefocusAfterLaunch),
                        toggler(profile.auto_quit)
                            .label("Exit the game when the Direct Strike end panel appears")
                            .size(21)
                            .text_size(14)
                            .on_toggle(Message::AutoQuit),
                        delay_stepper(profile.auto_quit_delay_seconds),
                        column![
                            muted("Your seat (Direct Strike maps only)"),
                            select(
                                app,
                                Menu::Seat,
                                profile.seat.label(),
                                seat_choices(),
                            ),
                            muted(
                                "Moves you to this colour in each new lobby; Random picks any free \
                                 colour (if it picks your current one, you stay). Changing it while hosting moves you now. \
                                 If the colour is taken or locked by the map, you stay put."
                            ),
                        ]
                        .spacing(6),
                        muted(
                            "Direct Strike maps only. The bot watches the game window for the \
                             VICTORY/DEFEAT panel, waits the time above, then leaves the game and \
                             hosts the next lobby. Leaving skips the map's Quit button, so W3C may \
                             record it as a leave."
                        ),
                    ]
                    .spacing(12))
                } else {
                    column![].into()
                },
                toggler(profile.private_game)
                    .label("Private lobby")
                    .size(21)
                    .text_size(14)
                    .on_toggle(Message::Private),
                column![
                    muted("Game speed"),
                    select(
                        app,
                        Menu::Speed,
                        profile.speed.to_string(),
                        GameSpeed::ALL
                            .into_iter()
                            .map(|speed| (speed.to_string(), Message::Speed(speed)))
                    )
                ]
                .spacing(7),
            ]
            .spacing(16)
        } else {
            column![
                muted(format!(
                    "{} lobby · {} speed",
                    if profile.private_game {
                        "Private"
                    } else {
                        "Public"
                    },
                    profile.speed
                )),
                muted("Map, game name, visibility and speed are set when the lobby is created.")
            ]
            .spacing(7)
        },
        row![
            field(
                if profile.player_host {
                    "Results screen time (s)"
                } else {
                    "Rehost delay (s)"
                },
                &app.form.rehost_delay,
                Field::RehostDelay
            ),
            field(
                "Empty lobby refresh (s, 0 = off)",
                &app.form.empty_refresh,
                Field::EmptyRefresh
            )
        ]
        .spacing(12),
        muted(if profile.player_host {
            "Play as host: when your match ends, the results stay open for this many seconds, \
             then the bot closes them and hosts the next lobby. Click Back sooner to skip the wait."
        } else {
            "The bot leaves each started game and creates the next lobby after this delay."
        }),
        row![
            field(
                "List refresh (s, 0 = off, min 30)",
                &app.form.list_refresh,
                Field::ListRefresh
            ),
            iced::widget::space().width(Fill),
        ]
        .spacing(12),
        muted(
            "Public lobbies only. When nobody has joined or left for this long, the bot closes \
             the last empty slot and opens it again, so the lobby is listed again in the custom \
             game list. Only empty slots are used, never a player's, and only while at least \
             two slots are open."
        ),
    ]
    .spacing(16)
    .into()
}

fn welcome_section(app: &App) -> Element<'_, Message> {
    let profile = &app.form.profile;
    column![
        section_title(
            "Welcome message",
            "Sent to each player who joins. Use #{playername}; on Direct Strike also #{level} and #{matches}."
        ),
        toggler(profile.welcome.enabled)
            .label("Welcome joining players")
            .size(21)
            .text_size(14)
            .on_toggle(Message::Welcome),
        toggler(profile.welcome.ds_only)
            .label("Only on Direct Strike maps (no welcome when hosting other maps)")
            .size(21)
            .text_size(14)
            .on_toggle(Message::WelcomeDsOnly),
        super::color_edit::welcome_editor(app),
        toggler(profile.welcome.level_line)
            .label("Also send \"Name - Lv. X (N matches)\" as a separate line (Direct Strike)")
            .size(21)
            .text_size(14)
            .on_toggle(Message::WelcomeLevelLine),
    ]
    .spacing(14)
    .into()
}

/// Chat commands in two columns: switch and name, description underneath.
fn commands_section(app: &App) -> Element<'_, Message> {
    let profile = &app.form.profile;
    let editable = app.store.is_some();
    let cell = |command: ChatCommand| -> Element<'static, Message> {
        let toggle = toggler(profile.commands.enabled(command))
            .label(command.name())
            .size(19)
            .text_size(14);
        let toggle = if editable {
            toggle.on_toggle(move |enabled| Message::Command(command, enabled))
        } else {
            toggle
        };
        column![toggle, muted(command.description())].spacing(3).width(Fill).into()
    };
    let mut grid = column![].spacing(14);
    for pair in ChatCommand::ALL.chunks(2) {
        let mut line = row![].spacing(24);
        for command in pair {
            line = line.push(cell(*command));
        }
        if pair.len() == 1 {
            line = line.push(iced::widget::space().width(Fill));
        }
        grid = grid.push(line);
    }
    column![
        section_title("Chat commands", "Commands players can type in the lobby. Turn off any you do not want."),
        grid,
    ]
    .spacing(14)
    .into()
}

fn direct_strike_section(app: &App) -> Element<'_, Message> {
    let profile = &app.form.profile;
    column![
        super::ds_maps::section(app),
        rule::horizontal(1),
        text("Direct Strike filter").size(18).color(p::GOLD),
        muted(
            "Direct Strike maps only. Players with a BattleTag are looked up on ds-report.com when they join. \
             Players who are not found, or are below a minimum, are kicked (never banned). \
             0 turns a minimum off. The minimums apply immediately, also while hosting \
             (they are on the Hosting page too); the patch version applies when hosting starts."
        ),
        super::widgets::field_enabled(
            "Patch version",
            &profile.ds_patch_version,
            Field::DsPatch,
            app.worker.is_none()
        ),
        row![
            super::widgets::field_enabled(
                "Minimum level (0 = off)",
                &app.form.min_ds_level,
                Field::DsLevel,
                true
            ),
            super::widgets::field_enabled(
                "Minimum matches (0 = off)",
                &app.form.min_ds_matches,
                Field::DsMatches,
                true
            )
        ]
        .spacing(12),
    ]
    .spacing(14)
    .into()
}

fn app_section(app: &App) -> Element<'_, Message> {
    let profile = &app.form.profile;
    column![
        section_title("Close button (X)", "What the window's X button does."),
        row![
            muted(format!("Current: {}", app.close_choice.label())).width(Fill),
            super::widgets::action(
                "Ask again",
                Message::CloseAskAgain,
                app.close_choice != super::close_ui::CloseChoice::Ask
            ),
        ]
        .spacing(9)
        .align_y(Alignment::Center),
        rule::horizontal(1),
        section_title("Sounds", "Short cues for lobby and match events."),
        toggler(profile.play_sounds)
            .label("Play sounds")
            .size(21)
            .text_size(14)
            .on_toggle(Message::PlaySounds),
        muted(format!(
            "Default sounds are installed in the sounds folder. Replace a file with your own .wav (same name) or delete it to silence that cue. {}",
            super::sounds::Sound::ALL
                .iter()
                .map(|s| format!("{} ({})", s.file_name(), s.when()))
                .collect::<Vec<_>>()
                .join(" · ")
        )),
        super::widgets::action("Open sounds folder", Message::OpenSoundsFolder, true),
        rule::horizontal(1),
        section_title("wc3stats.com", "Public Warcraft III stats site (game pages, map leaderboards, player profiles)."),
        toggler(profile.upload_wc3stats)
            .label("Upload the replay of each match I host to wc3stats.com")
            .size(21)
            .text_size(14)
            .on_toggle(Message::UploadWc3stats),
        muted(
            "After the bot reads a match's replay it is sent once to wc3stats.com, which adds the game, \
             its players, stats and chat log to its public site. Imported replays are not sent. \
             Problems are listed under History → Errors."
        ),
    ]
    .spacing(14)
    .into()
}

/// Seat menu: map default, random, then the first 12 colours (Direct Strike uses
/// at most these; the map locks the rest).
pub(super) fn seat_choices() -> Vec<(String, Message)> {
    use ghost_reforged::config::Seat;
    [Seat::Default, Seat::Random]
        .into_iter()
        .chain((0..12).map(Seat::Color))
        .map(|seat| (seat.label(), Message::Seat(seat)))
        .collect()
}

/// Observer slots left open in a player-host lobby; the map's other observer slots are closed.
fn observer_stepper<'a>(count: u8) -> Element<'a, Message> {
    let max = ghost_reforged::config::MAX_OBSERVER_SLOTS;
    column![
        row![
            super::widgets::action("−", Message::ObserverSlots(count.saturating_sub(1)), count > 0),
            text(count.to_string()).size(16).width(28).center(),
            super::widgets::action("+", Message::ObserverSlots((count + 1).min(max)), count < max),
            muted("Observer slots (0 = none)"),
        ]
        .spacing(9)
        .align_y(Alignment::Center),
    ]
    .into()
}

/// Seconds the end panel stays up before Quit is pressed (0..=60, steps of 5).
fn delay_stepper<'a>(seconds: u64) -> Element<'a, Message> {
    row![
        super::widgets::action("−", Message::AutoQuitDelay(seconds.saturating_sub(5)), seconds > 0),
        text(format!("{seconds} s")).size(16).width(44).center(),
        super::widgets::action("+", Message::AutoQuitDelay((seconds + 5).min(60)), seconds < 60),
        muted("Wait before exiting"),
    ]
    .spacing(9)
    .align_y(Alignment::Center)
    .into()
}

/// Play as host: the replay folder and which early leavers are banned automatically.
fn early_leavers(app: &App) -> Element<'_, Message> {
    let current = app.form.profile.early_leave_rule;
    let mut rules = row![].spacing(9).align_y(Alignment::Center);
    for rule in super::profile::EarlyLeaveRule::ALL {
        rules = rules.push(super::widgets::action(
            rule.label(),
            Message::EarlyLeaveRule(rule),
            rule != current,
        ));
    }
    column![
        text("Early leavers").size(18).color(p::GOLD),
        muted(
            "After each match you play as host, the bot reads LastReplay.w3g to see who left \
             and when. \"Before the limit\" bans leavers before the limit below; \"Any early leave\" \
             also bans later leavers outside the end buffer. Players banned this way get the reason \"Left the game early (m:ss)\" \
             and the native ban when they join a later lobby."
        ),
        rules,
        muted(format!("Ban automatically: {}", current.label())),
        minute_stepper(
            app.form.profile.early_leave_minutes,
            1,
            super::profile::MAX_EARLY_LEAVE_MINUTES,
            Message::EarlyLeaveMinutes,
            "Limit: leaving before this always counts as early",
        ),
        minute_stepper(
            app.form.profile.end_buffer_minutes,
            0,
            super::profile::MAX_END_BUFFER_MINUTES,
            Message::EndBufferMinutes,
            "End buffer: leaving in the last minutes is not counted (unless before the limit)",
        ),
        row![
            muted(format!("Replay folder: {}", app.replay_folder_label())).width(Fill),
            super::widgets::action("Choose folder", Message::PickReplayFolder, true),
            super::widgets::action(
                "Find automatically",
                Message::AutoReplayFolder,
                app.replay_folder.is_some()
            ),
        ]
        .spacing(9)
        .align_y(Alignment::Center),
    ]
    .spacing(10)
    .into()
}

/// "−  8 min  +" with a caption; `on` builds the message for a new value.
fn minute_stepper<'a>(
    minutes: u32,
    min: u32,
    max: u32,
    on: fn(u32) -> Message,
    caption: &'a str,
) -> Element<'a, Message> {
    row![
        super::widgets::action("−", on(minutes.saturating_sub(1).max(min)), minutes > min),
        text(format!("{minutes} min")).size(16).width(60).center(),
        super::widgets::action("+", on((minutes + 1).min(max)), minutes < max),
        muted(caption),
    ]
    .spacing(9)
    .align_y(Alignment::Center)
    .into()
}
