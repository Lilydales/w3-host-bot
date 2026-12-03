//! Local match and play history. The SQLite connection is owned by the UI thread.
use std::{fmt::Write, path::Path, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use ghost_reforged::bans::BanList;

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Resolve the local calendar time in Windows, not in the SQLite DLL.
#[cfg(windows)]
pub(super) fn local_stamp(epoch: u64) -> Result<String, String> {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx},
    };
    const EPOCH_DIFF: u64 = 11_644_473_600;
    let ticks = epoch.checked_add(EPOCH_DIFF).and_then(|secs| secs.checked_mul(10_000_000))
        .ok_or("Timestamp is out of range.")?;
    let file_time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // Both output buffers live across the calls; a null timezone selects the active zone.
    if unsafe { FileTimeToSystemTime(&file_time, &mut utc) } == 0
        || unsafe { SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &utc, &mut local) } == 0
    {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", local.wYear, local.wMonth,
        local.wDay, local.wHour, local.wMinute, local.wSecond))
}

#[cfg(not(windows))]
pub(super) fn local_stamp(_: u64) -> Result<String, String> {
    Err("Local history requires Windows.".into())
}

pub(super) fn local_day(epoch: u64) -> Result<String, String> {
    local_stamp(epoch).map(|stamp| stamp[..10].to_owned())
}

fn usage_query(
    start: u64, end: u64, playing: bool,
    day_for: impl Fn(u64) -> Result<String, String>,
) -> Result<Option<String>, String> {
    // The caller caps this window at 30 seconds. Convert each second so a
    // checkpoint that crosses local midnight is credited to both dates.
    let mut days = std::collections::BTreeMap::<String, u64>::new();
    for tick in start..end {
        *days.entry(day_for(tick)?).or_default() += 1;
    }
    if days.is_empty() { return Ok(None); }
    let values = days.into_iter().map(|(day, seconds)| {
        let in_game = if playing { seconds } else { 0 };
        format!("({},{seconds},{in_game})", literal(&day))
    }).collect::<Vec<_>>().join(",");
    Ok(Some(include_str!("history_usage.sql").replace("{values}", &values)))
}

// Encode text as a hex literal so no player-controlled bytes become SQL syntax.
fn literal(value: &str) -> String {
    let mut result = "CAST(X'".to_owned();
    for byte in value.bytes() { let _ = write!(result, "{byte:02x}"); }
    result.push_str("' AS TEXT)");
    result
}

pub(super) struct Game {
    pub id: i64,
    pub daily_number: u64,
    pub room: String,
    pub map: String,
    pub started: String,
    pub duration: Option<u64>,
    pub state: String,
    /// "Replay read · …" or "Replay not read: …" ("" before 0.46.1 or still waiting).
    pub replay: String,
}
pub(super) struct Player {
    pub name: String,
    pub own: bool,
    pub early_reason: String,
    pub banned: bool,
}
pub(super) struct ErrorRow {
    pub at: String,
    pub source: String,
    pub message: String,
}

/// Errors kept in the database; older ones are removed.
const KEEP_ERRORS: u32 = 2000;

pub(super) struct Day {
    pub date: String,
    pub hosting: u64,
    pub playing: u64,
    pub games: u64,
}

/// One replay to import into History.
pub(super) struct ReplayImport {
    pub room: String,
    pub map: String,
    /// When the match started (seconds since 1970): replay save time minus its length.
    pub started_epoch: u64,
    pub length_ms: u64,
    pub players: Vec<String>,
    /// Your BattleTag(s), marked as "you" in the roster.
    pub own: Vec<String>,
    /// "path|saved|size" and "sha256:…".
    pub files: Vec<String>,
    pub note: String,
}

/// A match recorded live whose replay was never read (bot stopped, updated or closed
/// before reading it, or every read failed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PendingReplay {
    pub id: i64,
    pub room: String,
    /// Start time in seconds since 1970 (UTC).
    pub started: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ImportOutcome {
    /// A new match was added.
    Added,
    /// The replay belongs to a match already in History (recorded live, replay missing).
    Attached(i64),
    /// This replay (or a copy of it) is already in History.
    Duplicate,
    Failed(String),
}

/// "YYYY-MM-DD HH:MM:SS" → seconds on a continuous scale (for comparing two stamps).
fn stamp_seconds(stamp: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<i64>().ok();
    let (y, m, d) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hh, mm, ss) = (number(11..13)?, number(14..16)?, number(17..19)?);
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

