//! Local match and play history. The SQLite connection is owned by the UI thread.
use std::{fmt::Write, path::Path, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use ghost_reforged::bans::BanList;

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Resolve the local calendar time in Windows, not in the SQLite DLL.
#[cfg(windows)]
fn local_stamp(epoch: u64) -> Result<String, String> {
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
fn local_stamp(_: u64) -> Result<String, String> {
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
pub(super) struct Day {
    pub date: String,
    pub hosting: u64,
    pub playing: u64,
    pub games: u64,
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
    checkpoint: Option<Instant>,
    /// Games each player started with you under this bot: lower-case name →
    /// (games, local date of the most recent one). Only this bot's own history.
    together: std::collections::HashMap<String, (u64, String)>,
    /// Direct Strike level from each player's latest replay save: lower-case name → level.
    levels: std::collections::HashMap<String, u32>,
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
    pub fn note_replay(&mut self, match_id: Option<i64>, file: Option<&str>, note: &str) {
        if self.db.is_none() {
            return;
        }
        let id = match_id.map_or_else(|| "NULL".to_owned(), |id| id.to_string());
        let mut sql = String::new();
        if let Some(file) = file {
            let _ = write!(sql, "INSERT OR REPLACE INTO replay_files VALUES ({},{id});", literal(file));
        }
        if let Some(match_id) = match_id {
            let _ = write!(sql, "INSERT OR REPLACE INTO replay_notes VALUES ({match_id},{});", literal(note));
        }
        if !sql.is_empty() {
            self.sql(&sql);
        }
    }

    /// Saves Direct Strike levels read from a replay (newest wins).
    pub fn record_levels(&mut self, levels: &[(String, u32, u64)]) {
        if self.db.is_none() || levels.is_empty() {
            return;
        }
        let seen = local_stamp(unix_now()).unwrap_or_default();
        let mut sql = "BEGIN;".to_owned();
        for (name, level, xp) in levels {
            let _ = write!(
                sql,
                "INSERT INTO ds_levels VALUES ({},{level},{xp},{}) ON CONFLICT(player) DO UPDATE \
                 SET level=excluded.level, xp=excluded.xp, seen=excluded.seen;",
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
            (SELECT count(*) FROM matches earlier WHERE earlier.id <= m.id \
                AND substr(earlier.started,1,10)=substr(m.started,1,10)), \
            coalesce((SELECT note FROM replay_notes n WHERE n.match_id=m.id),'') FROM matches m \
            WHERE {needle}='' OR instr(lower(room),lower({needle}))>0 OR EXISTS (SELECT 1 FROM roster r \
            WHERE r.match_id=m.id AND instr(lower(r.player),lower({needle}))>0) ORDER BY id DESC LIMIT 21 OFFSET {offset}"))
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
    h.note_replay(Some(id), Some("C:/R/LastReplay.w3g|100|5"), "Replay read · 3:12");
    assert!(h.read_replays(None).contains("C:/R/LastReplay.w3g|100|5"));
    assert!(h.read_replays(Some(id)).is_empty(), "the same match may read it again");
    h.refresh_games();
    assert!(h.games.iter().any(|g| g.replay == "Replay read · 3:12"));
    h.record_levels(&[("Guest#42".into(), 30, 110_300)]);
    h.record_levels(&[("guest#42".into(), 31, 120_000)]);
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
