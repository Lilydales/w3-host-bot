//! Game name tools on the Hosting page: how many bytes are left (Warcraft III allows 31,
//! with `{n}` counted at its reserved width and colour codes included), how many digits
//! `{n}` reserves, and a colour editor that colours only the parts you choose.
//!
//! The name is stored as one string with Warcraft III colour codes
//! (`|cffRRGGBB…|r`), so it can also be typed by hand in the Game name box.
use super::{
    app::{App, Message},
    color_edit::{colored_line, to_color},
    effects,
    frame_art::Frame,
    palette as p,
    widgets::{action, muted},
};
use ghost_reforged::{
    colors::{self, PALETTE, Rgb, Segment},
    config::MAX_COUNTER_DIGITS,
};
use iced::{
    Alignment, Element, Fill,
    widget::{button, column, container, row, text, text_input},
};

/// Most coloured parts in one name (each colour costs 10–12 bytes of the 31).
pub const MAX_PARTS: usize = 6;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NamePart {
    pub text: String,
    pub color: Option<Rgb>,
    /// Hex box contents while typing a custom colour.
    pub hex: String,
}

#[derive(Debug, Clone)]
pub enum NameEdit {
    /// Show or hide the colour editor.
    Toggle,
    Text(usize, String),
    Color(usize, Option<Rgb>),
    Hex(usize, String),
    Add,
    Remove(usize),
    /// Digits reserved for {n}.
    Digits(u8),
}

pub fn parts_of(pattern: &str) -> Vec<NamePart> {
    let parts: Vec<NamePart> = colors::parse(pattern)
        .into_iter()
        .map(|s| NamePart { hex: s.color.map(colors::hex).unwrap_or_default(), text: s.text, color: s.color })
        .collect();
    if parts.is_empty() { vec![NamePart::default()] } else { parts }
}

/// The name with colour codes. A colour that runs to the end of the name is not
/// closed with `|r` (saves 2 bytes; the game ends it there anyway).
pub fn encode(parts: &[NamePart]) -> String {
    let segments: Vec<Segment> = parts
        .iter()
        .filter(|p| !p.text.is_empty())
        .map(|p| Segment { color: p.color, text: p.text.clone() })
        .collect();
    let mut out = colors::encode(&segments);
    if segments.last().is_some_and(|s| s.color.is_some()) {
        out.truncate(out.len() - 2);
    }
    out
}

impl App {
    pub(super) fn name_parts(&self) -> Vec<NamePart> {
        if self.name_parts_for == self.form.profile.lobby_pattern {
            self.name_parts.clone()
        } else {
            parts_of(&self.form.profile.lobby_pattern)
        }
    }

    pub(super) fn name_edit(&mut self, edit: NameEdit) {
        if self.worker.is_some() {
            return;
        }
        let mut parts = self.name_parts();
        match edit {
            NameEdit::Toggle => {
                self.name_editor_open = !self.name_editor_open;
                return;
            }
            NameEdit::Digits(digits) => {
                let profile = &mut self.form.profile;
                profile.number_digits = digits.clamp(1, MAX_COUNTER_DIGITS);
                // Fewer digits: a counter past the new end starts again at 1.
                if self.form.number.trim().parse::<u32>().is_ok_and(|n| n > profile.max_number()) {
                    self.form.number = "1".into();
                    profile.next_number = 1;
                }
                self.queue_settings();
                return;
            }
            NameEdit::Text(i, value) => {
                if let Some(part) = parts.get_mut(i) {
                    // "|" would start a colour code by accident.
                    part.text = value.chars().filter(|c| !c.is_control() && *c != '|').take(31).collect();
                }
            }
            NameEdit::Color(i, color) => {
                if let Some(part) = parts.get_mut(i) {
                    part.color = color;
                    part.hex = color.map(colors::hex).unwrap_or_default();
                }
            }
            NameEdit::Hex(i, value) => {
                if let Some(part) = parts.get_mut(i) {
                    part.hex = value.chars().filter(|c| c.is_ascii_hexdigit() || *c == '#').take(7).collect();
                    if let Some(rgb) = colors::parse_hex(&part.hex) {
                        part.color = Some(rgb);
                    }
                }
            }
            NameEdit::Add => {
                if parts.len() < MAX_PARTS {
                    parts.push(NamePart::default());
                }
            }
            NameEdit::Remove(i) => {
                if parts.len() > 1 && i < parts.len() {
                    parts.remove(i);
                }
            }
        }
        let pattern = encode(&parts);
        self.name_parts = parts;
        self.name_parts_for = pattern.clone();
        self.form.profile.lobby_pattern = pattern;
        self.form.profile.automatic_name = false;
        self.queue_settings();
    }
}

fn swatch<'a>(color: Option<Rgb>, chosen: bool, on: Option<Message>) -> Element<'a, Message> {
    let fill = color.map_or(p::PANEL, to_color);
    let inner = container(if color.is_none() { text("∅").size(11).color(p::MUTED) } else { text("") })
        .width(18)
        .height(18)
        .center_x(18)
        .center_y(18)
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: iced::Border {
                color: if chosen { p::GOLD } else { p::LINE },
                width: if chosen { 2.0 } else { 1.0 },
                radius: 3.0.into(),
            },
            ..Default::default()
        });
    button(inner).padding(0).style(p::inset).on_press_maybe(on).into()
}