#[derive(Default)]
pub(super) struct History {
    db: Option<db::Db>,
    pub error: Option<String>,
    pub filter: String,
    pub page: u32,
    pub more: bool,
    pub games: Vec<Game>,
    pub days: Vec<Day>,
    pub today: Option<String>,
    pub selected: Option<i64>,
    pub players: Vec<Player>,
    pub pending_ban: Option<String>,
    pub ban_reason: String,
    pub notice: String,
    active: Option<i64>,
    pub replay_match: Option<i64>,
    /// "Import replays…" is reading a folder, and its last result.
    pub importing: bool,
    pub import_note: String,
    checkpoint: Option<Instant>,
    /// Games each player started with you under this bot: lower-case name →
    /// (games, local date of the most recent one). Only this bot's own history.
    together: std::collections::HashMap<String, (u64, String)>,
    /// Direct Strike level from each player's latest replay save: lower-case name → level.
    levels: std::collections::HashMap<String, u32>,
    /// History page shows the Errors list instead of a match roster.
    pub show_errors: bool,
    pub errors: Vec<ErrorRow>,
    pub error_count: u64,
}

impl History {
    pub fn open(directory: &Path) -> Self {
        let opened = db::Db::open(&directory.join("history.sqlite3"))
            .map_err(|error| format!("Open history database: {error}"))
            .and_then(|db| {
                db.exec(include_str!("history.sql"))
                    .map_err(|error| format!("Initialise history schema: {error}"))?;
                db.exec("UPDATE matches SET state='Interrupted' WHERE state='In progress'")
                    .map_err(|error| format!("Recover interrupted matches: {error}"))?;
                Ok(db)
            });
        match opened {
            Ok(db) => Self { db: Some(db), ..Self::default() },
            Err(error) => Self { error: Some(error), ..Self::default() },
        }
    }

    fn sql(&mut self, sql: &str) -> Option<Vec<Vec<String>>> {
        match self.db.as_ref()?.exec(sql) {
            Ok(rows) => Some(rows),
            Err(error) => { self.error = Some(error); None }
        }
    }

    pub fn started_hosting(&mut self) { self.checkpoint = Some(Instant::now()); }

    pub fn checkpoint(&mut self, force: bool) -> bool {
        let Some(last) = self.checkpoint else { return false; };
        let elapsed = last.elapsed().as_secs();
        if elapsed == 0 || (!force && elapsed < 15) { return false; }
        let end = unix_now();
        let start = end.saturating_sub(elapsed.min(30)); // Do not charge a long sleep as play.
        self.checkpoint = Some(last + Duration::from_secs(elapsed));
        match usage_query(start, end, self.active.is_some(), local_day) {
            Ok(Some(query)) => self.sql(&query).is_some(),
            Ok(None) => false,
            Err(error) => { self.error = Some(format!("Resolve local usage date: {error}")); false }
        }
    }

    pub fn stopped_hosting(&mut self, seconds: Option<u64>) {
        self.finish_match(seconds, "Interrupted");
        self.checkpoint = None;
    }

    pub fn game_started(&mut self, room: &str, map: &str, roster: &[String], own: Option<&str>) {
        if self.checkpoint.is_none() || self.active.is_some() || self.db.is_none() { return; }
        self.checkpoint(true);
        let started = match local_stamp(unix_now()) {
            Ok(started) => started,
            Err(error) => { self.error = Some(format!("Resolve local match start time: {error}")); return; }
        };
        let mut sql = format!("BEGIN; INSERT INTO matches(room,map,started) VALUES ({},{},{});",
            literal(room), literal(map), literal(&started));
        for (name, me) in roster.iter().map(|name| (name.as_str(), false)).chain(own.into_iter().map(|name| (name, true))) {
            let _ = write!(sql, "INSERT OR REPLACE INTO roster SELECT max(id),{},{} FROM matches;", literal(name), u8::from(me));
        }
        sql.push_str("SELECT max(id) FROM matches; COMMIT;");
        let Some(db) = &self.db else { return; };
        match db.exec(&sql) {
            Ok(rows) => {
                self.active = rows.first().and_then(|row| row.first()).and_then(|id| id.parse().ok());
                if self.active.is_none() {
                    self.error = Some("Save match and roster: SQLite returned no valid match ID.".into());
                }
                self.refresh_together();
            }
            Err(error) => {
                let _ = db.exec("ROLLBACK");
                self.error = Some(format!("Save match and roster: {error}"));
            }
        }
    }

    pub fn active_match(&self) -> Option<i64> { self.active }

    /// Replays already read, except the one read for `except` (so "Read again" on the
    /// same match still works).
    pub fn read_replays(&mut self, except: Option<i64>) -> std::collections::HashSet<String> {
        if self.db.is_none() {
            return Default::default();
        }
        let filter = except.map_or_else(String::new, |id| format!(" WHERE match_id IS NOT {id}"));
        self.sql(&format!("SELECT file FROM replay_files{filter}"))
            .map(|rows| rows.into_iter().filter_map(|r| r.into_iter().next()).collect())
            .unwrap_or_default()
    }

