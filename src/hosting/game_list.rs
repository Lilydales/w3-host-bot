//! The game's custom game list (`GetGameList` → `GameList`), read only.
//!
//! Only `id`, `region`, `currentPlayers` and `maxPlayers` are confirmed by the bot's
//! own use. The name, map and host fields are read from several likely names, so an
//! entry still shows (with a placeholder) if the game uses another one. The controller
//! logs the field names of the first entry once per session so they can be checked.
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedGame {
    pub id: u64,
    /// Room name as typed by its host ("ds mixx", "Direct Strike #12").
    pub name: String,
    /// Map file name without folders or extension, when the game reports it.
    pub map: String,
    pub host: String,
    pub region: String,
    pub players: u32,
    pub max_players: u32,
}

const NAME_KEYS: &[&str] = &["name", "gameName", "lobbyName", "title"];
const MAP_KEYS: &[&str] = &["mapName", "mapFile", "mapPath", "map", "mapFilename", "filename"];
const HOST_KEYS: &[&str] = &["host", "hostName", "hostBattleTag", "owner", "creator"];

fn first_text(game: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| match &game[*key] {
            Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
            // Some builds nest the map: {"map": {"name": …}}.
            Value::Object(inner) => ["name", "fileName", "path"]
                .iter()
                .find_map(|k| inner.get(*k).and_then(Value::as_str))
                .filter(|t| !t.trim().is_empty())
                .map(|t| t.trim().to_owned()),
            _ => None,
        })
        .unwrap_or_default()
}

fn number(game: &Value, key: &str) -> u32 {
    game[key].as_u64().map_or(0, |n| n.min(u64::from(u32::MAX)) as u32)
}

/// Map file name only: "Maps/Download/Direct Strike 6.5.13f.w3x" → "Direct Strike 6.5.13f".
fn map_title(raw: &str) -> String {
    let file = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".w3x") || lower.ends_with(".w3m") {
        file[..file.len() - 4].to_owned()
    } else {
        file.to_owned()
    }
}

/// The games in a `GameList` payload. `None` when the payload has no `games` array.
pub fn parse(payload: &Value) -> Option<Vec<ListedGame>> {
    let games = payload["games"].as_array()?;
    Some(
        games
            .iter()
            .filter(|game| game.is_object())
            .map(|game| ListedGame {
                id: game["id"].as_u64().unwrap_or(0),
                name: first_text(game, NAME_KEYS),
                map: map_title(&first_text(game, MAP_KEYS)),
                host: first_text(game, HOST_KEYS),
                region: game["region"].as_str().unwrap_or("").to_owned(),
                players: number(game, "currentPlayers"),
                max_players: number(game, "maxPlayers"),
            })
            .collect(),
    )
}

/// Field names of the first listed game, sorted (for the one-time diagnostic line).
pub fn field_names(payload: &Value) -> Option<String> {
    let first = payload["games"].as_array()?.first()?.as_object()?;
    let mut keys: Vec<&str> = first.keys().map(String::as_str).collect();
    keys.sort_unstable();
    Some(keys.join(", "))
}

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The words that name a map, without its version:
/// "Direct Strike 6.5.13f.w3x" → ["direct", "strike"]; "LegionTD_11.5-beta3" → ["legiontd"].
/// Words containing a digit (versions, player counts like "11p") and "v"/"beta"
/// style tags are dropped, so different versions of the same map match.
pub fn map_family(map_file: &str) -> Vec<String> {
    const TAGS: &[&str] = &["v", "ver", "version", "beta", "alpha", "fix", "hf", "w3x", "w3m", "protected", "official"];
    words(&map_title(map_file))
        .into_iter()
        .filter(|w| !w.chars().any(|c| c.is_ascii_digit()) && !TAGS.contains(&w.as_str()))
        .collect()
}

