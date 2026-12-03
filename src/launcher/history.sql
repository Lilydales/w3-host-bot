PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 150;

CREATE TABLE IF NOT EXISTS matches (
    id INTEGER PRIMARY KEY,
    room TEXT NOT NULL,
    map TEXT NOT NULL,
    started TEXT NOT NULL,
    duration INTEGER,
    state TEXT NOT NULL DEFAULT 'In progress'
);
CREATE INDEX IF NOT EXISTS matches_by_day ON matches(substr(started, 1, 10));
CREATE TABLE IF NOT EXISTS roster (
    match_id INTEGER NOT NULL REFERENCES matches(id),
    player TEXT NOT NULL COLLATE NOCASE,
    own INTEGER NOT NULL,
    PRIMARY KEY (match_id, player)
);
CREATE TABLE IF NOT EXISTS early_bans (
    match_id INTEGER NOT NULL,
    player TEXT NOT NULL COLLATE NOCASE,
    reason TEXT NOT NULL,
    PRIMARY KEY (match_id, player),
    FOREIGN KEY (match_id, player) REFERENCES roster(match_id, player)
);
CREATE TABLE IF NOT EXISTS daily_usage (
    day TEXT PRIMARY KEY,
    hosting_seconds INTEGER NOT NULL,
    playing_seconds INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS ds_levels (
    player TEXT PRIMARY KEY COLLATE NOCASE,
    level INTEGER NOT NULL,
    xp INTEGER NOT NULL,
    seen TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS replay_files (
    file TEXT PRIMARY KEY,
    match_id INTEGER
);
CREATE TABLE IF NOT EXISTS replay_notes (
    match_id INTEGER PRIMARY KEY,
    note TEXT NOT NULL
);
-- Problems worth keeping (replay not read, upload refused, join failed …), newest last.
CREATE TABLE IF NOT EXISTS errors (
    id INTEGER PRIMARY KEY,
    at TEXT NOT NULL,
    source TEXT NOT NULL,
    message TEXT NOT NULL
);
-- Replays sent to wc3stats.com (by replay key), so one is never sent twice.
CREATE TABLE IF NOT EXISTS wc3stats_uploads (
    file TEXT PRIMARY KEY,
    replay_id INTEGER,
    at TEXT NOT NULL
);
