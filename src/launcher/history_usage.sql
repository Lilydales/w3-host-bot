-- Checkpoints are short. Allocate elapsed seconds by their local calendar date,
-- including a checkpoint that straddles midnight or a daylight-saving transition.
WITH RECURSIVE ticks(t) AS (
    SELECT {start} WHERE {start} < {end}
    UNION ALL SELECT t + 1 FROM ticks WHERE t + 1 < {end}
)
INSERT INTO daily_usage (day, hosting_seconds, playing_seconds)
SELECT date(t, 'unixepoch', 'localtime'), count(*), count(*) * {playing}
FROM ticks GROUP BY 1
ON CONFLICT(day) DO UPDATE SET
    hosting_seconds = hosting_seconds + excluded.hosting_seconds,
    playing_seconds = playing_seconds + excluded.playing_seconds;