    /// Records the outcome of reading a match's replay, and which file was used.
    /// `files` are the replay's identities: "path|saved|size" and "sha256:…" (contents),
    /// so the same replay is recognised again even after it was copied or renamed.
    pub fn note_replay(&mut self, match_id: Option<i64>, files: &[String], note: &str) {
        if self.db.is_none() {
            return;
        }
        let id = match_id.map_or_else(|| "NULL".to_owned(), |id| id.to_string());
        let mut sql = String::new();
        for file in files.iter().filter(|f| !f.is_empty()) {
            let _ = write!(sql, "INSERT OR REPLACE INTO replay_files VALUES ({},{id});", literal(file));
        }
        if let Some(match_id) = match_id {
            let _ = write!(sql, "INSERT OR REPLACE INTO replay_notes VALUES ({match_id},{});", literal(note));
        }
        if !sql.is_empty() {
            self.sql(&sql);
        }
    }

    /// True when any of these replay identities was already recorded (read or imported).
    pub fn replay_known(&mut self, files: &[String]) -> bool {
        if self.db.is_none() {
            return false;
        }
        let list: Vec<String> = files.iter().filter(|f| !f.is_empty()).map(|f| literal(f)).collect();
        if list.is_empty() {
            return false;
        }
        self.sql(&format!("SELECT 1 FROM replay_files WHERE file IN ({}) LIMIT 1", list.join(",")))
            .is_some_and(|rows| !rows.is_empty())
    }

