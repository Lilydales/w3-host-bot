//! Warcraft III chat colour codes: `|cAARRGGBB text |r`.
//!
//! Used for coloured welcome messages and coloured lobby chat. Whether the game shows
//! colours for messages sent through the bot is not verified yet; uncoloured text is
//! never changed, so a plain welcome behaves exactly as before.
use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];

/// One piece of text and its colour (`None` = the game's default chat colour).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub color: Option<Rgb>,
    pub text: String,
}

/// Named colours offered in the editors (Warcraft III player colours first).
pub const PALETTE: [(&str, Rgb); 12] = [
    ("Red", [0xFF, 0x03, 0x03]),
    ("Blue", [0x00, 0x42, 0xFF]),
    ("Teal", [0x1C, 0xE6, 0xB9]),
    ("Purple", [0x54, 0x00, 0x81]),
    ("Yellow", [0xFF, 0xFC, 0x00]),
    ("Orange", [0xFE, 0x8A, 0x0E]),
    ("Green", [0x20, 0xC0, 0x00]),
    ("Pink", [0xE5, 0x5B, 0xB0]),
    ("Gold", [0xFF, 0xCC, 0x00]),
    ("Light blue", [0x7E, 0xBF, 0xF1]),
    ("Grey", [0x95, 0x96, 0x97]),
    ("White", [0xFF, 0xFF, 0xFF]),
];

/// The colour of the host's own chat lines, chosen in the lobby chat box.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatColor {
    #[default]
    Default,
    /// The host's player colour in the current lobby.
    Mine,
    Rgb(Rgb),
}

pub fn name(color: Rgb) -> String {
    PALETTE
        .iter()
        .find(|(_, rgb)| *rgb == color)
        .map(|(name, _)| (*name).to_owned())
        .unwrap_or_else(|| format!("#{}", hex(color)))
}

pub fn hex(color: Rgb) -> String {
    format!("{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

/// "FF8800" or "#ff8800" → colour.
pub fn parse_hex(value: &str) -> Option<Rgb> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&value[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// Length of a `|cAARRGGBB` start code at the beginning of `text`, with its colour.
fn start_code(text: &str) -> Option<Rgb> {
    let bytes = text.as_bytes();
    (bytes.len() >= 10
        && bytes[0] == b'|'
        && matches!(bytes[1], b'c' | b'C')
        && bytes[2..10].iter().all(u8::is_ascii_hexdigit))
    .then(|| parse_hex(&text[4..10]))
    .flatten()
}

fn is_reset(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0] == b'|' && matches!(bytes[1], b'r' | b'R')
}

/// Splits coloured text into segments. Empty segments are dropped; anything that is
/// not a valid code stays as text.
pub fn parse(text: &str) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut color = None;
    let mut current = String::new();
    let mut rest = text;
    let flush = |segments: &mut Vec<Segment>, current: &mut String, color: Option<Rgb>| {
        if !current.is_empty() {
            segments.push(Segment { color, text: std::mem::take(current) });
        }
    };
    while let Some(ch) = rest.chars().next() {
        if let Some(rgb) = start_code(rest) {
            flush(&mut segments, &mut current, color);
            color = Some(rgb);
            rest = &rest[10..];
        } else if is_reset(rest) {
            flush(&mut segments, &mut current, color);
            color = None;
            rest = &rest[2..];
        } else {
            current.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    flush(&mut segments, &mut current, color);
    segments
}

/// Joins segments back into chat text; coloured pieces get `|cff…` and `|r`.
pub fn encode(segments: &[Segment]) -> String {
    let mut out = String::new();
    for segment in segments.iter().filter(|s| !s.text.is_empty()) {
        match segment.color {
            Some(rgb) => {
                out.push_str("|cff");
                out.push_str(&hex(rgb));
                out.push_str(&segment.text);
                out.push_str("|r");
            }
            None => out.push_str(&segment.text),
        }
    }
    out
}

/// Text without colour codes (for logs, previews and length checks).
pub fn plain(text: &str) -> String {
    parse(text).into_iter().map(|s| s.text).collect()
}

/// Cuts `text` to at most `max` bytes without splitting a character or a colour code,
/// closing a colour that the cut left open.
pub fn safe_cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = 0;
    let mut open = false;
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        let (step, opens, closes) = if start_code(rest).is_some() {
            (10, true, false)
        } else if is_reset(rest) {
            (2, false, true)
        } else {
            (ch.len_utf8(), false, false)
        };
        // Keep room for a closing "|r" while a colour is open.
        let reserve = if open || opens { 2 } else { 0 };
        if end + step + reserve > max {
            break;
        }
        end += step;
        open = (open || opens) && !closes;
        rest = &rest[step..];
    }
    let mut out = text[..end].to_owned();
    // Drop a start code that has no text after it.
    if out.len() >= 10 && start_code(&out[out.len() - 10..]).is_some() {
        out.truncate(out.len() - 10);
        open = parse(&out).last().is_some_and(|s| s.color.is_some()) && !out.ends_with("|r");
    }
    if open {
        out.push_str("|r");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coloured_text_round_trips() {
        let parts = vec![
            Segment { color: None, text: "Welcome ".into() },
            Segment { color: Some([0xFF, 0xCC, 0x00]), text: "#{playername}".into() },
            Segment { color: None, text: ", type ".into() },
            Segment { color: Some([0x20, 0xC0, 0x00]), text: "!help".into() },
        ];
        let text = encode(&parts);
        assert_eq!(text, "Welcome |cffFFCC00#{playername}|r, type |cff20C000!help|r");
        assert_eq!(parse(&text), parts);
        assert_eq!(plain(&text), "Welcome #{playername}, type !help");
    }

    #[test]
    fn plain_text_and_broken_codes_stay_as_they_are() {
        assert_eq!(encode(&parse("Hello all")), "Hello all");
        assert_eq!(plain("a |cff12 b"), "a |cff12 b");
        assert_eq!(parse("|CFFff0000x|R").first().unwrap().color, Some([0xFF, 0, 0]));
        assert_eq!(parse_hex("#ff8800"), Some([0xFF, 0x88, 0]));
        assert_eq!(parse_hex("FF88"), None);
    }

    #[test]
    fn cutting_never_breaks_a_code() {
        let text = "Hi |cffFF0000abcdef|r and more";
        for max in 0..text.len() {
            let cut = safe_cut(text, max);
            assert!(cut.len() <= max, "{max}: {cut}");
            // Every start has a matching reset and nothing half-written remains.
            assert_eq!(cut.matches("|cff").count(), cut.matches("|r").count(), "{max}: {cut}");
            assert!(!cut.ends_with('|'), "{max}: {cut}");
        }
        assert_eq!(safe_cut(text, 100), text);
    }
}
