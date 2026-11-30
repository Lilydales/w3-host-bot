//! Coloured welcome message editor and lobby chat colour.
//!
//! The welcome is still saved as one text with Warcraft III colour codes
//! (`|cffRRGGBB…|r`); the editor shows it as parts, each with its own colour.
use super::{
    app::{App, Message},
    effects,
    frame_art::Frame,
    motion::Menu,
    palette as p,
    select::select,
    widgets::{action, muted},
};
use ghost_reforged::colors::{self, ChatColor, PALETTE, Rgb, Segment};
use iced::{
    Alignment, Color, Element, Fill,
    widget::{column, container, row, text, text_input},
};

/// Most parts in one welcome message.
pub const MAX_PARTS: usize = 8;
/// Longest welcome message, colour codes included.
pub const MAX_BYTES: usize = 240;
/// Longest coloured chat line before the colour codes are added.
const CHAT_TEXT: usize = 226;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    pub text: String,
    pub color: Option<Rgb>,
    /// Chosen "Custom…": shows a hex box; `hex` holds what is being typed.
    pub custom: bool,
    pub hex: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Default,
    Rgb(Rgb),
    Custom,
}

#[derive(Debug, Clone)]
pub enum WelcomeEdit {
    Text(usize, String),
    Color(usize, Choice),
    Hex(usize, String),
    Add,
    Remove(usize),
}

fn parts_of(message: &str) -> Vec<Part> {
    let parts: Vec<Part> = colors::parse(message)
        .into_iter()
        .map(|s| {
            let custom = s.color.is_some_and(|c| !PALETTE.iter().any(|(_, p)| *p == c));
            Part {
                hex: s.color.map(colors::hex).unwrap_or_default(),
                text: s.text,
                color: s.color,
                custom,
            }
        })
        .collect();
    if parts.is_empty() { vec![Part::default()] } else { parts }
}

fn encode(parts: &[Part]) -> String {
    let segments: Vec<Segment> = parts
        .iter()
        .map(|p| Segment { color: p.color, text: p.text.clone() })
        .collect();
    colors::encode(&segments)
}

pub fn to_color(rgb: Rgb) -> Color {
    Color::from_rgb8(rgb[0], rgb[1], rgb[2])
}

/// Coloured text as it will look in the lobby, wrapping at word boundaries.
pub fn colored_line<'a>(value: &str, size: u32, base: Color) -> Element<'a, Message> {
    let mut line = row![].spacing(0);
    for segment in colors::parse(value) {
        let color = segment.color.map(to_color).unwrap_or(base);
        for word in segment.text.split_inclusive(' ') {
            line = line.push(text(word.to_owned()).size(size).color(color));
        }
    }
    line.wrap().into()
}

impl App {
    /// The editor's parts for the current welcome message (kept while editing, so an
    /// empty part does not disappear while you type).
    pub(super) fn welcome_parts(&self) -> Vec<Part> {
        if self.welcome_parts_for == self.form.profile.welcome.message {
            self.welcome_parts.clone()
        } else {
            parts_of(&self.form.profile.welcome.message)
        }
    }

    pub(super) fn welcome_edit(&mut self, edit: WelcomeEdit) {
        let mut parts = self.welcome_parts();
        match edit {
            WelcomeEdit::Text(i, value) => {
                if let Some(part) = parts.get_mut(i) {
                    part.text = value.chars().filter(|c| !c.is_control() && *c != '|').collect();
                }
            }
            WelcomeEdit::Color(i, choice) => {
                self.motion.close_menus();
                if let Some(part) = parts.get_mut(i) {
                    match choice {
                        Choice::Default => {
                            let text = std::mem::take(&mut part.text);
                            *part = Part { text, ..Part::default() };
                        }
                        Choice::Rgb(rgb) => {
                            part.color = Some(rgb);
                            part.custom = false;
                            part.hex = colors::hex(rgb);
                        }
                        Choice::Custom => {
                            part.custom = true;
                            let rgb = part.color.unwrap_or([0xFF, 0x88, 0x00]);
                            part.color = Some(rgb);
                            part.hex = colors::hex(rgb);
                        }
                    }
                }
            }
            WelcomeEdit::Hex(i, value) => {
                if let Some(part) = parts.get_mut(i) {
                    part.hex = value.chars().filter(|c| c.is_ascii_hexdigit() || *c == '#').take(7).collect();
                    if let Some(rgb) = colors::parse_hex(&part.hex) {
                        part.color = Some(rgb);
                    }
                }
            }
            WelcomeEdit::Add => {
                if parts.len() < MAX_PARTS {
                    parts.push(Part::default());
                }
            }
            WelcomeEdit::Remove(i) => {
                if parts.len() > 1 && i < parts.len() {
                    parts.remove(i);
                }
            }
        }
        let message = encode(&parts);
        self.welcome_parts = parts;
        self.welcome_parts_for = message.clone();
        self.form.profile.welcome.message = message;
        self.queue_settings();
    }