    /// Every BattleTag recorded as "you" in History.
    /// Matches from the last `days` days that still have no replay: recorded live (not
    /// imported), finished or interrupted, never given a replay file, and not "Replay
    /// ignored". The match being played now is left out.
    pub fn pending_replays(&mut self, days: u64) -> Vec<PendingReplay> {
        if self.db.is_none() {
            return Vec::new();
        }
        let now = unix_now();
        let (Ok(cutoff), Ok(now_stamp)) = (local_stamp(now.saturating_sub(days * 86_400)), local_stamp(now)) else {
            return Vec::new();
        };
        // Local wall clock minus UTC, to turn stored local times back into UTC seconds.
        let Some(offset) = stamp_seconds(&now_stamp).map(|local| local as i64 - now as i64) else {
            return Vec::new();
        };
        let active = self.active.map_or_else(String::new, |id| format!(" AND m.id <> {id}"));
        let sql = format!(
            "SELECT m.id, m.room, m.started FROM matches m \
             WHERE m.state NOT IN ('Imported', 'In progress') AND m.started >= {}{active} \
             AND NOT EXISTS (SELECT 1 FROM replay_files f WHERE f.match_id = m.id) \
             AND coalesce((SELECT note FROM replay_notes n WHERE n.match_id = m.id), '') NOT LIKE 'Replay ignored%' \
             ORDER BY m.id",
            literal(&cutoff)
        );
        self.sql(&sql)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|row| {
                let id = row.first()?.parse().ok()?;
                let local = stamp_seconds(row.get(2)?)? as i64;
                Some(PendingReplay { id, room: row.get(1)?.clone(), started: (local - offset).max(0) as u64 })
            })
            .collect()
    }

    pub fn own_names(&mut self) -> Vec<String> {
        if self.db.is_none() {
            return Vec::new();
        }
        self.sql("SELECT DISTINCT player FROM roster WHERE own=1")
            .map(|rows| rows.into_iter().filter_map(|r| r.into_iter().next()).collect())
            .unwrap_or_default()
    }

    /// Adds a match from an imported replay, or attaches the replay to the match it
    /// belongs to. The same match = same room name, started within 15 minutes
    /// (`started` = replay save time minus its length).
    pub fn import_replay(&mut self, import: &ReplayImport) -> ImportOutcome {
        if self.db.is_none() {
            return ImportOutcome::Failed("History is not available.".into());
        }
        if self.replay_known(&import.files) {
            return ImportOutcome::Duplicate;
        }
        let Ok(started) = local_stamp(import.started_epoch) else {
            return ImportOutcome::Failed("could not work out the local start time".into());
        };
        let Some(candidates) = self.sql(&format!(
            "SELECT id, started, EXISTS (SELECT 1 FROM replay_files f WHERE f.match_id = m.id) \
             FROM matches m WHERE room = {}",
            literal(&import.room)
        )) else {
            return ImportOutcome::Failed("History could not be searched".into());
        };
        let target = stamp_seconds(&started);
        let existing = candidates
            .iter()
            .filter_map(|r| Some((r.first()?.parse::<i64>().ok()?, stamp_seconds(r.get(1)?)?, r.get(2)? == "1")))
            .filter(|(_, at, _)| target.is_some_and(|t| t.abs_diff(*at) <= 15 * 60))
            .min_by_key(|(_, at, _)| target.map_or(u64::MAX, |t| t.abs_diff(*at)));
        let duration = import.length_ms / 1000;
        let files: String = import
            .files
            .iter()
            .filter(|f| !f.is_empty())
            .map(|f| format!("INSERT OR REPLACE INTO replay_files VALUES ({}, (SELECT id FROM import_target));", literal(f)))
            .collect();
        let note = literal(&import.note);
        let (sql, outcome) = match existing {
            // The match is there and already has its replay: this file is another copy.
            Some((_, _, true)) => return ImportOutcome::Duplicate,
            Some((id, _, false)) => (
                format!(
                    "BEGIN; CREATE TEMP TABLE IF NOT EXISTS import_target(id INTEGER); DELETE FROM import_target; \
                     INSERT INTO import_target VALUES ({id}); \
                     UPDATE matches SET duration = coalesce(duration, {duration}) WHERE id = {id}; \
                     {files} INSERT OR REPLACE INTO replay_notes VALUES ({id}, {note}); COMMIT;"
                ),
                ImportOutcome::Attached(id),
            ),
            None => {
                let mut roster = String::new();
                for player in &import.players {
                    let own = import.own.iter().any(|o| o.eq_ignore_ascii_case(player));
                    let _ = write!(
                        roster,
                        "INSERT OR REPLACE INTO roster VALUES ((SELECT id FROM import_target), {}, {});",
                        literal(player),
                        u8::from(own)
                    );
                }
                (
                    format!(
                        "BEGIN; INSERT INTO matches(room,map,started,duration,state) VALUES ({},{},{},{duration},'Imported'); \
                         CREATE TEMP TABLE IF NOT EXISTS import_target(id INTEGER); DELETE FROM import_target; \
                         INSERT INTO import_target SELECT max(id) FROM matches; {roster} {files} \
                         INSERT OR REPLACE INTO replay_notes VALUES ((SELECT id FROM import_target), {note}); COMMIT;",
                        literal(&import.room),
                        literal(&import.map),
                        literal(&started)
                    ),
                    ImportOutcome::Added,
                )
            }
        };
        let Some(db) = &self.db else { return ImportOutcome::Failed("History is not available.".into()) };
        match db.exec(&sql) {
            Ok(_) => outcome,
            Err(error) => {
                let _ = db.exec("ROLLBACK");
                ImportOutcome::Failed(error)
            }
        }
    }

    /// Saves Direct Strike levels read from a replay. `seen` is when that match was
    /// played (local time, default now); an older replay never replaces a newer level.
    pub fn record_levels(&mut self, levels: &[(String, u32, u64)], seen: Option<&str>) {
        if self.db.is_none() || levels.is_empty() {
            return;
        }
        let seen = seen.map_or_else(|| local_stamp(unix_now()).unwrap_or_default(), str::to_owned);
        let mut sql = "BEGIN;".to_owned();
        for (name, level, xp) in levels {
            let _ = write!(
                sql,
                "INSERT INTO ds_levels VALUES ({},{level},{xp},{}) ON CONFLICT(player) DO UPDATE \
                 SET level=excluded.level, xp=excluded.xp, seen=excluded.seen WHERE excluded.seen >= ds_levels.seen;",
                literal(name),
                literal(&seen)
            );
        }
        sql.push_str("COMMIT;");
        if self.sql(&sql).is_none()
            && let Some(db) = &self.db
        {
            let _ = db.exec("ROLLBACK");
        }
        self.refresh_levels();
    }

    pub fn refresh_levels(&mut self) {
        if self.db.is_none() {
            return;
        }
        let Some(rows) = self.sql("SELECT lower(player), level FROM ds_levels") else { return };
        self.levels = rows
            .into_iter()
            .filter_map(|r| Some((r.first()?.clone(), r.get(1)?.parse().ok()?)))
            .collect();
    }

    /// Last known Direct Strike level of a player (from a replay), any letter case.
    pub fn ds_level(&self, name: &str) -> Option<u32> {
        self.levels.get(&name.to_lowercase()).copied()
    }

    /// Reloads how many recorded matches each guest played with you.
    pub fn refresh_together(&mut self) {
        if self.db.is_none() { return; }
        let Some(rows) = self.sql("SELECT lower(r.player), count(DISTINCT r.match_id), \
            max(substr(m.started,1,10)) FROM roster r JOIN matches m ON m.id = r.match_id \
            WHERE r.own = 0 GROUP BY lower(r.player)") else { return; };
        self.together = rows.into_iter().filter_map(|r| {
            Some((r.first()?.clone(), (r.get(1)?.parse().ok()?, r.get(2).cloned().unwrap_or_default())))
        }).collect();
    }

    /// (games played together, last date) for a player, if they ever played with you.
    pub fn together(&self, name: &str) -> Option<(u64, &str)> {
        self.together.get(&name.to_lowercase()).map(|(games, last)| (*games, last.as_str()))
    }

    pub fn finish_match(&mut self, seconds: Option<u64>, state: &str) {
        self.checkpoint(true);
        if let Some(id) = self.active.take() {
            let duration = seconds.map_or_else(|| "NULL".to_owned(), |n| n.to_string());
            self.sql(&format!("UPDATE matches SET duration={duration}, state={} WHERE id={id}", literal(state)));
        }
    }

    pub fn auto_banned(&mut self, id: i64, name: &str, reason: &str) {
        self.sql(&format!("INSERT OR REPLACE INTO early_bans SELECT match_id, player, {} FROM roster \
            WHERE match_id={id} AND player={} AND own=0", literal(reason), literal(name)));
    }

    /// The local date changed since `today` was last set (e.g. the bot ran past midnight).
    /// Saves a problem to the Errors table (time, where it happened, what went wrong).
    pub fn record_error(&mut self, source: &str, message: &str) {
        if self.db.is_none() || message.trim().is_empty() {
            return;
        }
        let at = local_stamp(unix_now()).unwrap_or_default();
        let message: String = message.trim().chars().take(1000).collect();
        let sql = format!(
            "INSERT INTO errors(at,source,message) VALUES ({},{},{}); \
             DELETE FROM errors WHERE id <= (SELECT max(id) - {KEEP_ERRORS} FROM errors);",
            literal(&at), literal(source), literal(&message)
        );
        if self.sql(&sql).is_some() {
            self.error_count = self.error_count.saturating_add(1);
            if self.show_errors {
                self.refresh_errors();
            }
        }
    }

    /// Newest 300 errors, and the total kept.
    pub fn refresh_errors(&mut self) {
        if self.db.is_none() {
            return;
        }
        if let Some(rows) = self.sql("SELECT count(*) FROM errors") {
            self.error_count = rows.first().and_then(|r| r.first()).and_then(|n| n.parse().ok()).unwrap_or(0);
        }
        if let Some(rows) = self.sql("SELECT at, source, message FROM errors ORDER BY id DESC LIMIT 300") {
            self.errors = rows
                .into_iter()
                .filter(|r| r.len() == 3)
                .map(|r| ErrorRow { at: r[0].clone(), source: r[1].clone(), message: r[2].clone() })
                .collect();
        }
    }

    pub fn clear_errors(&mut self) {
        if self.sql("DELETE FROM errors").is_some() {
            self.errors.clear();
            self.error_count = 0;
        }
    }

    /// True when this replay was already sent to wc3stats.com.
    pub fn uploaded(&mut self, key: &str) -> bool {
        self.db.is_some()
            && self
                .sql(&format!("SELECT 1 FROM wc3stats_uploads WHERE file={} LIMIT 1", literal(key)))
                .is_some_and(|rows| !rows.is_empty())
    }

    pub fn note_upload(&mut self, key: &str, replay_id: Option<u64>) {
        if self.db.is_none() {
            return;
        }
        let at = local_stamp(unix_now()).unwrap_or_default();
        let id = replay_id.map_or_else(|| "NULL".to_owned(), |id| id.to_string());
        self.sql(&format!(
            "INSERT OR REPLACE INTO wc3stats_uploads VALUES ({},{id},{})",
            literal(key), literal(&at)
        ));
    }

    pub fn day_changed(&self) -> bool {
        self.db.is_some()
            && local_day(unix_now()).is_ok_and(|day| self.today.as_deref() != Some(day.as_str()))
    }

    pub fn refresh_days(&mut self) {
        if self.db.is_none() { return; }
        let today = match local_day(unix_now()) {
            Ok(day) => day,
            Err(error) => { self.error = Some(format!("Resolve today's local date: {error}")); return; }
        };
        let Some(rows) = self.sql(&format!("WITH dates(day) AS (SELECT {} UNION SELECT day FROM daily_usage \
            UNION SELECT substr(started,1,10) FROM matches) SELECT dates.day, coalesce(hosting_seconds,0), coalesce(playing_seconds,0), \
            (SELECT count(*) FROM matches WHERE substr(started,1,10)=dates.day) FROM dates LEFT JOIN daily_usage USING(day) ORDER BY dates.day DESC", literal(&today)))
        else { return; };
        self.today = Some(today);
        self.days = rows.into_iter().map(|r| Day { date: r[0].clone(), hosting: r[1].parse().unwrap_or_default(),
            playing: r[2].parse().unwrap_or_default(), games: r[3].parse().unwrap_or_default() }).collect();
    }

    pub fn refresh_games(&mut self) {
        let needle = literal(self.filter.trim());
        let offset = u64::from(self.page) * 20;
        let Some(rows) = self.sql(&format!("SELECT id,room,map,started,duration,state, \
            (SELECT count(*) FROM matches earlier WHERE substr(earlier.started,1,10)=substr(m.started,1,10) \
                AND (earlier.started < m.started OR (earlier.started = m.started AND earlier.id <= m.id))), \
            coalesce((SELECT note FROM replay_notes n WHERE n.match_id=m.id),'') FROM matches m \
            WHERE {needle}='' OR instr(lower(room),lower({needle}))>0 OR EXISTS (SELECT 1 FROM roster r \
            WHERE r.match_id=m.id AND instr(lower(r.player),lower({needle}))>0) ORDER BY started DESC, id DESC LIMIT 21 OFFSET {offset}"))
        else { return; };
        self.more = rows.len() > 20;
        self.games = rows.into_iter().take(20).filter_map(|r| Some(Game { id: r[0].parse().ok()?, room: r[1].clone(),
            map: r[2].clone(), started: r[3].clone(), duration: r[4].parse().ok(), state: r[5].clone(),
            daily_number: r[6].parse().unwrap_or_default(), replay: r.get(7).cloned().unwrap_or_default() })).collect();
    }

    pub fn refresh_players(&mut self, bans: &BanList) {
        self.players.clear();
        let Some(id) = self.selected else { return; };
        let Some(rows) = self.sql(&format!("SELECT player,own,coalesce(reason,'') FROM roster LEFT JOIN early_bans USING(match_id,player) \
            WHERE match_id={id} ORDER BY own DESC,player")) else { return; };
        self.players = rows.into_iter().map(|r| Player { banned: bans.is_banned(&r[0]), name: r[0].clone(),
            own: r[1] == "1", early_reason: r[2].clone() }).collect();
    }
}
#[cfg(windows)]
mod db {
    use std::{ffi::{CStr, CString, c_char, c_int, c_void}, io, path::Path, ptr};
    use windows_sys::Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    };

    type Callback = unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int;
    type Open = unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
    type Close = unsafe extern "C" fn(*mut c_void) -> c_int;
    type Exec = unsafe extern "C" fn(*mut c_void, *const c_char, Option<Callback>, *mut c_void, *mut *mut c_char) -> c_int;
    type ErrorMessage = unsafe extern "C" fn(*mut c_void) -> *const c_char;
    type BusyTimeout = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

    struct Library(HMODULE);
    impl Library {
        fn load() -> io::Result<Self> {
            let name: Vec<u16> = "winsqlite3.dll".encode_utf16().chain(Some(0)).collect();
            // Do not load a similarly named DLL from the executable directory or PATH.
            let module = unsafe { LoadLibraryExW(name.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            if module.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(module)) }
        }
    }
    impl Drop for Library {
        fn drop(&mut self) { unsafe { FreeLibrary(self.0); } }
    }

    struct Api {
        _library: Library,
        open: Open,
        close: Close,
        exec: Exec,
        error_message: ErrorMessage,
        busy_timeout: BusyTimeout,
    }
    impl Api {
        fn load() -> Result<Self, String> {
            let library = Library::load().map_err(|e| format!("History unavailable: could not load Windows SQLite (winsqlite3.dll): {e}"))?;
            macro_rules! symbol {
                ($name:literal, $signature:ty) => {{
                    let address = unsafe { GetProcAddress(library.0, concat!($name, "\0").as_ptr()) }
                        .ok_or(concat!("History unavailable: Windows SQLite is missing ", $name))?;
                    // Each signature matches the corresponding SQLite C API export.
                    unsafe { std::mem::transmute::<_, $signature>(address) }
                }};
            }
            Ok(Self {
                open: symbol!("sqlite3_open_v2", Open),
                close: symbol!("sqlite3_close", Close),
                exec: symbol!("sqlite3_exec", Exec),
                error_message: symbol!("sqlite3_errmsg", ErrorMessage),
                busy_timeout: symbol!("sqlite3_busy_timeout", BusyTimeout),
                _library: library,
            })
        }
    }

    pub(super) struct Db(*mut c_void, Api);
    impl Drop for Db {
        fn drop(&mut self) {
            // Close the connection before its API table releases the module.
            if !self.0.is_null() { unsafe { (self.1.close)(self.0); } }
        }
    }

    #[cfg(test)]
    pub(super) fn available_for_test() -> bool {
        match Library::load() {
            Ok(_) => true,
            Err(e) if e.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_MOD_NOT_FOUND as i32) => {
                eprintln!("SQLite persistence test not run: system winsqlite3.dll unavailable ({e})");
                false
            }
            Err(e) => panic!("Could not load system SQLite: {e}"),
        }
    }

    unsafe extern "C" fn collect(arg:*mut c_void,n:c_int,values:*mut *mut c_char,_:*mut *mut c_char)->c_int {
        // Both pointers are valid only for this synchronous sqlite3_exec callback.
        let rows = unsafe { &mut *arg.cast::<Vec<Vec<String>>>() };
        let cols = unsafe { std::slice::from_raw_parts(values,n as usize) };
        rows.push(cols.iter().map(|&p| if p.is_null() { String::new() }
            else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }).collect());
        0
    }
    impl Db {
        pub(super) fn open(path:&Path)->Result<Self,String> {
            let path = CString::new(path.to_string_lossy().as_bytes()).map_err(|e|e.to_string())?;
            let mut db = Self(ptr::null_mut(), Api::load()?);
            let code = unsafe { (db.1.open)(path.as_ptr(), &mut db.0, 2 | 4, ptr::null()) };
            db.check(code)?;
            db.check(unsafe { (db.1.busy_timeout)(db.0, 75) })?;
            db.exec("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;")?;
            Ok(db)
        }
        fn check(&self,code:c_int)->Result<(),String> {
            if code == 0 { return Ok(()); }
            if self.0.is_null() { return Err(format!("SQLite error {code}")); }
            Err(unsafe { CStr::from_ptr((self.1.error_message)(self.0)) }.to_string_lossy().into_owned())
        }
        pub(super) fn exec(&self,sql:&str)->Result<Vec<Vec<String>>,String> {
            let sql = CString::new(sql).map_err(|e|e.to_string())?;
            let mut rows = Vec::<Vec<String>>::new();
            self.check(unsafe { (self.1.exec)(self.0,sql.as_ptr(),Some(collect),
                (&mut rows as *mut Vec<Vec<String>>).cast(),ptr::null_mut()) })?;
            Ok(rows)
        }
    }
}
#[cfg(not(windows))]
mod db {
    pub(super) struct Db;
    impl Db {
        pub(super) fn open(_: &std::path::Path)->Result<Self,String> { Err("History requires Windows".into()) }
        pub(super) fn exec(&self,_:&str)->Result<Vec<Vec<String>>,String> { unreachable!() }
    }
}

