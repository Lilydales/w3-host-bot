pub(super) use super::widgets::{action, field, muted};
use super::{
    app::{App, Field, Message, Page, WindowAction},
    art::{self, Icon},
    backdrop_view as bg, effects,
    frame_art::Frame,
    palette as p,
    process::GameState,
};
use iced::{
    Alignment, Border, Color, Element, Fill,
    widget::{
        button, column, container, mouse_area, row, rule, scrollable, space, stack, text, tooltip,
    },
};

pub fn view(app: &App) -> Element<'_, Message> {
    // One header row: brand (with the Warcraft III status light), page tabs, drag area,
    // window controls. Pages get the full window width below it.
    let color = match app.game {
        GameState::Stopped => p::ERROR,
        GameState::Background | GameState::Visible => p::ACCENT,
        GameState::Multiple => p::GOLD,
        _ => p::MUTED,
    };
    let led = container(space())
        .width(13)
        .height(13)
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: Border {
                color: Color::from_rgb8(13, 19, 17),
                width: 3.0,
                radius: 7.0.into(),
            },
            shadow: iced::Shadow {
                color: color.scale_alpha(0.5),
                blur_radius: 5.0,
                ..Default::default()
            },
            ..Default::default()
        });
    let status = tooltip(
        led,
        container(
            text(format!(
                "{} · {}{}",
                app.game.label(),
                app.game.tooltip(),
                app.battlenet
                    .map(|state| format!("\n{}", state.label()))
                    .unwrap_or_default()
            ))
            .size(13),
        )
            .padding(10)
            .style(p::panel),
        tooltip::Position::Bottom,
    );
    let brand = effects::skin(
        container(
            row![
                art::ghost(26.0),
                text("GHost Reforged")
                    .font(art::DISPLAY)
                    .color(p::GOLD)
                    .size(21),
                status
            ]
            .spacing(11)
            .align_y(Alignment::Center),
        )
        // The header frame's ornate ends are about 30 px wide; keep the ghost inside them.
        .padding([0, 34])
        .height(bg::TAB_HEIGHT)
        .center_y(bg::TAB_HEIGHT)
        .style(p::panel),
        Frame::Header,
    );
    let brand = mouse_area(brand)
        .on_press(Message::Window(WindowAction::Drag))
        .on_double_click(Message::Window(WindowAction::Maximize));
    let mut tabs = row![].spacing(6);
    for (page, name, icon) in [
        (Page::Hosting, "Hosting", Icon::Tower),
        (Page::Profiles, "Profiles", Icon::People),
        (Page::Options, "Options", Icon::Gear),
        (Page::Activity, "Activity", Icon::Scroll),
        (Page::History, "History", Icon::Game),
    ] {
        tabs = tabs.push(effects::skin(
            effects::hover(
                button(
                    row![art::icon(icon, 26.0), text(name).font(art::LABEL).size(15)]
                        .spacing(7)
                        .align_y(Alignment::Center),
                )
                .padding([14, 12])
                .height(bg::TAB_HEIGHT)
                .style(if app.page == page {
                    p::primary
                } else {
                    p::navigation
                })
                .on_press(Message::Page(page)),
                true,
            ),
            if app.page == page {
                Frame::SelectedNavigation
            } else {
                Frame::Navigation
            },
        ));
    }
    let drag = mouse_area(container(space()).width(Fill).height(bg::HEADER))
        .on_press(Message::Window(WindowAction::Drag))
        .on_double_click(Message::Window(WindowAction::Maximize));
    let header = row![
        container(row![brand, tabs].spacing(12).align_y(Alignment::Center))
            .padding(iced::Padding {
                top: bg::TAB_TOP,
                left: bg::LEFT,
                ..Default::default()
            }),
        drag,
        super::chrome::controls()
    ]
    .align_y(Alignment::Start)
    .height(bg::HEADER);
    let body = match app.page {
        Page::Hosting => super::hosting_view::view(app),
        Page::Profiles => profiles(app),
        Page::Activity => activity(app),
        Page::History => super::history_view::view(app),
        Page::Options => super::options_view::view(app),
    };
    let content = container(effects::slide(body, app.motion.page.value(app.motion.now)))
        .padding(iced::Padding {
            left: bg::LEFT,
            ..Default::default()
        })
        .width(Fill)
        .height(Fill);
    let foreground = container(column![header, content])
        .padding(iced::Padding {
            right: bg::RIGHT,
            bottom: bg::BOTTOM,
            ..Default::default()
        })
        .width(Fill)
        .height(Fill)
        .style(p::plain);
    let background = app.backdrop.frame.clone().unwrap_or_else(art::backdrop);
    let base = stack![
        bg::view(
            background,
            bg::Coverage::for_page(
                app.page,
                app.motion.page.value(app.motion.now),
                app.show_preview
            )
        ),
        foreground,
        container(
            text(concat!("v", env!("CARGO_PKG_VERSION")))
                .size(12)
                .color(Color::WHITE)
        )
        .align_right(Fill)
        .align_bottom(Fill)
        .padding(iced::Padding {
            right: 14.0,
            bottom: 5.0,
            ..Default::default()
        })
    ]
    .into();
    let composed = if app.motion.modal_visible() {
        stack![
            super::preview_view::modal(app, base),
            container(row![space().width(Fill), super::chrome::controls()]).padding(
                iced::Padding {
                    right: 20.0,
                    ..Default::default()
                }
            )
        ]
        .into()
    } else {
        base
    };
    let composed = super::ds_maps::modal(app, composed);
    let composed = super::idle_exit::card(app, composed);
    super::close_ui::modal(app, super::update_ui::modal(app, composed))
}
/// Space between a panel's ornate border and its content (same as Hosting).
const PANEL_PADDING: iced::Padding = iced::Padding { top: 18.0, right: 22.0, bottom: 18.0, left: 22.0 };