/// Under the Game name box: bytes left, digits for {n}, preview and colour editor.
pub fn tools(app: &App) -> Element<'_, Message> {
    let profile = &app.form.profile;
    let idle = app.worker.is_none();
    let left = profile.name_bytes_left();
    let digits = profile.number_digits;
    let counter = text(format!(
        "{left} characters left (31 max · {{n}} counted as {digits} {} · colour codes count)",
        if digits == 1 { "digit" } else { "digits" }
    ))
    .size(13)
    .color(if left < 0 { p::ERROR } else { p::MUTED });
    let next = app.form.number.trim().parse::<u32>().unwrap_or(1);
    let preview = colored_line(&profile.lobby_name(next), 15, p::TEXT);
    let digits_row = row![
        muted("Counter digits"),
        action("−", Message::NameEdit(NameEdit::Digits(digits.saturating_sub(1))), idle && digits > 1),
        text(digits.to_string()).size(15).width(24).center(),
        action("+", Message::NameEdit(NameEdit::Digits(digits + 1)), idle && digits < MAX_COUNTER_DIGITS),
        muted(format!("1 to {}, then back to 1", profile.max_number())),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let mut tools = column![
        counter,
        row![
            muted("Preview:"),
            container(preview).width(Fill),
            effects::hover(
                button(
                    text(if app.name_editor_open { "Colours ▴" } else { "Colours ▾" })
                        .size(14)
                        .color(p::GOLD)
                )
                .padding([0, 4])
                .style(p::inset)
                .on_press_maybe(idle.then_some(Message::NameEdit(NameEdit::Toggle))),
                idle,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        digits_row,
    ]
    .spacing(6);
    if app.name_editor_open && idle {
        tools = tools.push(editor(app));
    }
    tools.into()
}

fn editor(app: &App) -> Element<'_, Message> {
    let parts = app.name_parts();
    let mut list = column![muted(
        "Split the name into parts and give each part its own colour (or none). \
         Put {n} where the number goes. Each coloured part uses 10–12 of the 31 characters."
    )
    .size(12)]
    .spacing(8);
    for (i, part) in parts.iter().enumerate() {
        let mut swatches = row![swatch(None, part.color.is_none(), Some(Message::NameEdit(NameEdit::Color(i, None))))]
            .spacing(4)
            .align_y(Alignment::Center);
        for (_, rgb) in PALETTE {
            swatches = swatches.push(swatch(
                Some(rgb),
                part.color == Some(rgb),
                Some(Message::NameEdit(NameEdit::Color(i, Some(rgb)))),
            ));
        }
        swatches = swatches.push(
            effects::skin(
                text_input("Hex", &part.hex)
                    .on_input(move |v| Message::NameEdit(NameEdit::Hex(i, v)))
                    .padding([3, 6])
                    .size(12)
                    .width(72)
                    .style(p::input),
                Frame::Input,
            ),
        );
        list = list.push(
            column![
                row![
                    effects::skin(
                        text_input("Text for this part, e.g. DS or #{n}", &part.text)
                            .on_input(move |v| Message::NameEdit(NameEdit::Text(i, v)))
                            .padding([5, 10])
                            .size(14)
                            .style(p::input),
                        Frame::Input,
                    ),
                    action("Remove", Message::NameEdit(NameEdit::Remove(i)), parts.len() > 1),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                swatches,
            ]
            .spacing(4),
        );
    }
    list = list.push(action("Add part", Message::NameEdit(NameEdit::Add), parts.len() < MAX_PARTS));
    list = list.push(
        muted("Not verified yet: whether the custom game list shows colours in game names. \
               If it does not, the name shows without them.")
        .size(11),
    );
    container(list).padding(10).width(Fill).style(p::panel).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ghost_reforged::config::name_bytes;

    #[test]
    fn parts_round_trip_and_a_final_colour_is_left_open() {
        let parts = vec![
            NamePart { text: "DS".into(), color: Some([0xFF, 0x03, 0x03]), hex: String::new() },
            NamePart { text: " Mix #{n}".into(), color: None, hex: String::new() },
        ];
        let pattern = encode(&parts);
        assert_eq!(pattern, "|cffFF0303DS|r Mix #{n}");
        assert_eq!(name_bytes(&pattern, 2), 22);
        let back = parts_of(&pattern);
        assert_eq!(back.len(), 2);
        assert_eq!((back[0].text.as_str(), back[0].color), ("DS", Some([0xFF, 0x03, 0x03])));
        assert_eq!(back[1].text, " Mix #{n}");
        // Colour at the end: no closing |r.
        let tail = vec![
            NamePart { text: "Mix ".into(), color: None, hex: String::new() },
            NamePart { text: "#{n}".into(), color: Some([0x00, 0x42, 0xFF]), hex: String::new() },
        ];
        assert_eq!(encode(&tail), "Mix |cff0042FF#{n}");
        assert_eq!(parts_of(&encode(&tail)).len(), 2);
        // Empty parts vanish; an empty name still has one part to type in.
        assert_eq!(encode(&[NamePart::default()]), "");
        assert_eq!(parts_of("").len(), 1);
    }
}
