//! Direct Strike player lookups against ds-report.com.
//!
//! `lookup` blocks, so it only ever runs on a short-lived background thread
//! (see `hosting::ds_check`). Network failures are never treated as a verdict.
use serde_json::json;
use std::time::Duration;

pub const URL: &str = "https://www.ds-report.com/api/w3c-player-details";
pub const ORIGIN: &str = "https://www.ds-report.com";
pub const REFERER: &str = "https://www.ds-report.com/";
pub const DEFAULT_PATCH: &str = "5Direct Strike 6_5_13f";
const TIMEOUT: Duration = Duration::from_secs(10);
/// ds-report sits behind a bot filter that rejects library user agents (ureq's default is
/// `ureq/2.x`). Present the request like the site's own page does.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// First characters of a reply, on one line, for the Activity page.
fn snippet(body: &str) -> String {
    let flat: String = body
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.is_empty() {
        "empty reply".into()
    } else {
        flat.chars().take(90).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DsStats {
    pub level: u32,
    pub matches: u32,
}

impl DsStats {
    /// The compact label shown beside a player in the launcher.
    pub fn badge(stats: Option<Self>) -> String {
        match stats {
            Some(s) => format!("[Lv. {} | {}m]", s.level, s.matches),
            None => "[Lv. N/A]".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    Found(DsStats),
    /// HTTP 404 or 500: the player is not on W3Champions.
    NotFound,
    /// Timeout, connection error or an unreadable answer. Never grounds for a kick.
    Failed,
}

impl Lookup {
    pub fn stats(self) -> Option<DsStats> {
        match self {
            Self::Found(stats) => Some(stats),
            _ => None,
        }
    }
}

/// A JSON number as a whole count: accepts `95`, `95.0` and `"95"`; rejects negatives.
fn count(value: &serde_json::Value) -> Option<u32> {
    let n = match value {
        serde_json::Value::Number(n) => n.as_f64()?,
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0 && n <= f64::from(u32::MAX)).then(|| n as u32)
}

/// Reads `level` and `filteredTotal.matches`. `level` is required. A player with a
/// profile but no games on this patch gets `filteredTotal: null` (or no `matches`):
/// that counts as 0 matches rather than an unreadable answer.
pub fn parse(body: &str) -> Option<DsStats> {
    let root: serde_json::Value = serde_json::from_str(body.trim_start_matches('\u{feff}')).ok()?;
    let level = count(root.get("level")?)?;
    let matches = match root.get("filteredTotal").and_then(|t| t.get("matches")) {
        None | Some(serde_json::Value::Null) => 0,
        Some(v) => count(v)?,
    };
    Some(DsStats { level, matches })
}

/// For the Activity page when a reply cannot be read: what `level` and
/// `filteredTotal` actually were, so the cause is visible despite the snippet cut.
fn explain_unreadable(body: &str) -> String {
    let Ok(root) = serde_json::from_str::<serde_json::Value>(body.trim_start_matches('\u{feff}')) else {
        return format!("not JSON: {}", snippet(body));
    };
    let show = |v: Option<&serde_json::Value>| match v {
        None => "missing".to_string(),
        Some(v) => v.to_string().chars().take(80).collect(),
    };
    format!(
        "level={}, filteredTotal={}",
        show(root.get("level")),
        show(root.get("filteredTotal"))
    )
}

pub fn request_body(tag: &str, patch: &str) -> String {
    json!({"BattleNetTag": tag, "PatchVersion": patch, "PickOrder": 0}).to_string()
}

pub fn validate_patch(patch: &str) -> Result<(), String> {
    if patch.trim().is_empty() || patch.len() > 64 || patch.chars().any(char::is_control) {
        return Err("Direct Strike patch version must be 1 to 64 characters on one line.".into());
    }
    Ok(())
}

/// Blocking. Call from a background thread only.
pub fn lookup(tag: &str, patch: &str) -> Lookup {
    lookup_explained(tag, patch).0
}

/// Like `lookup`, plus a short reason for the Activity page ("HTTP 403", "timed out"...).
pub fn lookup_explained(tag: &str, patch: &str) -> (Lookup, String) {
    let agent = ureq::AgentBuilder::new()
        .timeout(TIMEOUT)
        .user_agent(USER_AGENT)
        .build();
    let sent = agent
        .post(URL)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json, text/plain, */*")
        .set("Accept-Language", "en-US,en;q=0.9")
        .set("Origin", ORIGIN)
        .set("Referer", REFERER)
        .send_string(&request_body(tag, patch));
    match sent {
        Ok(response) => {
            let status = response.status();
            let text = response.into_string().unwrap_or_default();
            match parse(&text) {
                Some(stats) => (Lookup::Found(stats), format!("HTTP {status}")),
                None => (
                    Lookup::Failed,
                    format!("HTTP {status}, unreadable answer: {}", explain_unreadable(&text)),
                ),
            }
        }
        Err(ureq::Error::Status(code @ (404 | 500), _)) => {
            (Lookup::NotFound, format!("HTTP {code}"))
        }
        Err(ureq::Error::Status(code, response)) => {
            let text = response.into_string().unwrap_or_default();
            (Lookup::Failed, format!("HTTP {code}: {}", snippet(&text)))
        }
        Err(ureq::Error::Transport(error)) => (
            Lookup::Failed,
            format!("network: {error}").chars().take(120).collect(),
        ),
    }
}

/// Whether the filters (0 = off) say this player should be removed.
pub fn rejects(min_level: u32, min_matches: u32, result: Lookup) -> bool {
    if min_level == 0 && min_matches == 0 {
        return false;
    }
    match result {
        Lookup::NotFound => true,
        Lookup::Failed => false,
        Lookup::Found(s) => {
            (min_level > 0 && s.level < min_level) || (min_matches > 0 && s.matches < min_matches)
        }
    }
}

/// Why `rejects` removed a player, in words for lobby chat.
pub fn reject_reason(min_level: u32, min_matches: u32, result: Lookup) -> String {
    match result {
        Lookup::Found(s) => {
            let mut parts = Vec::new();
            if min_level > 0 && s.level < min_level {
                parts.push(format!("level {} is below {min_level}", s.level));
            }
            if min_matches > 0 && s.matches < min_matches {
                parts.push(format!("{} matches is below {min_matches}", s.matches));
            }
            format!("Direct Strike filter: {}", parts.join(" and "))
        }
        _ => "Direct Strike filter: not found on W3Champions".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn found(level: u32, matches: u32) -> Lookup {
        Lookup::Found(DsStats { level, matches })
    }

    #[test]
    fn level_and_filtered_matches_are_read_and_other_fields_ignored() {
        let body = r#"{"level":57,"name":"x","filteredTotal":{"matches":312,"wins":1},"extra":[1]}"#;
        assert_eq!(parse(body), Some(DsStats { level: 57, matches: 312 }));
        assert_eq!(parse("<html>"), None);
        assert_eq!(parse(r#"{"name":"x"}"#), None);
        assert_eq!(parse(r#"{"level":-1,"filteredTotal":{"matches":1}}"#), None);
    }

    #[test]
    fn profiles_without_games_on_the_patch_read_as_zero_matches() {
        let zero = Some(DsStats { level: 95, matches: 0 });
        assert_eq!(parse(r#"{"name":"p#1","level":95,"filteredTotal":null}"#), zero);
        assert_eq!(parse(r#"{"level":95}"#), zero);
        assert_eq!(parse(r#"{"level":95,"filteredTotal":{}}"#), zero);
        assert_eq!(parse(r#"{"level":95.0,"filteredTotal":{"matches":"12"}}"#), Some(DsStats { level: 95, matches: 12 }));
    }

    #[test]
    fn unreadable_replies_name_the_fields() {
        assert_eq!(explain_unreadable(r#"{"level":"abc"}"#), r#"level="abc", filteredTotal=missing"#);
        assert!(explain_unreadable("<html>").starts_with("not JSON"));
    }

    #[test]
    fn the_request_body_uses_the_documented_field_names() {
        let body: serde_json::Value =
            serde_json::from_str(&request_body("Name#1234", DEFAULT_PATCH)).unwrap();
        assert_eq!(body["BattleNetTag"], "Name#1234");
        assert_eq!(body["PatchVersion"], "5Direct Strike 6_5_13f");
        assert_eq!(body["PickOrder"], 0);
    }

    #[test]
    fn reply_snippets_are_short_single_lines() {
        assert_eq!(snippet(""), "empty reply");
        assert_eq!(snippet("  <html>\n <title>Just a moment</title> "), "<html> <title>Just a moment</title>");
        assert_eq!(snippet(&"x".repeat(500)).len(), 90);
    }

    #[test]
    fn disabled_filters_never_reject() {
        assert!(!rejects(0, 0, Lookup::NotFound));
        assert!(!rejects(0, 0, found(1, 0)));
    }

    #[test]
    fn missing_players_and_low_numbers_are_rejected_but_network_errors_are_not() {
        assert!(rejects(50, 0, Lookup::NotFound));
        assert!(rejects(0, 50, Lookup::NotFound));
        assert!(!rejects(50, 50, Lookup::Failed));
        assert!(rejects(50, 0, found(49, 999)));
        assert!(!rejects(50, 0, found(50, 0)));
        assert!(rejects(0, 50, found(99, 49)));
        assert!(!rejects(0, 50, found(1, 50)));
        assert!(rejects(50, 50, found(60, 10)));
        assert!(!rejects(50, 50, found(60, 60)));
    }

    #[test]
    fn reject_reasons_name_every_failed_minimum() {
        assert_eq!(
            reject_reason(10, 0, found(3, 99)),
            "Direct Strike filter: level 3 is below 10"
        );
        assert_eq!(
            reject_reason(10, 100, found(3, 40)),
            "Direct Strike filter: level 3 is below 10 and 40 matches is below 100"
        );
        assert!(reject_reason(10, 0, Lookup::NotFound).contains("not found"));
    }

    #[test]
    fn badges_show_level_and_matches_or_na() {
        assert_eq!(DsStats::badge(Some(DsStats { level: 12, matches: 340 })), "[Lv. 12 | 340m]");
        assert_eq!(DsStats::badge(None), "[Lv. N/A]");
    }
}