/// Small gold page title with a right-aligned detail.
fn panel_header<'a>(title: &'a str, detail: String) -> Element<'a, Message> {
    column![
        row![text(title).size(16).color(p::GOLD).width(Fill), muted(detail)]
            .spacing(8)
            .align_y(Alignment::Center),
        rule::horizontal(1),
    ]
    .spacing(6)
    .into()
}

fn profiles(app: &App) -> Element<'_, Message> {
    let mut items = column![].spacing(10);
    for (index, profile) in app.profiles.items.iter().enumerate() {
        items = items.push(
            container(
                row![
                    column![text(&profile.title).size(17), muted(profile.map_label())]
                        .spacing(6)
                        .width(Fill),
                    action(
                        if index == app.profiles.selected {
                            "Selected"
                        } else {
                            "Load"
                        },
                        Message::SelectProfile(index),
                        index != app.profiles.selected && app.worker.is_none()
                    )
                ]
                .spacing(20)
                .align_y(Alignment::Center),
            )
            .padding([10, 14])
            .style(p::panel),
        );
    }
    items = items
        .push(field("Profile name", &app.form.profile.title, Field::Title))
        .push(
            row![
                action("Save profile", Message::Save, app.store.is_some()),
                action(
                    "New profile",
                    Message::NewProfile,
                    app.store.is_some() && app.worker.is_none() && app.profiles.items.len() < 30
                )
            ]
            .spacing(12),
        );
    if !app.notice.is_empty() {
        items = items.push(text(&app.notice).size(13).color(if app.notice_error {
            p::ERROR
        } else {
            p::MUTED
        }));
    }
    effects::frame(
        container(
            column![
                panel_header("Profiles", format!("{} saved", app.profiles.items.len())),
                scrollable(container(items).max_width(820)).style(p::scrollbar).height(Fill),
            ]
            .spacing(12)
            .height(Fill),
        )
        .padding(PANEL_PADDING)
        .height(Fill)
        .style(p::panel),
    )
}

fn activity(app: &App) -> Element<'_, Message> {
    let mut entries = column![].spacing(0);
    for entry in &app.logs {
        entries = entries
            .push(
                container(
                    row![muted(&entry.time).width(70), text(&entry.message).size(14)].spacing(16),
                )
                .padding([7, 10])
                .width(Fill)
                .style(if entry.highlight {
                    p::activity_highlight
                } else {
                    p::plain
                }),
            )
            .push(rule::horizontal(1));
    }
    effects::frame(
        container(
            column![
                row![
                    text("Activity").size(16).color(p::GOLD).width(Fill),
                    muted(format!("{} entries · also saved to logs\\hosting.log", app.logs.len())),
                    action("Clear", Message::ClearLog, !app.logs.is_empty())
                ]
                .spacing(12)
                .align_y(Alignment::Center),
                rule::horizontal(1),
                scrollable(entries).style(p::scrollbar).height(Fill)
            ]
            .spacing(8),
        )
        .padding(PANEL_PADDING)
        .height(Fill)
        .style(p::panel),
    )
}