#[cfg(all(test, windows))]
#[test]
fn history_persists_roster_and_reason_after_reopen() {
    if !db::available_for_test() { return; }
    let dir = tempfile::tempdir().unwrap();
    let mut h = History::open(dir.path());
    assert!(h.db.is_some(), "{}", h.error.as_deref().unwrap_or("History database did not open."));
    h.started_hosting();
    h.game_started("Host's #1", "Direct Strike", &["Guest#42".into()], Some("Me#1"));
    let id = h.active_match().unwrap_or_else(|| {
        panic!("{}", h.error.as_deref().unwrap_or("History did not record an active match."))
    });
    h.finish_match(Some(200), "Finished");
    h.auto_banned(id, "guest#42", "Left the game early (3:12)");
    assert!(h.error.is_none(), "Finish match or save early-ban reason: {:?}", h.error);
    drop(h);
    let mut h = History::open(dir.path());
    assert!(h.db.is_some(), "Reopen: {}", h.error.as_deref().unwrap_or("History database did not open."));
    h.filter = "GUEST#42".into();
    h.refresh_games();
    assert!(h.error.is_none(), "Read match history: {:?}", h.error);
    assert_eq!(h.games.len(), 1);
    assert_eq!(h.games[0].room, "Host's #1");
    assert_eq!(h.games[0].started.len(), 19);
    let match_day = h.games[0].started[..10].to_owned();
    h.refresh_days();
    assert!(h.days.iter().any(|d| d.date == match_day && d.games == 1));
    h.selected = Some(id);
    let bans = dir.path().join("bans.json");
    h.refresh_players(&BanList::open(Some(&bans)));
    assert!(h.error.is_none(), "Read match roster: {:?}", h.error);
    assert_eq!(h.players.len(), 2);
    assert!(h.players[0].own);
    h.refresh_together();
    assert_eq!(h.together("GUEST#42").map(|(n, _)| n), Some(1));
    h.note_replay(Some(id), &["C:/R/LastReplay.w3g|100|5".to_owned()], "Replay read · 3:12");
    assert!(h.read_replays(None).contains("C:/R/LastReplay.w3g|100|5"));
    assert!(h.read_replays(Some(id)).is_empty(), "the same match may read it again");
    h.refresh_games();
    assert!(h.games.iter().any(|g| g.replay == "Replay read · 3:12"));
    h.record_levels(&[("Guest#42".into(), 30, 110_300)], None);
    h.record_levels(&[("guest#42".into(), 31, 120_000)], None);
    // An older replay (imported later) does not replace a newer level.
    h.record_levels(&[("guest#42".into(), 20, 50_000)], Some("2000-01-01 00:00:00"));
    assert_eq!(h.ds_level("GUEST#42"), Some(31), "newest level wins, any case");
    assert!(h.together("Me#1").is_none(), "the host is not counted as a guest");
    assert_eq!(h.players[1].early_reason, "Left the game early (3:12)");
}