/// A listed game looks like the same map as `family` (from [`map_family`]):
/// - its map name contains all the family words (any version), or
/// - its room name contains all the family words, or
/// - its room name has the family's initials as a word ("ds mixx" for Direct Strike),
///   only for families of two or more words so single letters never match.
pub fn similar(game: &ListedGame, family: &[String]) -> bool {
    if family.is_empty() {
        return false;
    }
    let squash = |text: &str| words(text).concat();
    let has_all = |text: &str| {
        let squashed = squash(text);
        !squashed.is_empty() && family.iter().all(|w| squashed.contains(w.as_str()))
    };
    if has_all(&game.map) || has_all(&game.name) {
        return true;
    }
    if family.len() >= 2 {
        let initials: String = family.iter().filter_map(|w| w.chars().next()).collect();
        return words(&game.name).iter().any(|w| *w == initials);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn game(name: &str, map: &str) -> ListedGame {
        ListedGame {
            id: 1,
            name: name.into(),
            map: map.into(),
            host: String::new(),
            region: "EU".into(),
            players: 1,
            max_players: 6,
        }
    }

    #[test]
    fn parses_known_and_likely_fields_and_tolerates_missing_ones() {
        let payload = json!({"games":[
            {"id":42,"region":"EU","currentPlayers":3,"maxPlayers":6,
             "name":"ds mixx","mapFile":"Maps/Download/Direct Strike 6.5.13f.w3x","host":"Bob#1"},
            {"id":7,"region":"US","currentPlayers":1,"maxPlayers":12,
             "gameName":"LTD","map":{"name":"Legion TD 11.5.w3x"}},
            {"id":8},
            "not a game"
        ]});
        let games = parse(&payload).unwrap();
        assert_eq!(games.len(), 3);
        assert_eq!(games[0].name, "ds mixx");
        assert_eq!(games[0].map, "Direct Strike 6.5.13f");
        assert_eq!(games[0].host, "Bob#1");
        assert_eq!((games[0].players, games[0].max_players), (3, 6));
        assert_eq!(games[1].name, "LTD");
        assert_eq!(games[1].map, "Legion TD 11.5");
        assert_eq!(games[2], ListedGame { id: 8, name: String::new(), map: String::new(), host: String::new(), region: String::new(), players: 0, max_players: 0 });
        assert!(parse(&json!({})).is_none());
        assert_eq!(field_names(&payload).unwrap(), "currentPlayers, host, id, mapFile, maxPlayers, name, region");
    }

    #[test]
    fn map_family_drops_versions() {
        assert_eq!(map_family("Direct Strike 6.5.13f.w3x"), ["direct", "strike"]);
        assert_eq!(map_family("C:/Maps/DirectStrike_v6.6.w3x"), ["directstrike"]);
        assert_eq!(map_family("Legion_TD_11.5-beta3_Team_OZE.w3x"), ["legion", "td", "team", "oze"]);
        assert!(map_family("1.2.3.w3x").is_empty());
    }

    #[test]
    fn similar_matches_other_versions_and_short_room_names() {
        let ds = map_family("Direct Strike 6.5.13f.w3x");
        assert!(similar(&game("anything", "Direct Strike 6.6.0a"), &ds));
        assert!(similar(&game("anything", "DirectStrike_v7"), &ds));
        assert!(similar(&game("DIRECT STRIKE #12", ""), &ds));
        assert!(similar(&game("ds mixx", ""), &ds));
        assert!(similar(&game("[DS] 3v3 fast", ""), &ds));
        assert!(!similar(&game("dsx tower", ""), &ds));
        assert!(!similar(&game("Legion TD", "Legion TD 11.5"), &ds));
        assert!(!similar(&game("ds", ""), &[]));
        // One-word families never match by initials.
        let footies = map_family("Footmen.w3x");
        assert!(!similar(&game("f", ""), &footies));
        assert!(similar(&game("FOOTMEN FRENZY", ""), &footies));
    }
}
