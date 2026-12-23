# Changelog

Versioning (semver, `MAJOR.MINOR.PATCH`): every change set bumps the version.
- PATCH (0.5.0 → 0.5.1): fixes, CI/docs-only tweaks.
- MINOR (0.5.x → 0.6.0): new features or settings.
- MAJOR: breaking changes (config/ban file formats). Stays 0 until a stable 1.0.
Bump it in 4 places: `Cargo.toml`, `Cargo.lock` (package `ghost-reforged`),
`packaging/windows/setup/Cargo.toml`, `packaging/windows/setup/Cargo.lock`.

## 0.63.0 - 2026-12-23

### Added
- **Idle Warcraft III is closed after joining a room.** After a joined match the game could be left running at the menu or stuck on its (hidden) results screen. When you are not hosting, nothing is being joined, and the game has been at the menu or the results screen for 45 s, a small popup in the lower right counts down 30 s (with the new `idle_exit.wav` cue, played again for the last 10 s, and a tray notice when the launcher is in the tray) and then closes Warcraft III. **Keep open** cancels it until the game is used again; **Close now** closes it at once. Never while hosting, joining (including auto-join), in a lobby or in a match, or with several Warcraft III clients. Before closing it checks once more that the game is still idle. Options → Hosting: "Close Warcraft III when it is idle after joining a room" (on by default, saved per profile). Recent activity says what happened.
- The launcher now keeps watching the game after a joined match even with "W3 in background" off, so it can tell the game is idle (it stops when Warcraft III is closed).

### Fixed
- **Hidden results screen that stayed open.** "W3 in background" closed the results screen of a joined match once; if the game ignored it, the game stayed on the results screen hidden. It now asks again every 5 s, up to 5 times in total (Recent activity: "Results screen still open · closing it again (2/5)").

## 0.62.3 - 2026-12-15

### Fixed
- **W3 in background: the game sometimes never came back.** The launcher preview could catch Warcraft III in the moment it was being shown again (Windows shows it asynchronously), treat it as a background window and hide it again afterwards. Nothing owned the window any more, so switching the option on and off could not bring it back and the bot had to be restarted. The preview now only renders a hidden window while the background guard is holding it, and always puts the window back at its own position.
- When the game should be visible, the bot now checks every 2 s (and once more shortly after the join watcher or hosting lets go of the game) that the window is really shown, enabled and not left transparent, click-through or unable to take focus, and repairs it.
- **Typing did not work after the game came back** until Alt+Tab. Bringing the game forward now waits until the window can take input, then also gives it keyboard focus, not only the foreground.

## 0.62.2 - 2026-12-13

### Fixed
- DS lookup: players with a ds-report profile but no games on the configured patch (`filteredTotal` null/empty) were logged as "failed · HTTP 200, unreadable answer". They now read as 0 matches, so the badge and the match filter work. Numbers sent as `95.0` or `"95"` are also accepted.
- When a reply still can't be read, the Activity line now shows what `level` and `filteredTotal` actually were instead of the first 90 characters of the reply.

## 0.62.1 - 2026-12-10

### Fixed
- Build: the new search test sat in `detail_tests` in `hosting/game_list.rs`, where the `game()` test helper is not visible (E0425). It is moved into `tests` next to the other keyword tests.

## 0.62.0 - 2026-12-10

### Added
- **Search box on the Game list.** Narrows the room list as you type (room name, map or host; `host:`, `room:`, `map:` work too; comma = any of). Any part of a word matches, so `d`, `di`, `dir` already narrow the list. Works together with Show all: it searches your map's rooms, or every room when Show all is on. × clears it. Kept only while the launcher runs. Alerts and auto-join never read it.
- **Use as keywords** (next to the search box): copies the search into the alert keywords, which auto-join uses. The old keywords are written to Recent activity so they can be put back.
- **Auto-join target marker.** While auto-join is on, the room it will join next is marked "▸ Auto-join will join this room next", and the auto-join line names it (also when the search or map filter hides it).

### Changed
- **Auto-join is harder to trigger by accident:**
  - It always starts **off** when the launcher starts, even if it was on when the launcher closed. Keywords and Room alerts are still restored.
  - It turns itself off after **30 minutes** without joining a room (it already turned off after a join, when hosting starts, and after a permanent failure).
  - It cannot be turned on with no keywords.
  - When the keywords change while it is on, it waits until they have not changed for 3 s, so a half-typed keyword never picks a room.
  - The auto-join line shows the keywords it uses, when they were set (e.g. "set 3 days ago"), the minutes left and the room it will join next. Turning it on writes the same to Recent activity.
- `room_alerts.json` gains `keywords_set` (when the keywords last changed). Older files load as before; the age is shown once the keywords are changed.

## 0.61.0 - 2026-12-08

### Added
- **W3 in background** (on by default; Options → Hosting and a switch at the top of the Hosting page). In Play as host and while joining, Warcraft III stays hidden and muted until a match starts loading, is shown and brought to the front for the match, and is hidden again when the match ends. Joined matches have their results screen closed automatically so the game returns to the menu. Turning the switch off shows the game at once, no restart needed. The observer bot keeps the game hidden as before.
- **Joined lobby on the Hosting page.** After joining a room the Lobby tab shows its roster (slots, observers, you, games played together) and the status bar names the room. Kick, ban and slot controls stay host-only.
- **Chat in joined lobbies.** Lobby chat of a joined room appears in the Chat tab (its own section) and the message box sends to that lobby.

### Changed
- **Join from another lobby.** While in someone else's lobby, Join (shown as "Leave & join") leaves it first and then joins the new room. Joining the room you are already in is refused; your own hosted lobby is never left this way.
- **Host from a joined lobby.** Clicking Host while in a joined lobby leaves it first, then starts hosting once Warcraft III is back at the menu. If the game does not leave within 20 s, the status bar says so.

## 0.60.0 - 2026-12-07

### Added
- **Chat grouped by lobby.** Each lobby gets its own section titled with the lobby name, start time and number of messages. The current lobby is open; when a new lobby is created the earlier ones fold to their title (click to open or fold). A lobby nobody chatted in is replaced by the next one.
- **Bot messages shown short.** Welcome messages, kick and ban notices and command replies the bot sends appear as a grey italic label ("Welcome message", "Kick notice", "Ban notice", "Bot reply"). Hover to read the text, or click to open it for 8 seconds. What players and you type is shown in full as before. The Chat counter only counts what other players say.
- **Earlier matches on the Last game tab.** The latest match can be folded like a chat section. Matches played earlier today are listed under "Earlier today", folded to lobby name, start time and length; open one to see its players (with Ban) and who left early from its replay.

### Changed
- Chat is no longer cleared when hosting starts. Chat and earlier matches are kept in memory only: they start empty when the launcher starts and lobbies from an earlier day are dropped (a lobby or match still running past midnight is kept until it ends).

## 0.59.0 - 2026-12-07

### Added
- Hosting puts Last game and Recent kicks in a separate tab so they no longer shrink Chat or Activity. New replay-based ban reviews and auto-bans select Last game and mark it until clicked. Routine match endings and kicks do not switch tabs or show an alert.

## 0.58.2 - 2026-12-06

### Fixed
- **Warcraft III stuck at its own login screen.** When hosting waits for Battle.net sign-in and it does not complete, the bot now closes Warcraft III once and starts it again through Battle.net, so Battle.net signs it in, instead of retrying against the login screen and leaving you to sign in there. It only does this while waiting for sign-in (never with a lobby open or a match running), and only once per sign-in problem. If the fresh launch is still not signed in, the normal retries continue and the status says "Warcraft III is still waiting for Battle.net sign-in. Sign in and hosting will continue." Reaching a lobby clears the count, so a later sign-in problem can be restarted again. Recent activity notes the restart.

## 0.58.1 - 2026-12-06

### Fixed
- Show game-list roster teams side by side, including one-player teams. Keep Join above the roster.

## 0.58.0 - 2026-12-05

### Added
- Game list sort controls: Map first (the existing order), Room name A–Z, and Most players. Sorting changes display order only.

### Fixed
- Move Welcome and the host/observer label to the lobby header instead of the footer.
- When hosting is stopped, last-game player rows use saved Direct Strike levels where available and no longer show an indefinite Checking level status.

## 0.57.6 - 2026-12-05

### Fixed
- Move Exit W3 and the stop-hosting controls to the top of the Hosting page, away from Welcome and the bottom of the lobby preview. Stop hosting after this match uses a larger switch and appears only while available for player hosting. Existing actions and exit confirmation are unchanged.

## 0.57.5 - 2026-12-05

### Fixed
- Auto-join turns off after a successful join so leaving a lobby does not start another automatic attempt. The joiner keeps watching the current lobby while auto-join is off.
- Manual Join refreshes the public list and checks the selected room ID and capacity. If the native list cannot find that room, refresh again and distinguish a missing or full room from a room still listed by wc3stats.
- Game list roster details show two slots per row within each team.

## 0.57.4 - 2026-12-05

### Fixed
- Join leaves the download state when Warcraft III closes the download dialog. If no lobby or failure arrives within 10 seconds, the attempt clears so another room can be selected. A silent download also clears after 45 seconds without download events. Existing lobby and failure handling remains active after the download dialog closes.

## 0.57.3 - 2026-12-04

### Fixed
- Join uses the same native listing setup as Host. After Battle.net is ready, Join requests a fresh list and waits for the selected room before sending the join command.
- If the room does not appear, Join times out with a Custom Games fallback instead of sending a premature request. Host and screen navigation are unchanged.

## 0.57.2 - 2026-12-04

### Fixed
- Join keeps checking Warcraft III's native game list while waiting for Battle.net. A verified online listing can complete initialization even when the provider callback is missing. A password request is reported as a client response, not proof the room is locked.
- Game list now sits beside Lobby on the Hosting page and uses the full right panel. Room rows stack host and age beneath the title instead of reserving two fixed-width columns.

## 0.57.1 - 2026-12-04

### Fixed
- Test build: a 0.57.0 recovery test expected map index 0 for a lobby that was still on the second map (index 1). The code was right; only the test's expectation was wrong.

## 0.57.0 - 2026-12-04

### Added
- **Counter digits** (Hosting page, under Game name, per profile, default **2**): how many digits `{n}` reserves in the 31-character game name, 1 to 10. After the largest number (99 for 2 digits) the counter starts again at 1. Before, `{n}` always reserved 10 digits.
- **Characters left** under Game name: 31 minus the name with `{n}` at its reserved width, colour codes included. It goes negative (red) when the name is too long, and such a name is not saved.
- **Name colours** (Game name → **Colours ▾**): split the name into parts and give each part its own colour (12 player colours, none, or a hex code); put `{n}` in any part. A live preview shows the result. The name is stored with Warcraft III colour codes (`|cffRRGGBB…|r`, a colour at the end is left open to save 2 characters), so it can also be typed by hand.
- The bot recognises its own lobby even if the game reports the name without its colour codes. Names are shown without codes in the status bar, lobby panel and History.

### Changed
- Existing profiles get 2 digits; a counter already past 99 starts again at 1.

### Not verified yet
- Whether the custom game list shows colours in game names.

## 0.56.0 - 2026-12-04