#[cfg(all(test, windows))]
#[test]
fn usage_counts_both_sides_of_local_midnight() {
    let query = usage_query(98, 103, true, |tick| {
        Ok(if tick < 100 { "2026-11-28" } else { "2026-11-29" }.into())
    }).unwrap().unwrap();
    assert!(query.contains(&format!("({},2,2)", literal("2026-11-28"))));
    assert!(query.contains(&format!("({},3,3)", literal("2026-11-29"))));
}

#[cfg(all(test, windows))]
#[test]
fn importing_replays_adds_attaches_and_never_duplicates() {
    if !db::available_for_test() { return; }
    let dir = tempfile::tempdir().unwrap();
    let mut h = History::open(dir.path());
    assert!(h.db.is_some(), "{}", h.error.as_deref().unwrap_or("History database did not open."));
    // A match recorded live whose replay could not be read.
    h.started_hosting();
    h.game_started("Mix Mode DS #68", "Direct Strike", &["Raba#11610".into()], Some("Me#1"));
    let live = h.active_match().expect("live match");
    h.finish_match(None, "Finished");
    let now = unix_now();
    let import = |room: &str, started: u64, files: &[&str]| ReplayImport {
        room: room.into(),
        map: "Direct Strike 6.5.13f".into(),
        started_epoch: started,
        length_ms: 2_258_000,
        players: vec!["Me#1".into(), "Raba#11610".into()],
        own: vec!["Me#1".into()],
        files: files.iter().map(|f| (*f).to_owned()).collect(),
        note: "Imported replay · 37:38".into(),
    };
    // Same room, started 2 minutes off: attached to the live match, not added.
    assert_eq!(h.import_replay(&import("Mix Mode DS #68", now - 120, &["a|1|2", "sha256:aa"])), ImportOutcome::Attached(live));
    // The same replay again, or a renamed copy (same contents): duplicate.
    assert_eq!(h.import_replay(&import("Mix Mode DS #68", now - 120, &["a|1|2", "sha256:aa"])), ImportOutcome::Duplicate);
    assert_eq!(h.import_replay(&import("Mix Mode DS #68", now - 120, &["copy|9|2", "sha256:aa"])), ImportOutcome::Duplicate);
    // A different replay of a match that already has one: duplicate, never a second match.
    assert_eq!(h.import_replay(&import("Mix Mode DS #68", now - 60, &["b|1|2", "sha256:bb"])), ImportOutcome::Duplicate);
    // A match the bot never recorded: added once.
    assert_eq!(h.import_replay(&import("Mix Mode DS #61", now - 86_400, &["c|1|2", "sha256:cc"])), ImportOutcome::Added);
    assert_eq!(h.import_replay(&import("Mix Mode DS #61", now - 86_400, &["c2|1|2", "sha256:cc"])), ImportOutcome::Duplicate);
    h.filter.clear();
    h.refresh_games();
    assert_eq!(h.games.len(), 2, "one live + one imported");
    let added = h.games.iter().find(|g| g.room == "Mix Mode DS #61").unwrap();
    assert_eq!(added.state, "Imported");
    assert_eq!(added.duration, Some(2258));
    h.refresh_together();
    assert_eq!(h.together("raba#11610").map(|(n, _)| n), Some(2));
    assert_eq!(h.own_names(), vec!["Me#1".to_owned()]);
}

