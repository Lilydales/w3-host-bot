# GHost Reforged
<img width="1902" height="991" alt="image" src="https://github.com/user-attachments/assets/a56be96f-1b80-40b5-98ec-f4e55f20fde3" />

A Warcraft III auto-host for Windows, written in Rust, with extra support for **Direct Strike**. One `.exe`, nothing else to install.

## Install

- **Installer (recommended):** [GHost-Reforged-Setup-x64.exe](https://github.com/Lilydales/w3-host-bot/releases/latest/download/GHost-Reforged-Setup-x64.exe) adds a Start menu shortcut. Docs go in a `GHost Reforged docs` subfolder.
- **Portable:** [ghost-reforged.exe](https://github.com/Lilydales/w3-host-bot/releases/latest/download/ghost-reforged.exe). Run it from any folder.
- **PowerShell:** `irm https://github.com/Lilydales/w3-host-bot/releases/latest/download/install.ps1 | iex`

Windows 10/11, 64-bit, no administrator rights. The bot checks this repo's releases every minute and offers **Update now**. If you approve during a match, it installs after the match and resumes hosting.

## Quick start

1. Sign in to Battle.net.
2. Choose a map (`Documents\Warcraft III\Maps`) and a game name such as `Mix Mode DS #{n}` (`{n}` counts up for each lobby).
3. Click **Host**. The bot launches the game if needed, creates the lobby and starts it when full (or at your minimum player count). **Force start** starts now.

Turn on **Play as host** (Options → Hosting) to take a player slot yourself; otherwise the bot uses an observer slot. **Stop Hosting** closes the lobby; **Stop hosting after this match** finishes the current game first. Closing the window asks whether to minimise to the tray or quit. Only one copy runs at a time.

## Main features

| Area | What it does |
|---|---|
| Lobby | Team 1 / Team 2 view on Direct Strike, player colours, lobby chat (read and send), the map's preview picture, kick and ban buttons |
| Welcome | Your own welcome message, split into up to 3 chat messages, sent before auto-start (`#{playername}`, `#{level}`, `#{matches}`). Direct Strike maps only by default |
| Game list | **Game list** tab beside Lobby on the Hosting page: the custom game list from wc3stats.com (works with Warcraft III closed), with a count of rooms for your map (any version, and short names like "ds") |
| Joining | **Join** button on a room, and **Auto-join**: joins the fullest matching room with a free slot while you are not in a lobby or match. Starts Warcraft III through Battle.net if needed. Off while hosting. When you are not hosting and the game sits idle at the menu or results screen, a countdown popup closes it (Options → Hosting) |
| wc3stats upload | On by default (**Options → App**): after the bot reads a match replay it uploads it once to wc3stats.com (public game page, map leaderboard, player profiles) |
| Replay catch-up | A match whose replay was not read (bot stopped, updated or closed first) is completed automatically later from the replay folders: when the bot opens, after hosting stops and every 10 minutes |
| Game name | Counter digits for `{n}` (default 2, then back to 1), characters left out of 31, and per-part colours with a live preview |
| Errors | **History → Errors**: problems kept in the History database (replay not read, upload refused, join failed, game list unreachable, hosting stopped with an error) |
| Room alerts | Type keywords (e.g. `ds, direct strike`) and get a Windows notification and sound when a **new** room matches. Rooms already open are never announced |
| List refresh | Optional: when the lobby is quiet, close and reopen the last empty slot so the game lists it again. Never touches a player's slot |
| Your seat | Direct Strike: keep the map default, pick a colour, or Random for each lobby |
| Direct Strike filter | Kick players below a W3Champions level or match count |
| Early leavers | After each match the replay is read. The **first** player who left before the limit is banned automatically (reason "Left the game early (m:ss)") |
| Ban list | `bans.json`, managed in **Options → Ban list** (search, Unban). Changes apply within a second |
| History | Local SQLite database of matches, rosters, early-leave bans, games played with each player and daily play time. **Import replays…** adds missed matches without duplicates |
| DS levels | Every player's Direct Strike level, read from the save data in the replay, also for players not on W3Champions |
| Map updates | Checks for new Direct Strike versions, downloads them from W3Champions into your W3C map folder, and can make a **W3C copy** (W3C rules for your own games) |
| Sounds | Short cues for join, leave, chat, start and end. Replace the files in `%LOCALAPPDATA%\GHostReforged\sounds` |
| Profiles | Each profile keeps its own map, game name, welcome, commands and options |

## Chat commands

Players can type these in the lobby. Each can be turned off in **Options → Chat commands**.

| Command | What it does |
|---|---|
| `!votestart` / `!votecancel` | Start with a majority vote / cancel it |
| `!votekick name` | Start a vote to kick a player |
| `!yes` | Join the active vote |
| `!status` | What the lobby is waiting for |
| `!players`, `!from [name]`, `!map` | Players, Battle.net regions, the map |
| `!color color` | Change colour when the map allows it |
| `!stats [name]` | Games started here, first and last seen |
| `!help [command]` | Enabled commands, or details for one |

## Where things are saved

| File | Location |
|---|---|
| Profiles, History (`history.sqlite3`), sounds, settings | `%LOCALAPPDATA%\GHostReforged` |
| Ban list `bans.json` | Next to the program (or the data folder if that is not writable). The path is shown in Activity |
| Activity log | `logs\hosting.log` (local time, capped at 2 MB) |
| W3C copies of Direct Strike | `Documents\Warcraft III\Maps\GHost W3C` (originals are never changed) |

## How it works

The bot talks to Warcraft III through the game's own local interface (the same one its menus use) to create the lobby, chat, move slots, kick and start. After a match it reads the replay file. It never reads or changes the game's memory and does nothing during a match except what you click (**Leave game**, **Exit W3**).

Not verified or known limits:

- Lobby chat ignores colour codes sent by the bot, so messages are plain text.
- Whispers only reach Battle.net friends, so welcomes use lobby chat.
- Warcraft III's own ban lasts for that lobby only; `bans.json` is the ban that carries over.
- Joining uses the game's own "join by game name" command; it has been tested in unit tests only so far. Every answer from the game is shown in Recent activity.
- The game list and room alerts depend on wc3stats.com. If it is down, the tab says so and keeps the last list.
- W3Champions map links are internal, not a public API. If they change, the bot shows a warning.

## For developers

Build: `powershell -File packaging/windows/build.ps1 -Setup` (Rust and the Visual Studio C++ build tools). Tests: `cargo test`. GitHub Actions builds and publishes releases.

- `CHANGELOG.md`: what changed in each version. `NEXT.md`: ideas and open items.
- `tools/ds-w3c-patch`, `tools/ds-level`: Python reference versions of the W3C patch and the DS level decoder (the bot does both in Rust).
- Diagnostics: set `W3_PROTOCOL_LOG=1` to log the game interface traffic to `w3-protocol.log` (off by default, compact, capped at 5 MB, secrets redacted). `W3_NATIVE_BAN=0` sends a plain kick instead of Warcraft III's lobby ban.

This is a fork of [shideneyu/ghost-reforged](https://github.com/shideneyu/ghost-reforged) (Apache 2.0). See `LICENSE` and `NOTICE`.