### Added
- **Replay catch-up**: a match's replay is no longer lost when the bot is stopped, updated or closed before reading it (or when every read failed). When the bot opens, 30 s after hosting stops and then every 10 minutes (up to 3 times per match per session), it looks for the replay of every match from the last 3 days that History recorded live but that has no replay yet.
  - It looks in your chosen replay folder and every standard Warcraft III replay folder, with subfolders such as `Autosaved`, but only reads files saved within 8 hours after such a match started, so a large folder is not read each time.
  - A replay is used only when you hosted it and its room name and start time (within 15 minutes) match the waiting match. It is then handled like a live read: early-leaver rule, Direct Strike levels, wc3stats upload (if on). The match notes "Replay read later · …", and Recent activity shows it highlighted.
  - It never adds new matches (that stays with Import replays…), never touches a match marked "Replay ignored", and never reads a replay twice.

### Note
- Any `.w3g` in the replay folders counts, not only `LastReplay.w3g`: the dated copy Warcraft III keeps of each game is found by its save time, so an earlier match is still caught up after `LastReplay.w3g` was overwritten. Two copies of the same game are read once. Only a game with no copy left at all cannot be recovered.

## 0.55.1 - 2026-12-04

### Fixed
- wc3stats upload now sends exactly what wc3stats' own Auto Uploader 1.6.3 sends: form field `replay` (0.55.0 guessed `file`), to `https://api.wc3stats.com/upload?auto=true`, and treats the answer as successful only when its JSON `code` is 200.
- Uploads run one at a time in a queue (like their uploader), never in parallel.

## 0.55.0 - 2026-12-04

### Added
- **Upload replays to wc3stats.com** (Options → App, **on** by default): after the bot reads the replay of a match you hosted, it is sent once to `https://api.wc3stats.com/upload`. wc3stats adds the game, its players, stats and chat log to its public site (game page, map leaderboard, player profiles). Each replay is sent only once (remembered by its contents in the new `wc3stats_uploads` table), "Read again" does not send it twice, and imported replays are not sent. The result is shown in Recent activity ("wc3stats · LastReplay.w3g uploaded · replay #91584").
- **Errors list** (History → **Errors (n)**): problems are now kept in the History database (new `errors` table: time, source, message; newest 2000 kept) and listed newest first, with **Clear errors**. Recorded so far: replay not read (final attempt), wc3stats upload refused or unreachable, join failed, game list unreachable, early-leaver ban not saved, hosting stopped with an error.

## 0.54.2 - 2026-12-04

### Fixed
- Tests did not compile since 0.54.0: two `AlertSettings` in the Game list tests lacked the new `auto_join` field.
- Two "never used" warnings: `Flow::joining` and `Welcome::render` are only used by tests, so they are now test-only.

## 0.54.1 - 2026-12-04

### Changed
- Room details follow the documented wc3stats format (`https://wc3stats.com/assets/docs/api.txt`): when wc3stats has read a room's roster, each slot shows its number, player colour, BattleTag and race, grouped by team name (observers separately); empty slots show Open / Closed and computers "Computer (hard)". "Roster seen …" says when it was read.
- The current slot count and server from the details (`numPlayers`, `numSlots`, `region`) are shown as "Now: 9 of 11 taken · USW".
- Rooms without a roster (most of them: `rosterObservedAt` is null) no longer show a "does not list the players" line.

## 0.54.0 - 2026-12-04