#[cfg(test)]
#[test]
fn stamps_compare_across_days() {
    let a = stamp_seconds("2026-12-01 23:55:00").unwrap();
    let b = stamp_seconds("2026-12-02 00:05:00").unwrap();
    assert_eq!(b - a, 600);
    assert_eq!(stamp_seconds("2024-03-01 00:00:00").unwrap() - stamp_seconds("2024-02-28 00:00:00").unwrap(), 2 * 86_400);
    assert!(stamp_seconds("bad").is_none());
}

#[test]
fn matches_without_a_replay_are_pending_until_one_is_attached() {
    if !db::available_for_test() { return; }
    let dir = tempfile::tempdir().unwrap();
    let mut h = History::open(dir.path());
    assert!(h.db.is_some(), "{}", h.error.as_deref().unwrap_or("History database did not open."));
    h.started_hosting();
    h.game_started("DS #1", "Direct Strike", &["Guest#42".into()], Some("Me#1"));
    let first = h.active_match().unwrap();
    assert!(h.pending_replays(3).is_empty(), "the match being played is not pending");
    h.finish_match(Some(600), "Finished");
    h.game_started("DS #2", "Direct Strike", &["Guest#43".into()], Some("Me#1"));
    let second = h.active_match().unwrap();
    h.finish_match(Some(600), "Finished");
    h.note_replay(Some(second), &[], "Replay ignored");
    let pending = h.pending_replays(3);
    assert_eq!(pending.iter().map(|p| p.id).collect::<Vec<_>>(), [first], "ignored matches are left alone");
    assert_eq!(pending[0].room, "DS #1");
    assert!(pending[0].started.abs_diff(unix_now()) < 120, "start time is converted back to UTC");
    h.note_replay(Some(first), &["C:/R/LastReplay.w3g|100|5".into()], "Replay read later");
    assert!(h.pending_replays(3).is_empty());
}

#[test]
fn errors_and_uploads_are_kept_and_cleared() {
    if !db::available_for_test() { return; }
    let dir = tempfile::tempdir().unwrap();
    let mut h = History::open(dir.path());
    assert!(h.db.is_some(), "{}", h.error.as_deref().unwrap_or("History database did not open."));
    h.record_error("Replay", "the file could not be read ('quoted' \"text\")");
    h.record_error("wc3stats upload", "wc3stats refused the replay (HTTP 400)");
    h.record_error("Join", "   ");
    assert!(h.error.is_none(), "{:?}", h.error);
    drop(h);
    let mut h = History::open(dir.path());
    h.refresh_errors();
    assert_eq!(h.error_count, 2);
    assert_eq!(h.errors[0].source, "wc3stats upload", "newest first");
    assert!(h.errors[1].message.contains("'quoted' \"text\""));
    h.clear_errors();
    h.refresh_errors();
    assert_eq!((h.error_count, h.errors.len()), (0, 0));
    assert!(!h.uploaded("sha256:ab"));
    h.note_upload("sha256:ab", Some(91584));
    assert!(h.uploaded("sha256:ab"));
}
