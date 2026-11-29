-- Calendar dates are resolved by the launcher before this atomic upsert.
INSERT INTO daily_usage (day, hosting_seconds, playing_seconds)
VALUES {values}
ON CONFLICT(day) DO UPDATE SET
    hosting_seconds = hosting_seconds + excluded.hosting_seconds,
    playing_seconds = playing_seconds + excluded.playing_seconds;