### Added
- **Join a room** from the Game list: open a room and click **Join**. Warcraft III joins it by its room name (the game's own `JoinGameByGameName`, like typing the name in its join box). If Warcraft III is not running it is started through Battle.net first, like hosting, and left visible; once in the lobby the game is brought to the front.
- **Auto-join** (Game list tab, next to Room alerts): uses the same keywords and joins the fullest matching room that still has a free slot (ties: the newest). Rooms already tried are not picked again this session, and your own room is skipped.
  - Only while you are **not** in a lobby or a match: the bot watches the game and waits; after you leave it may join another matching room.
  - The list is checked every 15 s while auto-join is on, also with the window in the tray and with Warcraft III closed.
  - Switched off (and locked) while hosting; clicking Host turns it off. A problem that retrying cannot fix (signed out of Battle.net, unverified game build, two clients running) turns it off with the reason in Recent activity.
- A join is only sent once the game has shown it is at a menu and online on Battle.net, and never from a lobby or match. The game's answers are reported: room not found, could not join (full/started), password needed, map download (waits up to 5 min) or no answer.
- **Keyword prefixes** for alerts and auto-join: `host:MaulBot`, `room:fast`, `map:direct strike` look only in that field; plain keywords still match room name, map or host.

### Not verified yet
- The join payload (`gameName`, `gamePass`) comes from the game's own key table next to `JoinGameByGameName`; it has not been tried on a live client. If joining fails, the reason shown in Recent activity tells what the game answered.

## 0.53.0 - 2026-12-04

### Added
- **Room details from wc3stats** (`GET https://api.wc3stats.com/gamelist/{id}`), loaded only when you click a room (fetched again if reopened after 30 s): host BattleTag and clan, map version, folder (e.g. `Maps/Download/ANDRPG`) and checksum, created / last seen time, and the map picture when wc3stats has one. If wc3stats lists the room's players or forces, they are shown by team; otherwise the panel says the players are not listed. A room that closed shows "This room is no longer listed."

## 0.52.0 - 2026-12-04

### Added
- **Richer Game list rows**, like wc3stats.com: map icon, slots "1 / 16" with a fill bar, room name (gold for your map, alert matches and your own room) with the map underneath, host, and when it was created ("a few seconds ago", "8 min ago").
- **Click a room for details**: full map name, room name, slots taken/open, host, server, official tag and created time. If wc3stats has a map picture for the room it is shown (https only, checked as PNG/JPEG, max 2 MB); otherwise the map icon. Player names are not in the public list, so they are not shown.
- The map icon is downloaded once from `wc3stats.com/assets/icons/map.png` into `%LOCALAPPDATA%\GHostReforged\cache`, checked before use and re-downloaded if the file is damaged. Without it (offline) the rows still work, just without the icon.

## 0.51.0 - 2026-12-04

### Changed
- **Game list now comes from wc3stats.com** (`https://api.wc3stats.com/gamelist`) instead of asking Warcraft III, which did not answer. It works without Warcraft III running and without hosting. Each room shows players/slots, map, host, region and how long it has been open. Fetched every 20 s while the tab is open; after an error, at most once a minute, and the last list stays visible.

### Added
- **Room alerts** (Game list tab): turn on **Room alerts** and type keywords, comma separated (e.g. `ds, direct strike, legion`). When a **new** room matches its name, map or host, you get a Windows notification (click it to open the bot), the new `room_alert.wav` sound and a highlighted line in Recent activity.
  - No spam: the first list (after starting the bot or turning alerts on) is only remembered, rooms are announced once, rooms open more than 10 minutes are never announced (e.g. after the PC wakes), and your own room is skipped. At most 3 notifications per check, then one "more new rooms" summary.
  - Short keywords (up to 3 letters, like `ds`) match whole words only, so `ds` does not match "Kids TD"; longer ones match anywhere, ignoring spaces ("direct strike" matches "DirectStrike_v7").
  - Checks every 30 s in the background while alerts are on, also with the window in the tray. Saved in `room_alerts.json` (for all profiles).

### Fixed
- "Today: … games · … in game" on the Hosting page now switches to the new day at midnight. Before, it kept showing the previous day until a hosting checkpoint, and never while not hosting.

### Removed
- The 0.50.0 request for the game list through Warcraft III (and its "Game list · fields" log line).

## 0.50.0 - 2026-12-03

### Added
- **Game list tab** (Hosting page, next to Recent activity and Lobby chat): asks Warcraft III for its custom game list (`GetGameList`, the same request the bot already uses to check Battle.net) and shows it.
  - Header: rooms for your selected map and their players, e.g. "Direct Strike: 3 rooms · 9 players · 41 listed". Matching ignores the version: a room counts if its map or room name has the map's words ("Direct Strike 6.6", "DirectStrike_v7", "DIRECT STRIKE #12") or the initials as a word ("ds mixx", "[DS] 3v3").
  - **Show all** lists every game, matching rooms first in gold. Your own lobby is marked "(yours)".
  - Refreshes every 20 s while the tab is open, and with **Refresh**. Only while hosting, with your lobby open or between games, never during a match.
  - Room name, map and host are read from several likely field names; the first list received logs its real field names in Recent activity ("Game list · N games · fields: …").
- **List refresh** (Options → Hosting, per profile, `0` = off, else 30–3600 s): the close/open-slot trick, done automatically so a quiet lobby is listed again.
  - Only in public lobbies, after nobody has joined or left for the whole interval, and with no kick, slot edit or start in progress.
  - Only an empty, open player slot is used, never a player, computer, observer or your own slot, and only when at least two player slots are open (the lobby never looks full and nothing auto-starts because of it). The highest-numbered open slot is used, away from where joiners land.
  - A fresh roster is fetched before closing. The slot is reopened as soon as the game confirms it closed; the open is retried, and a slot left closed by a countdown or reconnect is reopened when the lobby is back. The first refresh per lobby and any problem are noted in Recent activity.

## 0.49.0 - 2026-12-03

### Added
- **Map preview shows the start locations**, like the game's own lobby: when a map has no custom `war3mapPreview.tga`, the minimap is enlarged and the icons from `war3map.mmp` are drawn on it — each start location as a dot in its player colour, gold mines in gold, neutral buildings in white. For Direct Strike this shows the two teams' spawns on the left and right. A custom preview is still shown as the map maker drew it; a map without `war3map.mmp` shows the plain minimap.

## 0.48.0 - 2026-12-03

### Added
- **Map preview in the Lobby panel.** The picture stored in the selected map (`war3mapPreview.tga`, else the minimap `war3mapMap.dds` / `.blp` / `.tga`) is shown under the players, with the map's file name. Read once per selected map on a background thread; the map is never changed. If the map has no picture, or it is in an unsupported format, a short note is shown instead.
- Small lobbies (up to 12 slots, e.g. Direct Strike's 6) no longer leave the bottom half empty: the player list takes only the height it needs and the preview fills the rest. Bigger lobbies keep the full height for the list. The Current game panel works the same way during a match.
- `w3c_patch::read_member`: reads one file from a map archive (zlib sectors, single-unit or uncompressed; encrypted files are refused).

### Changed
- README rewritten for the current version (install and updates, features, chat commands, where files are saved, how the bot works, known limits, developer notes). Removed the outdated `ban.txt`, game-build and upstream notes.

## 0.47.0 - 2026-12-02

### Added
- History → **Import replays…**: choose a replay folder (subfolders such as Autosaved included) to add matches the bot missed, e.g. while replays could not be read.
  - Only games you hosted are imported (the replay's host is one of your BattleTags); W3Champions ladder replays in the same folder are skipped.
  - No duplicates: each replay is recognised by its contents (SHA-256) and by path/save time/size, so the same replay, a renamed copy (`LastReplay.w3g` vs `w3c-….w3g`) or importing the folder again is never added twice. Live reads now also store the contents key.
  - A replay whose match is already in History (same room name, started within 15 minutes) is attached to that match instead of adding a second one; a match that already has a replay is never given another.
  - New matches are marked "Imported" with their real start time and length, count in daily games and "games with you", and Direct Strike levels are saved with the match date (an older replay never replaces a newer level).
  - Nobody is banned by an import. Early leavers under your current rule are noted on the match ("… left early (3:12), not banned") and can be banned from its roster.
  - Result line, e.g. "Import · 3 added · 2 matched to games already in History · 5 already in History · 4 not hosted by you (skipped) · 30 DS levels".
- The replay summary now includes the host and the lobby name.

### Changed
- History lists matches by start time (newest first), and daily numbers follow start time, so imported older matches appear in the right place.

## 0.46.5 - 2026-12-02

### Fixed
- "The replay header could not be read" for replays from newer Warcraft III 2.0 builds (e.g. 7003): they have `0x38` records before the slot table, which the reader did not expect. Both `0x38` and `0x39` are now skipped. Added the real replay as a test fixture (`tests/fixtures/ds-6.5.13f-2.0.w3g`).
- Last game card: the replay message now uses the full width, with Read again / Choose replay… / Ignore on their own row underneath, instead of a narrow red column.

## 0.46.4 - 2026-12-02

### Fixed
- "The replay header could not be read" right after a long match: the replay was read while Warcraft III (or OneDrive) was still writing it, and after one quick retry the bot gave up until the next lobby. Now the replay is read only once its size and save time have been unchanged for 3 seconds, and a failed read is retried (every 5 seconds or when the file changes) for the full 3-minute window before "Replay not read" is shown.
- The Last game card shows "Waiting for the replay to finish saving…" / "Replay not readable yet · trying again…" while this happens.

## 0.46.3 - 2026-12-02

### Fixed
- Map name from a replay: skip the 13 settings bytes before the path, so the name is clean (checked on a real W3C replay: `Maps/W3Champions\5335_Direct Strike 6.5.12e_w3c.w3x`, recognised as Direct Strike).

## 0.46.2 - 2026-12-02

### Added
- The replay's map is read from its encoded settings. When hosting Direct Strike and the replay found is from another map, nothing is banned or recorded: the Last game card says "The replay found is from another map (…), not Direct Strike" with **Choose replay…** (pick the Direct Strike `.w3g` yourself) and **Ignore** (no replay for that match; History notes "Replay ignored"). Both buttons also appear for any other "Replay not read" failure. A picked file that was already read for another match is refused. Tests: map from encoded settings, wrong map asks and ignore works.

## 0.46.1 - 2026-12-02

### Added
- Replay status on the Last game card: "Reading the replay…", "Replay read · 28:01 · 1 early leaver · 1 auto-banned · 6 DS levels", "Replay not read yet: … Trying again when the next lobby opens", or in red "Replay not read: <reason>" with a Read again button.
- Each replay is read for one match only: the file is identified by path, save time and size, remembered in History (`replay_files`), and skipped for any other match, also after a restart. A newer `LastReplay.w3g` (overwritten by the next match) counts as a new replay. "Read again" on the same match still works. If only an already-used replay is found, the reason says so.
- History shows each match's replay result under the match ("Replay read · …" or, in red, "Replay not read: …"; `replay_notes`).

## 0.46.0 - 2026-12-02

### Added
- Direct Strike level for every player, read from the match replay (`src/ds_level.rs`): each player's map save is recorded in the replay (`LoadData` sync); the bot decodes it with the map's cipher and computes the level with the map's formula, the same number as the end panel. Checked against a real 6.5.13f replay and its end panel.
- Saved per player in History (`ds_levels` table, newest wins). Shown as "Lv 157 · DS save" in the lobby and "Lv 157 · from DS save" in Last game / Current game for players W3Champions does not know (or when the W3C lookup failed). W3Champions data still wins when present; the DS filter still uses W3Champions only.
- Activity logs "Replay · Direct Strike levels: …" after each DS match. If a new map version changes the save format, it logs that the levels could not be read and shows nothing rather than a wrong level.
- Tests: cipher/XP/level (`ds_level`), save collection from replay time slots, History level storage.

## 0.45.5 - 2026-12-02

### Documentation
- `tools/ds-level/`: how to read every player's Direct Strike profile level from a replay (save data synced as `LoadData`, map cipher, XP sum and level formula from war3map.j), with a reference Python decoder. Not used by the bot yet. No bot changes.

## 0.45.4 - 2026-12-01

### Fixed
- Test `reading_a_replay_bans_by_rule_and_a_missing_one_asks_for_the_folder` updated for the 0.45.3 retry: the first missing replay plans a retry (no folder prompt yet); a second failure asks for the Replay folder. No behaviour change.

## 0.45.3 - 2026-12-01

### Changed
- Default ban reason "Left the game early" for the Last game Ban buttons and History bans when no reason is typed (the boxes say so). Lobby Ban and the Options ban form are unchanged.

### Fixed
- Replay read retried once when the next lobby is created, if the first read after the match found no replay or a half-written one (Warcraft III may write it late). Activity says "Trying again when the next lobby is created". Early-leave auto-bans then apply to the right match.

## 0.45.2 - 2026-12-01

### Removed
- Chat colours. Tested in a live lobby: Warcraft III shows the bot's lobby messages in its one lobby colour and ignores colour codes, so they only used up characters. Welcome and chat are now sent as plain text (saved colours are dropped when sending and when the welcome is next edited). Removed the colour menus from the welcome editor and the chat colour menu next to Send. Parts, "New message starts here", counters and the length setting stay; the counters now count plain text only.

## 0.45.1 - 2026-12-01

### Fixed
- Profile settings save on their own when not hosting: switches (welcome, Direct Strike only, level line, rehost, commands…) save at once; typed fields and the welcome editor save 0.5 s after you stop typing. Closing the app also saves. A half-typed invalid field is not saved until it is valid (Host still reports it). Each profile keeps its own settings. Test: `profile_switches_save_immediately_and_stay_per_profile`.

## 0.45.0 - 2026-12-01

### Added
- Welcome "Only on Direct Strike maps" (on by default, also for existing profiles): hosting any other map sends no welcome and no level line, without turning the welcome off. Options → Welcome has the switch.
- Welcome on/off switch on the Hosting page (session bar under the lobby), live while hosting. Shows "Welcome (off: not Direct Strike)" when the selected map is not Direct Strike.

## 0.44.0 - 2026-12-01

### Added
- Make a W3C-rules copy of Direct Strike inside the bot (`src/w3c_patch.rs`, port of `tools/ds-w3c-patch`): W3C mode always on (the Player 24 = "FLO" check removed), and by default without the W3C "exactly 6 players" end. Matched by code shape, so renamed functions in later map versions still work; refuses when the shape is not found exactly once. Only `war3map.j` changes; the copy is read back and checked before it is saved, written as a new file in `Documents/Warcraft III/Maps/GHost W3C`, never over an existing one. The original map is never changed.
- One-click from the main screen: the Hosting status bar shows "Direct Strike X is out · Get W3C copy ▸", then "W3C copy ready · Use it ▸" (selects it for hosting when not hosting). The new-map popup has a "Get W3C copy" button. Options → Direct Strike keeps Make / Use buttons and the "Keep the W3C 6-player rule" switch.
- W3Champions download warning: when the W3Champions map list or download fails (links may have changed), the status bar and Options show it in red and Activity logs it once.
- Version check recognises the copies ("… 6.5.13f W3C any-size.w3x" counts as 6.5.13f).

## 0.43.0 - 2026-12-01

### Added
- Direct Strike map download, the way the W3Champions launcher does it. With the W3C map folder chosen, each automatic check (start-up, Direct Strike hosting start, every 15 min) reads W3Champions' public map list (`website-backend.w3champions.com/api/ladder/active-modes`) and, when its Direct Strike file (e.g. `5335_Direct Strike 6.5.13f.w3x`) is not in the folder yet, downloads it from the public route the launcher uses (`update-service.w3champions.com/api/maps/download?mapPath=…`).
- Safe by design: written to a temporary file in the same folder, checked (complete size, MPQ map header, 400 MB cap), then moved into place without ever replacing an existing file. Unsafe names are refused. The selected map is not changed. The update popup and Options say what was downloaded. Tests for the list parsing, name checks, map detection and "already present".

## 0.42.1 - 2026-12-01

### Documentation
- `tools/ds-w3c-patch/`: notes and a reference Python patcher for making a W3C-mode copy of Direct Strike (FLO check removed; optional "any-size" copy without the 6-player end). Verified on 6.5.13f. No bot changes.

## 0.42.0 - 2026-12-01

### Changed (Options, History, Activity, Profiles layout)
- Options: one long page split into sections shown one at a time — Hosting, Welcome, Chat commands, Ban list (with count), Early leavers, Direct Strike, App (close button, sounds). Section bar at the top with the profile name on the right; content up to 820 px wide. The map-update popup's "Map update options" opens the Direct Strike section.
- Chat commands in two columns; section titles small gold with a one-line explanation.
- History: framed like the other pages, no large title. Top strip = today (games, in game, hosting) + numbering switch + compact daily table (Date / Games / In game / Hosting). Matches are clickable rows ("#3 · Room", date · length · state · map) instead of a separate Roster button; Roster on the right with "N× with you" and early-leave reasons in red; styled search and ban reason boxes; ban confirmation in a small panel.
- Activity: compact header (entry count, log file, Clear) and tighter rows (about twice as many visible).
- Profiles: compact header with the profile count, tighter cards.
- All pages use the same inner padding as Hosting; History tab icon differs from Activity.

## 0.41.0 - 2026-12-01

### Changed (Hosting page layout)
- Status bar is one compact strip (84 px, was 112): line 1 = game name + live state and running time; line 2 = today's totals + the one most important message (sign-in, error, map update available, other notice). Right side holds only Game view and the main buttons, so nothing is cropped.
- Removed the large "Auto Host" and "Lobby / Lobby Preview / Current Game" panel titles (about 70 px each). Panels start with a small header instead: "Players  1 / 5", "Current game  4 other players".
- Lobby panel footer is a session bar: "Stop also exits W3", Exit W3, "Stop hosting after this match" and your seat ("You: slot 3" / "You: Name · Observer"). Replaces the ghost / name / role row, which repeated the "(you)" row in player mode.
- No duplicates: the game name is only in the status bar (removed "Next game" from Host settings and the name from the lobby panel); the player count is only in the lobby panel.
- Direct Strike map version moved into Host settings ("Map version: 6.5.13f · up to date"); the status bar only mentions the map when an update is available.
- "Recent kicks" and "Last game" are hidden until there is something to show.
- Panel content uses one padding that clears the border on all sides.

## 0.40.0 - 2026-12-01

### Added
- Split welcome: tick "New message starts here" on any later part to continue the welcome in another chat message (up to 3). Each message has its own "used / max" counter; a message over the limit is shown in red with a hint and is not saved, so nothing is cut off silently. The preview shows one line per message.
- "Max characters per message" setting (60–250, default 240, steps of 10; colour codes count). Lower it if the game cuts the end of a message.
- Split welcomes are sent to the joining player one message per second; auto-start waits until all of them are sent, then 2 s (Direct Strike level line still follows when on). Saved in the profile as one text with `|n` between messages (never sent to the game); older profiles load unchanged.

## 0.39.0 - 2026-12-01

### Added
- Coloured welcome message editor (Options → Welcome message): the message is built from up to 8 parts, each with its own colour (Default, 12 named colours or Custom hex), with Add part / Remove, a live preview and a "used / 240" counter. Saved as Warcraft III colour codes (`|cffRRGGBB…|r`); an existing welcome loads as one Default part. `#{playername}`, `#{level}`, `#{matches}` still work in any part.
- Lobby chat colour menu next to Send: Default, My colour (your player colour in this lobby) or a named colour. Saved with the profile.
- Lobby chat shows colour codes as colours instead of raw `|cff…` text.
- `src/colors.rs`: parse/encode colour codes; cutting long text never splits a code (welcome render and Direct Strike lines).

### Changed
- Welcome limit is 240 characters including colour codes (was 200).

### Note
- Not yet verified that Warcraft III shows colours for messages sent by the bot. Test one coloured line in a private lobby; if raw codes appear, switch parts back to Default.

## 0.38.0 - 2026-12-01

### Added
- Ban list manager on Options: every banned player with reason and date (newest first), search by name or reason, and Unban (click twice within 5 s to confirm). Shows up to 100 rows; search for the rest. Refreshes when Options opens, every 3 s while it is open, and after any ban or unban, so bans from the hosting worker or a hand edit appear too.
- Unban rewrites `bans.json` from what is on disk, so hand edits are kept; the running host picks it up within about a second and the player can join the next lobby. `BanList::remove`, `BanList::entries`.

## 0.37.0 - 2026-11-30

### Added
- Games played with you, from the bot's own History database (every map, not only Direct Strike / W3C). The lobby shows "5× with you" beside each player (hover for the last date) or "New" for a first meeting; the Last game / Current game lists add "· 5× with you"; History rosters show "Played 5 games with you · last 2026-11-30". Counts matches started as Play-as-host from v0.31.0 onwards and update when a match starts.

## 0.36.2 - 2026-11-30

### Fixed
- The last player now gets the welcome (rules) before the game starts. Warcraft reserves a joining player's slot before reporting the name, so a full lobby could auto-start before the join and welcome happened. Auto-start now also waits while an occupied slot has no name, then for the welcome to be sent, then 2 s. A hold never lasts more than 20 s (Activity says "Welcome not confirmed in time · starting anyway"). Applies whenever the welcome message is on; Force start is unchanged.

## 0.36.1 - 2026-11-30

### Fixed
- Panel borders (status bar, Auto Host, Lobby) are drawn thinner, so the ornament no longer covers text such as "Edit", the third status line or the switches.
- Status bar: more inner padding and 4 px taller so all three lines and the switches row fit inside the border.
- Hosting shows a short Direct Strike line ("Direct Strike 6.5.13f is the latest; your map is up to date."); stats patch, date and map ID stay in Options.

## 0.36.0 - 2026-11-30

### Added
- Hosting status bar shows today's totals: "Today: N games · H:MM:SS in game" (matches started as a player; lobby and idle time excluded). Refreshed at start-up, every usage checkpoint and at match start/end.

### Fixed
- Host / Stop Hosting buttons no longer cropped: buttons on the top row, switches ("Stop also exits W3", Exit W3, "Stop hosting after this match") on the row below; status bar 12 px taller.
- Header ghost icon no longer cropped by the frame.
- 0.35.3 test build error: `ds_maps::Patch` now derives `Debug`.

## 0.35.3 - 2026-11-30

### Fixed
- Direct Strike map check works again: DS Report wraps its JSON in a JSON string, which the check rejected and then printed in full (a screen-high tooltip). Both forms are read now, and errors are one short line without the response body.

## 0.35.2 - 2026-11-30

### Fixed
- Last game no longer lists every player twice after an early end without a replay. The early-end box only explains what happened; the Players list shows "Left early" buttons instead of "Ban" (reason "Left the game early"), with player colours.

## 0.35.1 - 2026-11-30

### Fixed
- Hosting status bar no longer crops: the running time and lobby status sit on the same line as the game name and player count, and only one extra line is shown below (sign-in warning, error, Direct Strike map status, then other notices). Full text stays in the tooltip and Activity.

## 0.35.0 - 2026-11-30

### Added
- Hosting checkbox for Play as host: stop after this match without opening another lobby. Uncheck before the end to cancel. The checkbox resets when hosting stops, is not saved, and leaves the profile's rehost preference unchanged.

## 0.34.0 - 2026-11-30

### Added
- Show an in-app Direct Strike map update notice for a selected older listed build. The popup shows both build numbers and up to four exact-build patch notes. It waits until the bot is out of a match and visible, and remembers acknowledged builds across restarts. Automatic checks remain read-only and do not delay hosting.

## 0.33.1 - 2026-11-30

### Fixed
- Check Direct Strike releases in the background at launch (when Direct Strike or a W3C folder is configured), when starting Direct Strike hosting, and every 15 minutes while configured. Show the heads-up on Hosting and the full result in Options. Remember the W3C folder across restarts and check as soon as it is selected. No map files are written and hosting does not wait for the check.

## 0.33.0 - 2026-11-30

### Added
- Read-only Direct Strike map check in Options. Choose the exact folder W3Champions uses for original maps, then check the DS Report release list, local filenames, and exact-build patch notes. Keep the W3C stats patch label separate from the filename suffix. No downloads, map switches, checksum claims, or archive modifications.

## 0.32.0 - 2026-11-30

### Added
- History shows a Today summary of games started as a player and in-game time only. Daily match numbers are on by default and reset by local start date. Turning them off restores the original room-only labels. Room naming and reservation counters are unchanged.

### Changed
- Main tabs switch immediately, without the full-page exit and entry slides. Drop-down and preview animations are unchanged.
- Installer places the README and licence files in `GHost Reforged docs` rather than alongside the executable. Existing loose files are not moved or deleted.

## 0.31.4 - 2026-11-29

### Fixed
- Generate local match timestamps and usage dates through Windows instead of SQLite's `localtime` modifier, which returned NULL on the Windows runner and prevented match saves. Preserve local midnight splits and the existing database schema, history, and ban rules.

## 0.31.3 - 2026-11-29

### Fixed
- Report which History database operation failed, including the underlying SQLite error. The Windows persistence test now reports database errors instead of panicking on an empty match ID and still checks the saved roster and early-ban reason. No schema or ban-rule changes.

## 0.31.2 - 2026-11-29

### Fixed
- Remove the mandatory startup import of `winsqlite3.dll`. History loads the Windows system SQLite library at runtime and reports an error in the History tab if it cannot load it or resolve the required exports. Hosting and the ban list do not require SQLite. Existing database schema and files are unchanged.
- The SQLite persistence test runs when the system library is present; only a module-not-found result bypasses that test. CI still runs the launcher suite.

## 0.31.1 - 2026-11-29

### Fixed
- Remove an incomplete duplicate SQLite history test that prevented the Windows test binary from compiling. Keep the roster and early-ban persistence test.
- Scope the Direct Strike `serde_json::json` import to tests to avoid an unused-import warning in the library build.

## 0.31.0 - 2026-11-29

### Added
- Local SQLite History with room and BattleTag search, paged rosters, and confirmed bans through the existing ban list. Stores recorded Play-as-host matches without a game-count limit.
- Daily local-time hosting time, in-game time and games started; idle launcher time and chat are not recorded.
- Record newly applied replay auto-bans as `Left the game early (m:ss)` and show `Auto-ban: Early leave` on the matching roster. Ban eligibility is unchanged.

## 0.30.1 - 2026-11-29

### Fixed
- Process joins and send queued welcomes before auto-starting, with at least two seconds between sending the last welcome and starting the game. Existing countdown and readiness checks still apply; manual starts are unchanged.
- Retire experimental whisper welcomes after a player test showed non-friends did not receive them. Existing profiles load normally and use lobby chat. Record the limitation in `NEXT.md`.

## 0.30.0 - 2026-11-29

### Added
- Opt-in experimental `/w <user> <message>` for join welcomes and the optional Direct Strike level line. Public welcomes remain the default. Whisper mode tries WebUI `SendChatCommand` with a `command` string, not `SendGameChatMessage`; live compatibility is not verified. No automatic public retry without a confirmed, recipient-specific failure event.

## 0.29.0 - 2026-11-29

### Changed
- **Level line is optional.** On Direct Strike maps a joining player now gets only your welcome message. The extra "Name - Lv. X (N matches)" line is off by default; turn it on in Options → Welcome message → "Also send … as a separate line". `#{level}` / `#{matches}` in the message still work. `Welcome::level_line` (saved with the profile; older profiles load with it off).

### Added
- **Update check every minute** (before: only at launcher start). "Later" hides that version until the launcher restarts or a newer one appears.
- **Update during a match**: "Update now" while playing downloads the update, closes the dialog and logs "Update … downloaded · installs when this match ends". When the match ends the bot stops hosting before the next lobby, installs, restarts and resumes hosting. Outside a match it updates right away as before.
- Bumped the bot and Windows installer to 0.29.0. Not compiled in the editing environment.

## 0.28.1 - 2026-11-29

### Fixed
- **Build error E0277 in `hosting_view.rs`** (0.28.0 did not compile): the player-colour swatch variable shadowed the detail text colour in `stats_table_with`. Renamed to `swatch`.
- Bumped the bot and Windows installer to 0.28.1. Not compiled in the editing environment.

## 0.28.0 - 2026-11-29

### Added
- **Local time** in Recent activity, Lobby chat, Recent kicks and the Activity page ("21:47:05", your PC's clock) instead of time since the launcher opened. `hosting.log` lines also start with the local time. `journal::clock` (GetLocalTime; windows-sys feature `Win32_System_SystemInformation`).
- **Running time while hosting** in the status bar: "● 1:23:45 · Lobby open". Starts at Host, clears when hosting stops.
- **Player colours**: a small swatch in each player's Warcraft III colour in the lobby (your own row too) and in the Current Game panel. `Slot::color` from the lobby roster.
- **Teams during the match** (Direct Strike): the Current Game panel groups players under Team 1 (slots 1, 3, 5…) and Team 2 (2, 4, 6…), using the positions and colours from when the match started (`LastGame::seats`).
- **Welcome message on Direct Strike maps.** Your own welcome message is now sent to every joining player (before, a found player only got the "Name - Lv. X (N matches)" line). New placeholders `#{level}` and `#{matches}`; if the message has no `#{level}`, the level line is sent as a second line. Test: `a_welcome_with_level_placeholders_is_one_message`.

### Fixed
- "Game screen · …" no longer logged twice when the game reports the same screen twice in a row.
- Bumped the bot and Windows installer to 0.28.0. Not compiled in the editing environment.

## 0.27.0 - 2026-11-28

### Added
- **Default sound pack built in.** The 8 sounds (`hosting_started`, `lobby_created`, `player_joined`, `player_left`, `chat`, `game_started`, `game_ended`, `player_kicked`) are now part of the exe (`assets/sounds/*.wav`, ~1 MB). On start the launcher copies each one into `%LOCALAPPDATA%\GHostReforged\sounds\` once: so installing (setup or online installer), a portable exe and updates all get them. Your own file with the same name is never overwritten, and a sound you delete is not put back (`.defaults-installed` remembers what was copied). README and Options text updated. Test: `defaults_are_installed_once_and_never_over_your_own_or_after_a_delete`.
- Bumped the bot and Windows installer to 0.27.0. Not compiled in the editing environment.

## 0.26.1 - 2026-11-28

### Fixed
- **Early-leave bans: only the first leaver.** Before the limit, the first leave ends a Direct Strike match, so players who left after that were leaving a match that was already ending. Only the first leaver is banned now (plus anyone who left within 2 s of them); later leavers are listed in Activity as "(after the first leaver, not counted)". If you (the host) left first, nobody is banned. Leaves after the limit under "Any early leave" are unchanged. `replays::to_ban`, `after_first`. Test: `only_the_first_leaver_before_the_limit_is_banned`.
- Bumped the bot and Windows installer to 0.26.1. Not compiled in the editing environment.

## 0.26.0 - 2026-11-28

### Added
- **Direct Strike lobby shown by team.** On Direct Strike maps the Lobby panel groups slots under "Team 1" (positions 1, 3, 5…) and "Team 2" (2, 4, 6…), with observers below. Your own slot is listed in its team as "Name (you)". Other maps keep the plain list. `hosting_view::slot_row`, `ds_teams`.

### Fixed
- **"LastReplay.w3g was not found" after a match.** The replay reader gave up 22 s after the match ended and only looked for `LastReplay.w3g`. It now keeps looking for 3 minutes (Warcraft III writes the replay when it leaves the score screen) and also accepts the newest fresh `.w3g` with any name in the Replay/Replays folders and their `Autosaved` subfolder. The "not found" message now says which folder was searched.
- Bumped the bot and Windows installer to 0.26.0. Not compiled in the editing environment.

## 0.25.2 - 2026-11-28

### Changed
- **The update check now uses this fork's releases** (`Lilydales/w3-host-bot`) instead of the upstream `shideneyu/ghost-reforged`. When a newer release is published here, the bot shows "Update available" and installs it with one click (same checks as before: the setup asset must come from this repository's release download URL and match GitHub's SHA-256 digest). An upstream release can no longer replace this build. `src/launcher/updates.rs`.
- Online installer (`install.ps1`) downloads from this repository and installs the latest release by default; README download links point to the latest release here; `Cargo.toml` `repository` updated. Installer test fixtures follow.
- Bumped the bot and Windows installer to 0.25.2. Not compiled in the editing environment.

## 0.25.1 - 2026-11-28

### Fixed
- **Leftover large `w3-protocol.log`.** 0.23.1 stopped writing it, but an existing file from an older build stayed (and an older running build kept growing it). At startup, with protocol logging off (the default), `w3-protocol.log` and `w3-protocol.previous.log` are now deleted and Activity says so; with logging on, an oversized file is rotated right away. `protocol_log::tidy`.
- Bumped the bot and Windows installer to 0.25.1. Not compiled in the editing environment.

## 0.25.0 - 2026-11-28

### Added
- **One launcher at a time.** Starting GHost Reforged while another copy runs: if that copy is idle it is closed and the new one starts; if it is hosting, a warning explains it and offers to show the running window, and the new copy exits. If the other copy cannot be identified, a message says to quit it from the tray. The running launcher keeps `instance.json` (pid + hosting) in its data folder; a pid is only ended after checking it is the same exe. `src/launcher/instance.rs`.
- **Close dialog for the X button** (like W3Champions): "Close GHost Reforged?" with Cancel, Minimise to tray, and Quit ("Stop and quit" while hosting), plus "Remember my choice". The remembered choice is in `close_choice.txt`; Options → "Close button (X)" shows it and has "Ask again". The tray icon's Quit is unchanged. `src/launcher/close_ui.rs`.

### Changed
- **Seat "Random" now includes red.** Any free colour you can reach, plus your current one; if the pick is your current colour you stay put (Activity: "Seat · random pick · staying on Red (1)"). Renamed from "Random (not red)" to "Random".
- Tests: `an_idle_launcher_is_replaced_and_a_hosting_one_is_kept`, `the_record_round_trips`, `the_x_button_asks_and_a_remembered_choice_is_used_next_time`, `random_can_stay_on_red_but_never_picks_a_taken_colour`; tray tests set the close choice to Tray.
- Bumped the bot and Windows installer to 0.25.0. Not compiled in the editing environment.

## 0.24.0 - 2026-11-28

### Added
- **"Your seat" in Host settings** (Hosting page → Edit ▾), shown when Play as host is on and the map is Direct Strike: Map default, Random (not red) or a colour. Live: a change moves you now. The folded settings always show "Your seat". The same menu stays in Options → Play as host.

### Fixed
- **"DS lookup for you" shown twice.** Creating the lobby reset the lookup state while the first lookup was still running, so a second one started and both answers were shown. The host's own lookup is now tracked separately from the per-lobby reset and reported once. Test: `a_new_lobby_does_not_repeat_the_hosts_lookup_line`.
- Bumped the bot and Windows installer to 0.24.0. Not compiled in the editing environment.

## 0.23.1 - 2026-11-28

### Fixed
- **`w3-protocol.log` grew to ~50 MB per match.** The protocol logger is now off by default; set `W3_PROTOCOL_LOG=1` to turn it on for an investigation. When on it writes one compact line per frame (no pretty JSON, no console echo), skips a frame identical to the previous one of the same type (the repeated lobby/score updates), and caps the file at 5 MB with one rotation to `w3-protocol.previous.log`. The normal `logs\hosting.log` (important events only, 2 MB cap) is unchanged. `src/protocol_log.rs`.
- Bumped the bot and Windows installer to 0.23.1. Not compiled in the editing environment.

## 0.23.0 - 2026-11-28

### Added
- **Your position (Direct Strike, Play as host).** Options → Play as host → "Your position": Map default, Random (not red), or a colour (Red (1) … Brown (12)). In each new lobby the bot moves you there: `SetColor` within your team, `SetTeam` first for the other team (Direct Strike moves players to the slot of the chosen colour). Up to 4 tries, then Activity says why it stayed ("is taken", "not available on this map"). Random picks a free colour other than red that you can reach. Changing it while hosting moves you right away (live setting). Other maps and observer hosting are untouched. `src/hosting/seat.rs`, `config::Seat`, profile field `seat`.
- **Lobby chat in the bot.** The left column has tabs "Recent activity | Lobby chat (n)". Chat shows lobby messages (newest first, your own in gold) and a box + Send to talk in the lobby. Sending uses the bot's chat queue (`Control::Chat` → `SendGameChatMessage`). Lobby only: Warcraft III does not accept chat from the bot during a match; the box is disabled then. `Event::Chat`.
- **Sound cues** (optional, nothing bundled). Folder `%LOCALAPPDATA%\GHostReforged\sounds\` (created with a README listing the names). Files: `hosting_started.wav`, `lobby_created.wav`, `player_joined.wav`, `player_left.wav`, `chat.wav` (others' messages only), `game_started.wav`, `game_ended.wav`, `player_kicked.wav`. Missing or unreadable files are silent (`PlaySoundW` with `SND_NODEFAULT`). The same cue plays at most once per 0.7 s. Options → Sounds: "Play sounds" toggle and "Open sounds folder". `src/launcher/sounds.rs`; windows-sys feature `Win32_Media_Audio`.

### Changed
- Folded host settings show "Seat" when a position is chosen.
- Tests: seat moves (`a_colour_on_the_own_team_is_one_set_color`, `a_colour_on_the_other_team_starts_with_a_team_change`, `random_never_picks_red_or_a_taken_colour`), `missing_files_are_silent_and_the_readme_lists_every_name`.
- Bumped the bot and Windows installer to 0.23.0. Not compiled in the editing environment.

## 0.22.1 - 2026-11-28

### Fixed
- **Game no longer started: "Battle.net is not signed in … Retrying" loop.** The sign-in check from 0.21.0 read Battle.net's log and refused to launch when it found no sign-in line (a fresh or rotated log has none), then opened Battle.net to the front on every retry instead of sending "launch W3". The log state is now only a hint: the bot always sends the launch, and a log with no sign-in line counts as "unknown", not "signed out" (`background::launch`, `battlenet::state`).
- The 0.22.0 refocus watcher does not take focus away from Battle.net while it is reported signed out, so the login screen stays usable.
- Bumped the bot and Windows installer to 0.22.1. Not compiled in the editing environment.

## 0.22.0 - 2026-11-28

### Added
- **Bring GHost back to the front after Battle.net starts the game** (Play as host, Options; on by default). After Host, and when hosting restarts a closed game, a watcher brings the GHost Reforged window back whenever Battle.net or the new Warcraft III window takes the foreground. It stops 25 s after the game process appears, after 6 refocuses, or after 2 minutes; does nothing if the game was already running, if the launcher is minimised or in the tray, or if you switch to any other program. Activity: "Game launched · GHost Reforged brought back to the front". (`src/game_control.rs`, `reclaim_focus_after_launch`; profile field `refocus_after_launch`.) The W3Champions launcher does the same (refocuses its window after launch actions).
- **Exit W3 ▸** link in the status bar (under Game view), shown while Warcraft III runs. Asks the game to close (WM_CLOSE), waits 6 s, then ends the process. If hosting is running it stops hosting first (otherwise the bot would start the game again). During a match it needs a second click within 5 s ("Click again to exit ▸"). `game_control::exit_game`, `Message::ExitGame`.
- **Leave game** button: during a match the Force start button becomes Leave game (click twice within 5 s: "Confirm leave"). Sends `LeaveGame`; the normal end-of-match handling then counts the match, reads the replay and hosts the next lobby (if "Host the next lobby after each match" is on). Leaving early may count as a leave on W3C/FLO. `Control::LeaveGame`.
- **"Stop also exits W3"** live switch in the status bar. When on, Stop Hosting closes Warcraft III once hosting has stopped. Saved with the profile immediately (`exit_game_on_stop`, off by default).

### Changed
- Status bar layout, borrowing from the W3Champions launcher: one contextual main button (Force start in the lobby → Leave game in a match), game tools grouped under Game view.
- Tests: `focus_is_reclaimed_only_from_battlenet_or_the_new_game_window`, `reclaiming_stops_after_the_launch_settles_or_the_limit`, `a_confirmation_click_expires`, `exit_is_offered_only_while_the_game_runs`.
- Bumped the bot and Windows installer to 0.22.0. Not compiled in the editing environment.

## 0.21.0 - 2026-11-27

### Added
- **Battle.net sign-in check** (`src/battlenet.rs`, new), like the W3Champions launcher: reads Battle.net's own client log (`%LOCALAPPDATA%\Battle.net\Logs\battle.net-*.log`, newest file, last 4 MB). The last of `Logged into Battle.net successfully` / `Account manager state has changed to: Ready` (signed in) or `Disconnected from Battle.net` / `... Incomplete` (signed out) wins. Checked against the user's real log. No credentials or tokens are read.
- When hosting starts and Battle.net is running but signed out, the bot opens Battle.net and says "Battle.net is not signed in. Sign in to Battle.net; hosting continues automatically." instead of launching the game into a login screen; the normal retry picks it up once signed in.
- Hosting status bar: "Battle.net is not signed in." with an **Open Battle.net ▸** link. The header status light's tooltip adds the Battle.net state. Activity logs each change. Polled every 3 s with the game process (`Message::BattleNetObserved`, `App::battlenet`).

### Fixed
- **Battle.net / Warcraft III installed on another drive.** The launcher path was hard-coded to `%ProgramFiles(x86)%\Battle.net` (C:), so with `D:\Program Files (x86)\Battle.net` the bot could not start the game ("Start Warcraft III before hosting on this installation"). It now uses the running Battle.net.exe, else searches `Program Files (x86)`, `Program Files` and the root of drives C–Z (`battlenet::find_launcher`, `find_game`).
- Tests: `the_last_sign_in_signal_in_the_log_wins`, `install_folders_on_other_drives_are_searched`.
- Bumped the bot and Windows installer to 0.21.0. Not compiled in the editing environment.

## 0.20.0 - 2026-11-27

### Added
- **Bring Warcraft III to the front when a game starts** (Play as host, Options; on by default). When the match starts loading, the bot restores the game window if minimised and brings it forward (a tap of Alt lets a background process take the foreground). Retries for up to 5 s while the window appears; Activity logs the result. `end_panel::focus`, `Config::focus_on_start`, profile field `focus_on_start`.

### Fixed
- **Replay folder `Replays`.** Auto-detection now checks both `Replay` and `Replays`, in `Documents/Warcraft III` and every `BattleNet/<n>` account (`replays::candidates`). The user's replays are in `BattleNet\0\Replays`.
- **"Checking…" forever on the Last game card.** Lookups still running when the game started were discarded, and the next lobby cleared the last game's levels. Running lookups now finish after the game starts (`DsCheck::game_started`, nothing is kicked or announced), and the last game's levels are kept when the next lobby opens.
- **Last game card layout.** Each player is one name line plus one detail line ("Lv 804 · 107 matches · Passed") with the Ban button on the right, so names no longer collide with the numbers in the narrow panel. Replay leavers use the same two-line layout. The no-replay fallback lists one "Left early" button per player instead of a sideways strip. Section order: Last game → leavers / replay prompt → Players → ban reason.
- **Brand ghost cut off.** The header brand has 34 px side padding so the ghost sits inside the frame's ornate ends.
- Tests: `both_replay_and_replays_folders_are_searched_in_every_account`, `lookups_running_when_the_game_starts_still_report_levels`, `game_rows_read_as_one_short_detail_line`.
- Bumped the bot and Windows installer to 0.20.0. Not compiled in the editing environment.

## 0.19.0 - 2026-11-27

### Changed
- **Auto-exit instead of clicking Quit.** When the Direct Strike end panel (VICTORY/DEFEAT) appears, the bot now leaves the game (`LeaveGame`) after the delay, instead of clicking the map's Quit button, which did not always end the match. If the game is still running 15 s later it tries once more. Leaving skips the map's Quit handler, so W3C/FLO may record it as a leave. Options: "Exit the game when the Direct Strike end panel appears" + delay; the old "If Quit cannot be pressed, leave the game" toggle is removed (its profile field is kept so saved profiles still load).
- Leaving a running player-host match straight to a menu (no results screen) now counts the match, reads its replay and rehosts, the same as a results screen.
- **Direct Strike only.** These features now apply only when the map file name contains "Direct Strike" (`config::is_direct_strike_map`, ignoring spaces, `_` and case): the end-panel auto-exit, ds-report lookups / level filter / stats announcements (including your own), and automatic early-leave bans. For other maps the welcome message works as before, early leavers are still listed with a Ban button, and the folded Host settings show "Map type: Other (DS features off)".
- Tests: `the_game_is_left_after_two_sightings_and_the_delay_then_retried_once`, `only_direct_strike_maps_are_watched`, `leaving_a_player_match_straight_to_a_menu_counts_it_and_rehosts`, `other_maps_only_list_early_leavers`; settings-grid and replay tests updated.
- Bumped the bot and Windows installer to 0.19.0. Built on 0.18.4; not compiled in the editing environment.

## 0.18.4 - 2026-11-27

### Fixed
- **Play-as-host got stuck after a match** ("Waiting for Battle.net…", "Waiting for a fresh Battle.net session", repeating) until Host was stopped and started again. After closing the results, the bot now reuses the signed-in session the same way a fresh Host click does: `ScoreScreenClose` + `GetGameList`, then creates the lobby from an online listing or a provider confirmation. It no longer waits for a menu callback or re-initializes the provider. A reconnect while waiting also skips re-initialization for a player host (`Engine::recover`); the observer host is unchanged.
- **Header tabs**: labels were drawn at the top of the tab and clipped by its frame; they are centred now (padding 14 / 12).
- Tests updated for the new return path; new `a_player_host_rehosts_from_an_online_listing_without_reinitializing`.
- Bumped the bot and Windows installer to 0.18.4.

## 0.18.3 - 2026-11-27

### Fixed
- UI test `rendered_menu_opens_selects_and_closes_without_clicking_underneath` still could not reach the Auto start menu. Since 0.17.4 the expanded host settings shared the Auto Host panel 3 : 2 with Recent activity, which pushed the Auto start row below the visible part of its scroll area. While editing, the settings form now uses the whole panel; Recent activity shows again when the settings are folded. Real app fix: the Auto start menu was hard to reach by hand too.
- Bumped the bot and Windows installer to 0.18.3.

## 0.18.2 - 2026-11-27

### Fixed
- UI test `rendered_menu_opens_selects_and_closes_without_clicking_underneath` could not find the Auto start menu. Since 0.18.0 the test's click search also scans the header, where hovering the Warcraft III status light (a tooltip) marks the layout outdated; later clicks on the stale layout were ignored. `Harness::find` now rebuilds the interface whenever an update reports it outdated. Test-only change; no app behaviour changed.
- Bumped the bot and Windows installer to 0.18.2.

## 0.18.1 - 2026-11-27

### Fixed
- Build error in 0.18.0: the status-bar text helper took the font size as `u16`, which `iced::Pixels` does not accept. It now takes `u32`. No behaviour change.
- Bumped the bot and Windows installer to 0.18.1. The push-triggered Windows workflow compiles and tests it.

## 0.18.0 - 2026-11-27

### Changed
- **Navigation moved from the left sidebar to the header.** Hosting, Profiles, Options and Activity are tabs next to the brand; pages now use the full window width. The header is 92 px tall (was 166), giving every page about 74 px more height.
- The Warcraft III status (Online / Offline / Checking) is a coloured light next to the brand, with the details in its tooltip.
- **Hosting status bar no longer crops text.** The status and notice lines stay on one line, are shortened with "…" past 90 characters (full text in a tooltip and on the Activity page), and the notice is hidden when it only repeats the status.
- Dragging the window works on the brand and on the empty header space.
- Backdrop strips follow the new layout (`backdrop_view::LEFT`, `TAB_HEIGHT`, `TAB_TOP`; `SIDEBAR` removed). UI test search now scans from the top of the window.
- Test: `status_text_is_one_short_line`; backdrop test points updated for the full-width layout.
- Bumped the bot and Windows installer to 0.18.0. No hosting behaviour changed. Not compiled in the editing environment; the push-triggered Windows workflow runs the tests.

## 0.17.4 - 2026-11-27

### Changed
- Hosting page: Recent activity has its own scroll area and fills the rest of the Auto Host panel, newest first (up to 60 lines; the full log stays on the Activity page). Host settings, Last game and Recent kicks scroll separately above it. Folded, they take only the height they need (at most 300 px); while editing, they share the panel 3 : 2 with Recent activity.
- Bumped the bot and Windows installer to 0.17.4. No hosting behaviour changed. Not compiled in the editing environment; the push-triggered Windows workflow runs the tests.

## 0.17.3 - 2026-11-27

### Fixed
- Windows release CI excludes the two native audio integration tests that require an active playback endpoint. All other tests remain in the release gate. Run the audio tests separately on a Windows machine with an active playback endpoint.
- The backdrop test tolerates subpixel rounding when comparing clipped rectangles, without relaxing its overlap or coverage checks. The replay observer test now supplies the host identity so it tests observer exclusion without treating the host as an eligible candidate.
- Bumped the bot and Windows installer to 0.17.3. No runtime behaviour changed. Windows tests have not been rerun in the editing environment.

## 0.17.2 - 2026-11-27

### Fixed
- Windows release CI filters only the native mute integration proof, which requires an active playback endpoint. Its failure while holding the presentation mutex also caused the window tests to fail with a poisoned lock. Window tests remain part of the CI release gate. The audio test remains available on a Windows machine with an active audio endpoint.
- Updated two stale assertions: removal chat is already prefixed by `Removing`, and results for an owned player-host lobby close after the configured rehost delay, unlike results encountered at startup. No bot runtime changes.
- Bumped the bot and Windows installer to 0.17.2. The Windows suite was not run in the editing environment.

## 0.17.1 - 2026-11-27

### Changed
- Version bumps committed to `main` can now create their Windows release automatically. Commit the workflow and all four Cargo version files together. The Windows workflow checks both manifests, runs locked tests, and builds the EXE and installer before pushing a new `vMAJOR.MINOR.PATCH` tag for the exact built commit and publishing the assets.
- Existing tags are not moved or republished by the automatic build. Manually pushed `v*` tags still use the tag build. A manual run on a branch builds artifacts without publishing; if the automatic run pushed a tag but failed to publish the release, run the workflow manually on that tag to attach the assets.
- Bumped the bot and Windows installer to 0.17.1. No hosting or updater behavior changed.

## 0.17.0 — 2026-11-26

### Added
- **End buffer for early leavers.** Leaving in the last *N* minutes of a match (default **2**) no longer counts as leaving early, since the result is already decided. Leaving before the **limit** (default **8 min**) always counts, even when the buffer would cover it (short matches). `replays::Window { limit_ms, buffer_ms }`, `Window::is_early`, `early()`, `near_end()`.
- Options → Early leavers: **Limit** stepper (1–30 min) and **End buffer** stepper (0–10 min). Profile fields `early_leave_minutes` (default 8) and `end_buffer_minutes` (default 2); old profiles load with the defaults.
- Last game card lists end-buffer leavers in grey as "in the last N min, not counted"; Activity marks them "(end buffer, not counted)".
- Test: `the_end_buffer_forgives_late_leavers_but_never_leaves_before_the_limit`.

### Changed
- Rule *Before 7 min* is now **Before the limit** and uses the limit setting (serialised name unchanged, so 0.16.0 profiles still load).
- The "match ended early" marker on the Last game card still uses the map's own 7-minute rule.
- Version 0.16.0 → 0.17.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.

## 0.16.0 — 2026-11-26

### Added
- **Early leavers from the replay.** After each Play-as-host match the launcher reads `LastReplay.w3g` (`src/replay.rs`, new) and lists who left and when. Checked against a real W3C replay: players, match length (28:01) and the one early leave (23:56) all read correctly; observers (FLO) are skipped; players recorded leaving within 3 s of the end left with everyone and do not count.
  - Parser: 28-byte header, zlib blocks inflated without a stream end (each block is flushed, not finished), player records, 0x39 metadata, slot table (observers = team 24), leave records (0x17) and time slots (0x1E/0x1F). Unknown blocks stop the scan without failing. Dependency: `flate2` (already in Cargo.lock; added to `ghost-reforged`'s list).
- **Automatic early-leave bans** (Options → Early leavers): *Before 7 min* (default), *Any early leave*, or *Off (list only)*. Reason saved: `Left the game early (m:ss)`. Never the host, never a name without a BattleTag. Banned players get the native ban when they join a later lobby (0.10.0).
- **Last game card:** match length from the replay; each early leaver with time and "before the end", marked *Banned automatically* or with a **Ban** button. The old manual "Left early" buttons remain only when no replay could be read.
- **Replay folder:** found automatically (newest `Documents/Warcraft III/BattleNet/<n>/Replay/LastReplay.w3g`, also `Documents/Warcraft III/Replay`). If not found, the Last game card shows **Choose Replay folder** / **Find automatically**; the same controls are in Options. The choice is saved in `replay-folder.txt` in the data folder. Folder picker: `ghost_pick_folder` in `src/native/map_dialog.cpp`.
- The replay must be newer than the match start (wall clock), so an old replay is never used; the launcher waits up to ~22 s for it.
- **NEXT.md**: list of ideas and open items not done yet.
- Tests: `players_leaves_and_length_are_read_and_observers_skipped`, `other_files_are_rejected_and_a_cut_replay_keeps_what_was_read`, `the_rule_picks_who_to_ban_and_never_the_host_or_end_of_match_leavers`, `reading_a_replay_bans_by_rule_and_a_missing_one_asks_for_the_folder`, `the_chosen_folder_is_saved_and_cleared`.

### Changed
- Profile field `early_leave_rule` (default *Before 7 min*; old profiles load unchanged).
- `maps::documents_directory` is shared with the replay module.
- Version 0.15.0 → 0.16.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- The parser logic was run (as a Python mirror) against one real replay only; the Rust tests use a synthetic replay in the same layout.
- The folder picker C++ was not compiled here.

## 0.15.0 — 2026-11-26

### Changed (Hosting page redesign, step 2)
- **Status bar across the top** (`hosting_view::status_bar`, height `STATUS_HEIGHT` 96): lobby name (large), players X / Y or "In game" / "Next game", the coloured status line, the notice line, a **Game view** toggle, and Host / Force start / Stop Hosting. The left panel no longer has a footer.
- **Wider lobby:** columns are now settings 2 : lobby 3 (`SETTINGS_PORTION` / `LOBBY_PORTION`), previously 3 : 2.
- **Game View is optional** (`App::show_preview`, `Message::TogglePreview`, off by default). Off: the Lobby / Current Game panel uses the full height. On: Game View appears under it as before.
- Backdrop strips follow the new layout (`Coverage::Hosting(preview)`: gap under the status bar, gap between the columns, gap above Game View only when shown).
- **UI tests no longer use fixed click coordinates** for moving controls: `Harness::find` clicks a grid on one built frame and returns the first point that produces the wanted message (Auto start menu, its "Full" item, Host, Kick, Slot menu and "Add computer"). Window controls and the update modal keep their fixed points.
- Test: `the_game_view_is_optional_and_the_status_bar_toggles_it`; backdrop tests cover `Hosting(false)` and `Hosting(true)`.
- Version 0.14.0 → 0.15.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Not visually checked. At 1000 px wide a long lobby name may wrap in the status bar.

## 0.14.0 — 2026-11-26

### Changed (Hosting page redesign, step 1)
- **One player list.** The Lobby panel is now the only place players are listed: each occupied row shows `Lv 804 · 107` (coloured by the live DS filter: red below minimum / not on W3C, gold lookup failed, muted otherwise) between the name and the Slot/Kick/Ban controls. Your own row at the bottom shows your level too. The duplicate **Players** table on the left is gone.
- **Left panel = control and feedback:** Host settings → Last game (after a match) → Recent kicks → **Recent activity** (last 10 Activity lines with an **Open log ▸** link), so the empty space now shows what the bot is doing.
- Control positions unchanged (Slot/Kick/Ban stay right-aligned in the lobby row; Host/Force start/Stop stay in the footer), so existing UI click tests keep their coordinates.
- `hosting_view::level_badge`, `recent_activity`; `players` kept but unused.
- Version 0.13.1 → 0.14.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Not visually checked.

## 0.13.1 — 2026-11-26

### Fixed
- **ds-report lookups failing ("Lookup failed").** "Failed" means ds-report answered with something other than stats or 404/500 (most likely a bot-filter 403/429 page) or the connection failed; the player name sent was correct (`L0v31yC0rn#1238`, confirmed in `w3-protocol.log`). Requests now send a browser User-Agent and Accept/Accept-Language headers like the site's own page; ureq's default `ureq/2.x` agent is commonly blocked.
- Activity now includes the start of ds-report's reply on failure, e.g. `HTTP 403: <html> <title>Just a moment...`, so the exact cause is visible (`ds_report::snippet`).
- Test: `reply_snippets_are_short_single_lines`.

### Changed
- Version 0.13.0 → 0.13.1.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Could not reach ds-report from the editing environment, so the header fix is untested. `w3-protocol.log` only records the game's UI socket, not ds-report traffic.

## 0.13.0 — 2026-11-26

### Changed (Hosting page layout)
- **Folded host settings are a labelled grid** instead of one grey line: Map and Next game on full rows, then Auto start · DS filter, Rehost · Auto-quit (Auto-quit only in Play-as-host). `hosting_view::settings_rows` / `settings_grid`. The expanded form is unchanged, so existing UI test coordinates still apply.
- **Status beside Host / Force start / Stop**, with a coloured dot: grey idle/stopped, blue connecting, green lobby open, gold in game. Uses the existing `hosting_status`.
- **Players (n)** and **Recent kicks (n)** show counts. Recent kicks shows the latest 3 with a **Show all ▾ / Show less ▴** link (`Message::ToggleKicks`, `App::kicks_expanded`), so it no longer pushes Players down.
- **Right column:** Game View is shorter (`PREVIEW_HEIGHT` 286 → 244, picture 184 → 144 px), giving the Lobby / Current Game panel more rows without scrolling.
- Theme, frames, fonts, colours, sidebar and all buttons/behaviour unchanged.
- Test: `folded_settings_grid_lists_every_setting_and_auto_quit_only_for_player_hosts`.
- Version 0.12.2 → 0.13.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`; UI tests render the pages at 1180×830 and 1000×720 and will catch layout panics.
- Not visually checked. Send a screenshot and I will adjust spacing.

## 0.12.2 — 2026-11-26

### Fixed
- **Play-as-host stopped after one match because it shared the observer bot's rehost switch.** The profile's `rehost` ("Create next lobby after countdown") was designed for the observer host; when it was off, a player host also stopped after its first match. Play-as-host now has its own switch, `player_rehost` ("Host the next lobby after each match"), **on by default**, including for existing profiles (serde default true). `Profile::rehosts()` / `set_rehost()` pick the switch for the mode in use; the Options toggle, live settings, `max_games` and the Hosting summary all use it. Turning Play-as-host on or off never inherits the other mode's choice.
- Test: `player_and_observer_hosts_keep_separate_rehost_switches`.

### Changed
- Version 0.12.1 → 0.12.2.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.

## 0.12.1 — 2026-11-26

### Fixed
- **Unexplained stop after a match.** The only path in the code that ends hosting cleanly after a match (no error, no Stop click) is the game limit, which applies when "Host the next lobby after each match" is off (`max_games` = 1). The bot now says so in the status line, Activity and the notice, instead of just "Auto Host stopped.". Other failures already retry automatically and never stop hosting.
- The collapsed host settings line shows `Rehost: on` or `Rehost: OFF (stops after 1 game)`.
- Live settings no longer switch on the observer-only "leave at load" / "restart client" flags for a player host (`Engine::update_rehost`). They were ignored in player mode, so this is a tidy-up, not the cause.
- Tests: `live_rehost_settings_never_turn_on_observer_only_leaving_for_a_player_host`; summary test covers the rehost text.

### Changed
- Version 0.12.0 → 0.12.1.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Not confirmed that rehost is off in the user's profile; the new message will show it.

## 0.12.0 — 2026-11-26

### Added
- **Auto-quit for Direct Strike (Play-as-host).** The map's VICTORY/DEFEAT panel sends nothing to the bot, so the bot watches the game window instead (`src/end_panel.rs`, `src/hosting/end_watch.rs`).
  - Detection: every 2 s while a match runs, a window capture is compared with two reference patches (the panel's Quit button and its discord link box) using normalised cross-correlation, searched ±3 px. Both must score ≥ 0.75, on two captures in a row. Positions come from war3map.j (Quit button 0.08×0.04 at (0.675, 0.21) on the 0.8×0.6 frame grid, 4:3-centred), so any window size works. The Extra Round button (0.56, 0.21) is never clicked.
  - Action, after the configured delay: a posted click on Quit (mouse untouched); 4 s later, if the panel is still there, a real click (game brought forward, pointer moved and put back); 15 s later, only if enabled, `LeaveGame` as a last resort.
  - Clicking Quit runs the map's own win/loss code, so W3C/FLO results are recorded normally. The results screen then follows and the existing rehost path takes over.
  - Activity logs "End panel seen · match 0.92 / 0.95", each click, and capture failures.
- Options (Play as host): "Press Quit on the Direct Strike end panel" (on by default), a 0–60 s delay (default 5 s), and "If Quit cannot be pressed, leave the game" (off by default). Applied when hosting starts.
- Config: `auto_quit`, `auto_quit_delay_seconds`, `leave_if_quit_fails`. Profile fields with defaults, so old profiles load unchanged.
- Tests: `the_end_panel_is_recognised_at_any_window_shape_and_noise_is_not`, `the_quit_button_is_found_on_the_map_frame_grid`, `quit_is_clicked_after_two_sightings_and_the_delay_then_retried_then_left_only_if_enabled`.

### Changed
- Version 0.11.1 → 0.12.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Reference patches come from one 640×360 screenshot. Checked against that image (both ≈ 1.0) and random scenes in it (≤ 0.66 / 0.45). Different graphics settings (SD/HD) may score lower; the Activity line shows the scores for tuning.
- Not known whether Warcraft III accepts the posted click; the real click is the fallback.

## 0.11.1 — 2026-11-26

### Fixed
- **"Checking…" forever when a ds-report lookup fails.** Failed lookups (blocked, network error, unreadable answer) now send `Event::DsFailed`; the row shows **Lookup failed** instead of Checking…, for the host and for guests.
- Activity explains every lookup that did not find stats: `DS lookup · Name · failed · HTTP 403` / `not found · HTTP 404` / `network: …` (`ds_report::lookup_explained`). The host line reads `DS lookup for you · Name · <result> · <reason>`.

### Added
- `extras/war3map-autoquit.j` is delivered separately (not in the repo): Direct Strike map change that ends the match for everyone 20 s after the end panel, as if each player pressed Quit. The bot then sees the results screen and rehosts as before.

### Changed
- Version 0.11.0 → 0.11.1.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.

## 0.11.0 — 2026-11-26

### Added
- **Your own stats.** In Play-as-host mode the host's BattleTag is looked up on ds-report once per lobby (`DsCheck::lookup_self`) and shown first in Players and Current Game as "Name (you)". Display only: never filtered, kicked or announced. Activity logs `DS lookup for you · … · <result>` ("not found (HTTP 404/500)" or "lookup failed"), so a broken lookup is obvious.
- `App::own_name`; own stats are kept across new lobbies and game start.
- Tests: `the_hosts_own_lookup_is_shown_but_never_kicked_or_announced`, `the_hosts_own_stats_survive_a_new_lobby_and_the_game_start`, `the_finished_matchs_roster_after_quit_does_not_stop_a_player_host`.

### Fixed
- **Hosting stopped after clicking Quit (likely cause).** After a player-host match the bot releases the lobby, but Warcraft III can still report the finished game's roster. The engine treated it as "an existing lobby is active" and stopped; on reconnect the same roster raised "This lobby belongs to another session", so hosting never resumed. The finished lobby's name is now remembered (`Config::finished_lobby`, not saved) and its roster is ignored by both checks. Any other foreign lobby still stops hosting.

### Changed
- Version 0.10.0 → 0.11.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- The Quit fix matches the symptoms but was not confirmed against a log. If hosting still stops, the last Activity lines show why.
- Direct Strike's in-game VICTORY panel waits for Quit; the bot cannot press it.

## 0.10.0 — 2026-11-26

### Added
- **Current Game panel.** During a match the right-hand Lobby panel becomes "Current Game": every other player with DS level, matches, status and a **Ban** button. The left side no longer duplicates it.
- **Early-leave bans.** The launcher times each match (`Event::MatchEnded`, sent once by `Engine::take_match_ended`). A match shorter than 7 minutes is marked "ended early" (Direct Strike ends the game when someone leaves before 7 minutes). The Last game section then shows a red notice and a **Left early** button per player that bans with the reason "Left the game early".
  - Who left cannot be read from the game's local UI socket, so the host picks the player. If a future protocol log shows an in-game leave message, this can be automated.
- Tests: `the_end_of_a_player_match_is_reported_once`, `a_short_match_is_marked_as_ended_early_and_leavers_get_the_early_reason`, `settings_start_folded_only_when_a_real_map_is_ready`.

### Changed
- **Banned players who rejoin get Warcraft III's native ban** (`BanPlayerFromGameLobby`, `request_ban`) instead of a plain kick. Bans are always saved locally first (`bans.json`); the native ban still falls back to the list if the game ignores it. `W3_NATIVE_BAN=0` restores plain kicks.
- **Host settings start folded** when the profile is ready to host (map file exists, all fields valid), and fold again when hosting stops if still complete. Otherwise they open so you can fix them.
- Version 0.9.1 → 0.10.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Not tested in game. The 7-minute rule is a fixed constant (`EARLY_END_SECONDS`).

## 0.9.1 — 2026-11-26

### Fixed
- **Play-as-host did not leave the results screen and rehost.** The match end is now detected from either signal the game sends: `GameClosed` (arrives just before the results) or `SetGlueScreen SCORE_SCREEN`, in any phase where the lobby is still ours, not only `InGame`. Before, a missed countdown/loading callback (or a reconnect) left the engine outside `InGame`, so the results screen was ignored. Counted once (`Engine::player_match_over`).
- At the end of the results delay the bot closes the results if they are open, even when they appeared after the match was counted (`score_open`), then waits for a menu screen before creating the next lobby (`menu_required`, same as the observer path).
- The Direct Strike map (`war3map.j`) ends every match with `CustomVictoryBJ(p, false, true)` / `EndGame(true)`, i.e. straight to the results screen, which is what the above relies on. Its `"score"` stats go to the game's stat channel, not the local UI socket, so the bot cannot read them.

### Added
- Activity shows `Game screen · <screen> · <bot state>` and `Game event · GameClosed …`, so a stuck end of match can be diagnosed from the Activity page.
- Tests: `a_player_match_that_ended_unnoticed_is_still_closed_and_rehosted`, `results_seen_during_cooldown_are_closed_when_it_ends`; updated `next_lobby_waits_for_score_screen_cooldown_and_fresh_provider` (it expected the results to close instantly, which 0.8.0 changed) and the 0.8.0 rehost test (now waits for a menu).

### Changed
- Version 0.9.0 → 0.9.1 (fix).

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Not tested in game. If it still sticks, the Activity lines show which screen/event the game sent last.

## 0.9.0 — 2026-11-26

### Added
- **Collapsible host settings** on the Hosting page. Profile, map, game name, next number, auto start and the live DS filter sit in one section.
  - Collapsed: map file name plus one summary line (e.g. "Mix Mode DS #5 · Auto start: Full · Filter off") and an **Edit ▾** link.
  - Expanded: the same fields as before, with a **Hide host settings ▴** link on the Profile label row (no extra height, so existing layout and UI tests keep their positions).
  - Collapses automatically when Host succeeds; reopens when hosting stops. Can be toggled any time; the DS filter stays live while expanded.
- Players / In this game / Recent kicks get the freed space (separated by a rule).
- `Message::ToggleHostSettings`, `App::settings_open`, `hosting_view::settings_summary`.
- Tests: `collapsed_settings_summarise_name_start_rule_and_filter`, `host_settings_collapse_on_toggle_and_reopen_when_hosting_stops`.

### Changed
- Version 0.8.0 → 0.9.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- `ui_tests` click positions were not re-measured; the expanded layout should be unchanged except for a rule above Players.

## 0.8.0 — 2026-11-26

### Added
- **Rehost after a match in Play-as-host mode.** When the host's match ends (`SCORE_SCREEN`), the game is counted and the lobby number advances (`Engine::finish_game`). The results stay open for the rehost delay, then the bot sends `ScoreScreenClose` + `InitializeNetProvider` (the observer host's proven return path) and creates the next lobby. Before, player mode ignored the score screen and never rehosted.
  - Clicking Back early skips the wait; no stale `ScoreScreenClose` is sent (`score_close_pending` is cleared on any menu screen).
  - With "Host the next lobby after each match" off, the game still counts and hosting stops; the results screen is left alone.
  - Activity shows "Match finished · next lobby in N s"; status shows the countdown.
- Options: in Play-as-host mode the rehost toggle reads "Host the next lobby after each match" and the delay is labelled "Results screen time (s)", with a hint.
- Tests: `a_player_host_sees_the_results_then_returns_and_hosts_the_next_lobby`, `a_player_host_who_clicks_back_early_is_not_sent_a_stale_close`, `a_player_host_without_rehost_keeps_the_results_and_stops`.

### Changed
- Version 0.7.0 → 0.8.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Not tested in game: that `ScoreScreenClose` closes the results for a player (it is used for the observer host today). If it does not, check `w3-protocol.log` around the match end.

## 0.7.0 — 2026-11-26

### Added
- **Live Direct Strike filter on the Hosting page.** Min level / min matches can be changed at any time, also while hosting; they are sent ~0.5 s after typing as part of `LiveSettings` (new fields `min_ds_level`, `min_ds_matches`). No restart needed.
  - A stricter filter re-checks players already in the lobby (`DsCheck::refilter`) and kicks those who no longer pass, with the usual reason. Relaxing it cancels kicks still queued.
  - Options page: the two minimum fields are no longer locked while hosting. Patch version still applies when hosting starts.
- **Players section** (Hosting page): everyone in the lobby with DS level, matches and status (Passed / Found / Below minimum / Not on W3C / Checking… / No BattleTag).
- **In this game / Last game section** (Hosting page): the players of the running game (lobby is gone once it starts) with level, matches and a **Ban** button each, plus an optional reason box. Bans go to `bans.json`; they take effect in later lobbies. The host is not listed.
- Tests: `a_stricter_live_filter_queues_players_already_in_the_lobby`, `player_rows_show_level_matches_and_filter_status`, `ds_minimums_are_live_settings_and_game_players_stay_listed_with_levels`; `live_settings_change_the_current_lobby_without_recreating_it` also checks the DS minimums.

### Changed
- Lobby rows no longer show the `[Lv. … | …m]` badge (it wrapped over three lines beside long names).
- Game start keeps the DS stats of the game's players instead of clearing them.
- Version 0.6.0 → 0.7.0.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Supersedes the earlier 0.7.0 zip built from a text rendering; this one was made from the real 0.6.0 files.

## 0.6.0 — 2026-11-26

### Added
- **Kick reasons.** Before any kick the bot posts `Removing <player>: <reason>` in lobby chat, and the launcher lists it under **Recent kicks** on the Hosting page (last 8, newest first) and in Activity.
  - Manual Kick: "Kicked by the host". Ban button: "Banned: <reason>". Ban list on rejoin: the saved reason, or "On the ban list".
  - Direct Strike filter: which minimum failed, e.g. "level 3 is below 10 and 40 matches is below 100", or "not found on W3Champions".
  - Vote kick: listed as "Vote kick passed" (chat already announces it).
- `BanList::matching`, `KickTarget::name`, `ds_report::reject_reason`, `hosting::Event::Kicked`.
- Tests: kick reason text, DS reject reasons, recent-kick list, observer setting.

### Fixed
- **Observer slots = 0 in player-host mode** now creates the game with observers off (`settingObservers` 0), so no observer team appears. Before, the game was created with "Full" observers and the bot closed each slot, leaving a column of Closed slots.
- The launcher's own-slot row no longer always says "Observer"; in player-host mode it shows "Host · slot N".

### Changed
- Version 0.5.0 → 0.6.0. `PendingKick` is now a named struct carrying the reason.

### Not verified
- Not compiled or run here (no Rust toolchain). Run `cargo test`.
- Assumed: observers "None" removes the observer team in Warcraft III 3.0 lobbies. Observer slots 1–12 still use "Full" + closing extras.

## 0.5.0 — 2026-11-26

### Added
- **Ban list on the Options page** (`src/launcher/ban_list.rs`).
  - Type any BattleTag (`Name#1234`, or a bare `Name` for every tag) plus an optional reason and click **Ban**. Works while hosting or idle.
  - **Last game's players**: when a game starts, the launcher remembers its human guests. Each can be banned after the match with one click (uses the reason box).
  - The launcher writes `bans.json` directly; a running host re-reads it within ~1 s and removes listed players from the lobby. No new worker messages.
- Test: `manual_and_last_game_bans_are_saved_with_reason_and_remembered`.

### Changed
- Version 0.4.2 → 0.5.0 (new feature).
- CI: moved GitHub Actions to Node 24 versions (`checkout@v6`, `cache@v5`, `upload-artifact@v6`) to clear the Node 20 deprecation warning.
- Ban file location is resolved once at launcher start (`App::ban_file`) and shared with hosting.

### Not verified
- Not compiled or run: the editing environment had no Rust toolchain. Run `cargo test` and check the Options page layout on Windows.
- "Last game's players" is in memory only; it is lost when the launcher closes.