    /// The host's colour in the current lobby, for "My player colour".
    fn own_rgb(&self) -> Option<Rgb> {
        let index = self.lobby.as_ref()?.slots.iter().find(|s| s.own)?.color?;
        super::hosting_view::PLAYER_RGB
            .get(index as usize)
            .map(|&(r, g, b)| [r, g, b])
    }

    /// The text to send for a chat line, coloured as chosen.
    pub(super) fn colored_chat(&self, value: &str) -> String {
        let rgb = match self.form.profile.chat_color {
            ChatColor::Default => None,
            ChatColor::Mine => self.own_rgb(),
            ChatColor::Rgb(rgb) => Some(rgb),
        };
        match rgb {
            None => value.to_owned(),
            Some(rgb) => colors::encode(&[Segment {
                color: Some(rgb),
                text: value.chars().take(CHAT_TEXT).collect(),
            }]),
        }
    }
}

fn choice_label(part: &Part) -> String {
    match part.color {
        None => "Default".into(),
        Some(_) if part.custom => "Custom…".into(),
        Some(rgb) => colors::name(rgb),
    }
}

/// The Options → Welcome message editor.
pub fn welcome_editor(app: &App) -> Element<'_, Message> {
    let parts = app.welcome_parts();
    let mut list = column![].spacing(8);
    for (i, part) in parts.iter().enumerate() {
        let mut choices = vec![("Default".to_owned(), Message::WelcomeEdit(WelcomeEdit::Color(i, Choice::Default)))];
        choices.extend(PALETTE.iter().map(|(name, rgb)| {
            ((*name).to_owned(), Message::WelcomeEdit(WelcomeEdit::Color(i, Choice::Rgb(*rgb))))
        }));
        choices.push(("Custom…".to_owned(), Message::WelcomeEdit(WelcomeEdit::Color(i, Choice::Custom))));
        let swatch = part.color.map(to_color).unwrap_or(p::TEXT);
        let mut line = row![
            effects::skin(
                text_input("Text for this part", &part.text)
                    .on_input(move |v| Message::WelcomeEdit(WelcomeEdit::Text(i, v)))
                    .padding([6, 12])
                    .size(14)
                    .style(p::input),
                Frame::Input,
            ),
            text("■").size(18).color(swatch),
            container(select(app, Menu::WelcomeColor(i as u8), choice_label(part), choices)).width(130),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if part.custom {
            line = line.push(
                effects::skin(
                    text_input("RRGGBB", &part.hex)
                        .on_input(move |v| Message::WelcomeEdit(WelcomeEdit::Hex(i, v)))
                        .padding([6, 8])
                        .size(14)
                        .width(90)
                        .style(p::input),
                    Frame::Input,
                ),
            );
        }
        line = line.push(action("Remove", Message::WelcomeEdit(WelcomeEdit::Remove(i)), parts.len() > 1));
        list = list.push(line);
    }
    let used = app.form.profile.welcome.message.len();
    let counter = text(format!("{used} / {MAX_BYTES} characters (colours count too)"))
        .size(13)
        .color(if used > MAX_BYTES { p::ERROR } else { p::MUTED });
    let preview = container(colored_line(&app.form.profile.welcome.message, 15, p::TEXT))
        .padding(10)
        .width(Fill)
        .style(p::panel);
    column![
        list,
        row![
            action("Add part", Message::WelcomeEdit(WelcomeEdit::Add), parts.len() < MAX_PARTS),
            counter,
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        muted("Preview"),
        preview,
    ]
    .spacing(10)
    .into()
}

/// Colour menu for the lobby chat box.
pub fn chat_color_menu(app: &App) -> Element<'_, Message> {
    let label = match app.form.profile.chat_color {
        ChatColor::Default => "Default".to_owned(),
        ChatColor::Mine => "My colour".to_owned(),
        ChatColor::Rgb(rgb) => colors::name(rgb),
    };
    let mut choices = vec![
        ("Default".to_owned(), Message::ChatColor(ChatColor::Default)),
        ("My colour".to_owned(), Message::ChatColor(ChatColor::Mine)),
    ];
    choices.extend(PALETTE.iter().map(|(name, rgb)| ((*name).to_owned(), Message::ChatColor(ChatColor::Rgb(*rgb)))));
    container(select(app, Menu::ChatColor, label, choices)).width(130).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_parts_round_trip_and_keep_custom_colours() {
        let message = "Hi |cffFF0303#{playername}|r, rules: |cff123456W3C|r";
        let parts = parts_of(message);
        assert_eq!(parts.len(), 4);
        assert!(!parts[1].custom, "red is in the palette");
        assert!(parts[3].custom && parts[3].hex == "123456");
        assert_eq!(encode(&parts), message);
        assert_eq!(parts_of(""), vec![Part::default()]);
    }
}
