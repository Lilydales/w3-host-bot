//! Custom game list from wc3stats.com (`GET https://api.wc3stats.com/gamelist`), plus
//! loose "same map" matching and keyword matching for room alerts.
//!
//! The list is public and works without Warcraft III running. Response:
//! `{"status":"OK","code":200,"body":[{"id","name","server","host","map","created",
//!  "uptime","slotsTaken","slotsTotal",…}]}`.
use serde::Deserialize;

pub const GAME_LIST_URL: &str = "https://api.wc3stats.com/gamelist";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedGame {
    pub id: u64,
    /// Room name as typed by its host ("ds mixx", "Direct Strike #12").
    pub name: String,
    /// Map file name without folders or extension.
    pub map: String,
    pub host: String,
    /// "eu", "us", "kr" …
    pub region: String,
    pub players: u32,
    pub max_players: u32,
    /// Seconds the room has been open, as reported by wc3stats.
    pub uptime: Option<u64>,
    /// Unix time the room was created.
    pub created: Option<u64>,
    /// Map preview picture URL, when wc3stats has one (usually none).
    pub thumbnail: Option<String>,
    /// Blizzard's own (official) game.
    pub official: bool,
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    status: String,
    #[serde(default)]
    body: Option<Vec<serde_json::Value>>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Entry {
    id: u64,
    name: String,
    server: String,
    host: String,
    map: String,
    uptime: Option<u64>,
    created: Option<u64>,
    thumbnail: Option<String>,
    is_official: bool,
    slots_taken: u32,
    slots_total: u32,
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

/// Parses a wc3stats game list. One malformed entry is skipped, not the whole list.
pub fn parse_wc3stats(bytes: &[u8]) -> Result<Vec<ListedGame>, String> {
    let response: Response = serde_json::from_slice(bytes).map_err(|error| {
        format!("Unexpected game list answer ({:?} error at line {}).", error.classify(), error.line())
    })?;
    if !response.status.is_empty() && !response.status.eq_ignore_ascii_case("ok") {
        return Err(format!("The game list service answered \"{}\".", response.status));
    }
    let body = response.body.ok_or("The game list answer has no games.")?;
    Ok(body
        .into_iter()
        .filter_map(|value| serde_json::from_value::<Entry>(value).ok())
        .filter(|entry| entry.id > 0)
        .map(|entry| ListedGame {
            id: entry.id,
            name: entry.name.trim().to_owned(),
            map: map_title(entry.map.trim()),
            host: entry.host.trim().to_owned(),
            region: entry.server.to_uppercase(),
            players: entry.slots_taken,
            max_players: entry.slots_total,
            uptime: entry.uptime,
            created: entry.created.filter(|t| *t > 0),
            thumbnail: entry.thumbnail.filter(|u| u.starts_with("https://")),
            official: entry.is_official,
        })
        .collect())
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

/// Alert keywords from "ds, direct strike, legion": comma or newline separated,
/// lower case, blanks dropped, at most 20.
pub fn keywords(text: &str) -> Vec<String> {
    text.split([',', ';', '\n'])
        .map(|k| k.trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .take(20)
        .collect()
}

/// Where a keyword is looked for: "host:bob" only in the host, "room:fast" only in the
/// room name, "map:legion" only in the map; no prefix = room name, map or host.
fn keyword_fields<'a>(game: &'a ListedGame, key: &'a str) -> (Vec<&'a str>, &'a str) {
    let all = vec![game.name.as_str(), game.map.as_str(), game.host.as_str()];
    let Some((prefix, rest)) = key.split_once(':') else { return (all, key) };
    match prefix.trim() {
        "host" => (vec![game.host.as_str()], rest),
        "room" | "name" => (vec![game.name.as_str()], rest),
        "map" => (vec![game.map.as_str()], rest),
        _ => (all, key),
    }
}

/// The first keyword that matches the room name, map or host.
/// A keyword of one short word (up to 3 letters, e.g. "ds") must be a whole word,
/// so "ds" matches "ds mixx" and "[DS] 3v3" but not "Kids TD" or "Odds".
/// Longer keywords match anywhere, ignoring spaces and symbols:
/// "direct strike" matches "DirectStrike_v7" and "Direct Strike #12".
/// Prefixes limit where to look: `host:`, `room:` (or `name:`), `map:`.
pub fn keyword_match<'a>(game: &ListedGame, keys: &'a [String]) -> Option<&'a str> {
    keys.iter()
        .find(|key| {
            let (fields, key) = keyword_fields(game, key);
            let key_words = words(key);
            if key_words.is_empty() {
                return false;
            }
            if key_words.len() == 1 && key_words[0].chars().count() <= 3 {
                return fields.iter().any(|f| words(f).contains(&key_words[0]));
            }
            let needle = key_words.concat();
            fields.iter().any(|f| words(f).concat().contains(&needle))
        })
        .map(String::as_str)
}

/// Search box on the Game list: like [`keyword_match`] (same `host:`, `room:`, `map:`
/// prefixes, spaces and symbols ignored) but any part of a word matches, so the list
/// narrows while you type ("d", "di", "dir"…). True when any of the comma separated
/// terms matches; no terms = everything matches.
pub fn search_match(game: &ListedGame, terms: &[String]) -> bool {
    terms.is_empty()
        || terms.iter().any(|term| {
            let (fields, term) = keyword_fields(game, term);
            let needle = words(term).concat();
            // "host:" with nothing after it yet: show every room until a name is typed.
            needle.is_empty() || fields.iter().any(|f| words(f).concat().contains(&needle))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(name: &str, map: &str) -> ListedGame {
        ListedGame {
            id: 1,
            name: name.into(),
            map: map.into(),
            host: String::new(),
            region: "EU".into(),
            players: 1,
            max_players: 6,
            uptime: None,
            created: None,
            thumbnail: None,
            official: false,
        }
    }

    #[test]
    fn parses_the_wc3stats_list() {
        let bytes = br#"{"status":"OK","code":200,"queryTime":0.0011,"body":[
          {"id":44733559,"name":"Warcraft Maul Reim Blitz #13","hash":"71c4","server":"eu",
           "host":"MaulBotB#2820","map":"Warcraft Maul Reimagined Beta14.1 5.0.0.w3x",
           "created":1795760790,"firstSeen":1795760792,"isOfficial":false,"uptime":568235,
           "slotsTaken":1,"slotsTotal":14,"thumbnail":null},
          {"id":46695375,"name":"Choicy","server":"eu","host":"HeliosMagno#1305",
           "map":"Anime Choice Arena V0.34B.w3x","uptime":2067,"slotsTaken":9,"slotsTotal":10},
          {"id":"bad"},
          {"name":"no id"}
        ]}"#;
        let games = parse_wc3stats(bytes).unwrap();
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].id, 44733559);
        assert_eq!(games[0].name, "Warcraft Maul Reim Blitz #13");
        assert_eq!(games[0].map, "Warcraft Maul Reimagined Beta14.1 5.0.0");
        assert_eq!(games[0].host, "MaulBotB#2820");
        assert_eq!(games[0].region, "EU");
        assert_eq!((games[0].players, games[0].max_players), (1, 14));
        assert_eq!(games[1].uptime, Some(2067));
        assert_eq!(games[0].created, Some(1795760790));
        assert_eq!(games[0].thumbnail, None);
        assert!(!games[0].official);
        let eight = parse_wc3stats(br#"{"status":"OK","body":[{"id":46700199,"name":"EIGHT SPIRES PVP TD",
          "hash":"b780","server":"eu","host":"abdushaw#2151","map":"Eight Spires v0.98d.w3x",
          "created":1796328562,"firstSeen":1796328562,"isOfficial":false,"uptime":463,
          "slotsTaken":1,"slotsTotal":16,"thumbnail":"http://insecure/x.png"}]}"#).unwrap();
        assert_eq!(eight[0].map, "Eight Spires v0.98d");
        assert_eq!((eight[0].players, eight[0].max_players, eight[0].uptime), (1, 16, Some(463)));
        assert_eq!(eight[0].thumbnail, None, "only https pictures are loaded");
        assert!(parse_wc3stats(br#"{"status":"ERROR","body":[]}"#).is_err());
        assert!(parse_wc3stats(br#"{"status":"OK"}"#).is_err());
        assert!(parse_wc3stats(b"<html>").is_err());
        assert!(parse_wc3stats(br#"{"status":"OK","body":[]}"#).unwrap().is_empty());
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
        let footies = map_family("Footmen.w3x");
        assert!(!similar(&game("f", ""), &footies));
        assert!(similar(&game("FOOTMEN FRENZY", ""), &footies));
    }

    #[test]
    fn keywords_match_whole_short_words_and_loose_long_ones() {
        let keys = keywords(" DS , direct strike;; ,legion\n");
        assert_eq!(keys, ["ds", "direct strike", "legion"]);
        assert_eq!(keyword_match(&game("ds mixx", ""), &keys), Some("ds"));
        assert_eq!(keyword_match(&game("[DS] 3v3", ""), &keys), Some("ds"));
        assert_eq!(keyword_match(&game("Kids TD", "Odds 1.0"), &keys), None);
        assert_eq!(keyword_match(&game("fun", "DirectStrike_v7"), &keys), Some("direct strike"));
        assert_eq!(keyword_match(&game("LEGIONTD pro", ""), &keys), Some("legion"));
        let mut by_host = game("x", "y");
        by_host.host = "DsHostBot#1".into();
        assert_eq!(keyword_match(&by_host, &keywords("dshostbot")), Some("dshostbot"));
        assert_eq!(keyword_match(&game("ds", ""), &[]), None);
        assert_eq!(keywords(&"a,".repeat(50)).len(), 20);
    }

    #[test]
    fn prefixes_limit_where_a_keyword_is_looked_for() {
        let mut g = game("fast ds", "Legion TD 11");
        g.host = "MaulBot#2824".into();
        assert_eq!(keyword_match(&g, &keywords("host:maulbot")), Some("host:maulbot"));
        assert_eq!(keyword_match(&g, &keywords("room:maulbot")), None);
        assert_eq!(keyword_match(&g, &keywords("map:ds")), None);
        assert_eq!(keyword_match(&g, &keywords("room:ds")), Some("room:ds"));
        assert_eq!(keyword_match(&g, &keywords("name: fast")), Some("name: fast"));
        assert_eq!(keyword_match(&g, &keywords("map:legion td")), Some("map:legion td"));
        assert_eq!(keyword_match(&g, &keywords("host:")), None, "empty keyword matches nothing");
        // An unknown prefix is part of the keyword.
        assert_eq!(keyword_match(&g, &keywords("td:x")), None);
    }

    #[test]
    fn search_matches_parts_of_words_while_typing() {
        let ds = game("Direct Strike #12", "Direct Strike 6.5.13f");
        let kids = game("Kids TD", "Kids Tower Defense");
        for typed in ["d", "di", "dire", "direct s", "DIRECTSTRIKE", "map:strike", "room:#12"] {
            assert!(search_match(&ds, &keywords(typed)), "{typed}");
        }
        assert!(search_match(&kids, &keywords("ds")), "search is looser than alert keywords");
        assert!(keyword_match(&kids, &keywords("ds")).is_none());
        assert!(!search_match(&kids, &keywords("strike")));
        assert!(search_match(&kids, &keywords("strike, kids")), "any term");
        assert!(search_match(&kids, &[]), "empty box shows everything");
        assert!(search_match(&kids, &keywords("host:")), "prefix alone shows everything");
        assert!(!search_match(&kids, &keywords("map:direct")));
    }
}

pub fn game_detail_url(id: u64) -> String {
    format!("{GAME_LIST_URL}/{id}")
}

/// One slot from a room's details, when wc3stats lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailSlot {
    /// Team or force name ("Team 1", "Unassigned"); empty when not given.
    pub team: String,
    /// Player name, or empty for an open/unknown slot.
    pub player: String,
    /// "occupied", "open", "closed" … as wc3stats reports it (lower case).
    pub status: String,
    /// Player colour as "#RRGGBB", when given.
    pub color: Option<String>,
    pub race: String,
    /// "Computer (normal)" style label for computer slots.
    pub computer: Option<String>,
    pub observer: bool,
}

impl DetailSlot {
    fn plain(team: String, player: String) -> Self {
        Self { team, player, status: String::new(), color: None, race: String::new(), computer: None, observer: false }
    }

    /// What to show for the slot: name, "Computer (hard)", "Open" or "Closed".
    pub fn label(&self) -> String {
        if !self.player.is_empty() {
            return self.player.clone();
        }
        if let Some(computer) = &self.computer {
            return computer.clone();
        }
        match self.status.as_str() {
            "closed" => "Closed".into(),
            _ => "Open".into(),
        }
    }
}

/// `GET /gamelist/{id}`: more about one room. Every field is optional, so a change on
/// wc3stats' side only hides that line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameDetail {
    pub host: String,
    pub clan: String,
    pub map_name: String,
    /// Folder inside Maps, e.g. "Download/ANDRPG".
    pub map_folder: String,
    pub map_version: String,
    pub checksum: String,
    pub sha1: String,
    pub thumbnail: Option<String>,
    pub created_at: String,
    pub last_seen_at: String,
    /// When wc3stats last read the slot roster; empty = never (no roster).
    pub roster_seen_at: String,
    pub players: Option<u32>,
    pub max_players: Option<u32>,
    pub region: String,
    pub slots: Vec<DetailSlot>,
}

fn text_at(value: &serde_json::Value, path: &[&str]) -> String {
    let mut v = value;
    for key in path {
        v = &v[*key];
    }
    match v {
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn player_name(slot: &serde_json::Value) -> String {
    for key in ["battleTag", "name", "player", "playerName"] {
        match &slot[key] {
            serde_json::Value::String(s) if !s.trim().is_empty() => return s.trim().to_owned(),
            serde_json::Value::Object(_) => {
                let inner = player_name(&slot[key]);
                if !inner.is_empty() {
                    return inner;
                }
            }
            _ => {}
        }
    }
    String::new()
}

/// "2026-12-03T20:36:13+00:00" → "2026-12-03 20:36 UTC".
fn short_time(raw: &str) -> String {
    if raw.len() >= 16 && raw.as_bytes()[10] == b'T' {
        let utc = raw.ends_with("+00:00") || raw.ends_with('Z');
        format!("{} {}{}", &raw[..10], &raw[11..16], if utc { " UTC" } else { "" })
    } else {
        raw.to_owned()
    }
}

pub fn parse_detail(bytes: &[u8]) -> Result<GameDetail, String> {
    let response: serde_json::Value = serde_json::from_slice(bytes).map_err(|error| {
        format!("Unexpected room details ({:?} error at line {}).", error.classify(), error.line())
    })?;
    let status = response["status"].as_str().unwrap_or("");
    if !status.is_empty() && !status.eq_ignore_ascii_case("ok") {
        return Err(format!("wc3stats answered \"{status}\" for this room."));
    }
    let body = &response["body"];
    if !body.is_object() {
        return Err("The room details are empty (the room may have closed).".into());
    }
    let map = &body["map"];
    let path = text_at(map, &["path"]).replace('\\', "/");
    let folder = path
        .rsplit_once('/')
        .map(|(dir, _)| dir.strip_prefix("Maps/").or(dir.strip_prefix("Maps")).unwrap_or(dir).trim_matches('/').to_owned())
        .unwrap_or_default();
    let mut map_name = text_at(map, &["name"]);
    if map_name.is_empty() {
        map_name = map_title(path.rsplit('/').next().unwrap_or(""));
    }
    let host = match &body["host"] {
        serde_json::Value::String(s) => s.trim().to_owned(),
        h => {
            let tag = text_at(h, &["battleTag"]);
            if tag.is_empty() { text_at(h, &["name"]) } else { tag }
        }
    };
    // Slots: from forces [{name, slots|players: [...]}] or a flat slots/players list.
    let mut slots = Vec::new();
    if let Some(forces) = map["forces"].as_array().or(body["forces"].as_array()) {
        for force in forces {
            let team = text_at(force, &["name"]);
            for key in ["slots", "players"] {
                for slot in force[key].as_array().into_iter().flatten() {
                    slots.push(DetailSlot::plain(team.clone(), player_name(slot)));
                }
            }
        }
    }
    if slots.is_empty() {
        // Documented format: flat slots with team/teamName, colorHex, race, status,
        // isComputer/computerType, isObserver and player {battleTag, …} or null.
        for key in ["slots", "players"] {
            for slot in body[key].as_array().into_iter().flatten() {
                let observer = slot["isObserver"].as_bool().unwrap_or(false);
                let mut team = text_at(slot, &["teamName"]);
                if team.is_empty() {
                    team = match &slot["team"] {
                        serde_json::Value::Number(n) => format!("Team {}", n.as_u64().map_or(0, |t| t + 1)),
                        other => other.as_str().unwrap_or("").trim().to_owned(),
                    };
                }
                if observer {
                    team = "Observers".into();
                }
                let computer = slot["isComputer"].as_bool().unwrap_or(false).then(|| {
                    let level = text_at(slot, &["computerType"]);
                    if level.is_empty() { "Computer".to_owned() } else { format!("Computer ({level})") }
                });
                let color = Some(text_at(slot, &["colorHex"])).filter(|c| {
                    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|h| h.is_ascii_hexdigit())
                });
                slots.push(DetailSlot {
                    team,
                    player: player_name(slot),
                    status: text_at(slot, &["status"]).to_lowercase(),
                    color,
                    race: text_at(slot, &["race"]),
                    computer,
                    observer,
                });
            }
        }
    }
    slots.truncate(24);
    Ok(GameDetail {
        clan: text_at(&body["host"], &["clan"]),
        host,
        map_name,
        map_folder: folder,
        map_version: text_at(map, &["version"]),
        checksum: text_at(map, &["checksum"]),
        sha1: text_at(map, &["sha1"]),
        thumbnail: map["thumbnail"].as_str().filter(|u| u.starts_with("https://")).map(str::to_owned),
        created_at: short_time(&text_at(body, &["createdAt"])),
        last_seen_at: short_time(&text_at(body, &["lastObservedAt"])),
        roster_seen_at: short_time(&text_at(body, &["rosterObservedAt"])),
        players: body["numPlayers"].as_u64().map(|n| n.min(64) as u32),
        max_players: body["numSlots"].as_u64().map(|n| n.min(64) as u32),
        region: text_at(body, &["region"]).to_uppercase(),
        slots,
    })
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    #[test]
    fn parses_the_room_details() {
        let bytes = br#"{"status":"OK","code":200,"queryTime":0.3594,"body":{
          "createdAt":"2026-12-03T20:36:13+00:00","firstObservedAt":"2026-12-03T20:36:19+00:00",
          "host":{"battleTag":"Personae#31997","clan":null,"discriminator":31997,"name":"Personae","portraitId":null},
          "id":46705321,"lastObservedAt":"2026-12-03T20:36:19+00:00",
          "map":{"checksum":"3314284638","fileId":44651915,"forces":[],"name":"AND_RPG_re_0.5_fix2",
            "normalizedName":"AND_RPG_re_0.5_fix2","path":"Maps\/Download\/ANDRPG\/AND_RPG_re_0.5_fix2.w3x",
            "sha1":"ee3e5eec02e635dcf038921f94aaa164479d414d","thumbnail":null,"version":null}}}"#;
        let d = parse_detail(bytes).unwrap();
        assert_eq!(d.host, "Personae#31997");
        assert_eq!(d.clan, "");
        assert_eq!(d.map_name, "AND_RPG_re_0.5_fix2");
        assert_eq!(d.map_folder, "Download/ANDRPG");
        assert_eq!(d.map_version, "");
        assert_eq!(d.checksum, "3314284638");
        assert_eq!(d.thumbnail, None);
        assert_eq!(d.created_at, "2026-12-03 20:36 UTC");
        assert!(d.slots.is_empty());
        assert_eq!(game_detail_url(46705321), "https://api.wc3stats.com/gamelist/46705321");
    }

    #[test]
    fn reads_the_documented_slot_roster() {
        // From https://wc3stats.com/assets/docs/api.txt (GET /gamelist/{id}).
        let bytes = br##"{"status":"OK","code":200,"body":{"id":4182,"name":"LoE Lords of Europe",
          "numPlayers":2,"numSlots":12,"region":"eu","rosterObservedAt":"2026-08-06T18:45:02+00:00",
          "slots":[
            {"color":"red","colorHex":"#FF0303","computerType":null,"handicap":100,"isComputer":false,
             "isObserver":false,"player":{"battleTag":"Anders#1234","clan":null,"discriminator":1234,
             "name":"Anders","portraitId":"p068"},"race":"human","status":"occupied","team":0,
             "teamName":"Westfall Alliance"},
            {"color":"blue","colorHex":"#0042FF","computerType":null,"handicap":100,"isComputer":false,
             "isObserver":false,"player":null,"race":"orc","status":"open","team":1},
            {"colorHex":"bad","isComputer":true,"computerType":"hard","player":null,"status":"occupied","team":1},
            {"isObserver":true,"player":{"battleTag":"Obs#9"},"status":"occupied","team":24},
            {"player":null,"status":"closed","team":1}
          ]}}"##;
        let d = parse_detail(bytes).unwrap();
        assert_eq!((d.players, d.max_players, d.region.as_str()), (Some(2), Some(12), "EU"));
        assert_eq!(d.roster_seen_at, "2026-08-06 18:45 UTC");
        let s = &d.slots;
        assert_eq!((s[0].team.as_str(), s[0].label(), s[0].color.as_deref(), s[0].race.as_str()),
                   ("Westfall Alliance", "Anders#1234".to_owned(), Some("#FF0303"), "human"));
        assert_eq!((s[1].team.as_str(), s[1].label()), ("Team 2", "Open".to_owned()));
        assert_eq!((s[2].label(), s[2].color.clone()), ("Computer (hard)".to_owned(), None));
        assert_eq!((s[3].team.as_str(), s[3].observer, s[3].label()), ("Observers", true, "Obs#9".to_owned()));
        assert_eq!(s[4].label(), "Closed");
        // Your two samples: no roster read yet.
        let none = parse_detail(br#"{"status":"OK","body":{"numPlayers":9,"numSlots":11,"region":"usw",
          "rosterObservedAt":null,"slots":[]}}"#).unwrap();
        assert!(none.slots.is_empty() && none.roster_seen_at.is_empty());
        assert_eq!((none.players, none.max_players, none.region.as_str()), (Some(9), Some(11), "USW"));
    }

    #[test]
    fn reads_slots_from_forces_or_a_flat_list_and_refuses_errors() {
        let forces = br#"{"status":"OK","body":{"map":{"forces":[
          {"name":"Team 1","slots":[{"player":{"battleTag":"A#1"}},{"name":""}]},
          {"name":"Team 2","players":[{"battleTag":"B#2"}]}]}}}"#;
        let d = parse_detail(forces).unwrap();
        assert_eq!(d.slots, [
            DetailSlot::plain("Team 1".into(), "A#1".into()),
            DetailSlot::plain("Team 1".into(), String::new()),
            DetailSlot::plain("Team 2".into(), "B#2".into()),
        ]);
        let flat = br#"{"status":"OK","body":{"host":"Bob#1","slots":[{"name":"C#3","team":"1"}]}}"#;
        let d = parse_detail(flat).unwrap();
        assert_eq!(d.host, "Bob#1");
        assert_eq!(d.slots[0].player, "C#3");
        assert_eq!(d.slots[0].team, "1");
        assert!(parse_detail(br#"{"status":"ERROR","body":null}"#).is_err());
        assert!(parse_detail(br#"{"status":"OK","body":null}"#).is_err());
        assert!(parse_detail(b"<html>").is_err());
    }
}
