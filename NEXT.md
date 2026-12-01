# NEXT — ideas and open items

Things discussed but not done yet. Move an item to `CHANGELOG.md` when it ships.
Add new ideas at the bottom of the right section. Keep each item short: what, why, what is needed.

## Needs information first
- **Match results request (`GetGameScore`).** Exact match length, win/loss and scores after Quit. Need a `w3-protocol.log` covering a full match up to the results screen to see the request/reply format.
- **Final W3C scores in the replay.** In a W3C game the final `score`/`team` W3MMD values were missing (the game closed 2–3 s after the end). Check a `LastReplay.w3g` from a game *this bot* hosted; if the scores are there, show them on the Last game card.
- **Auto-quit tuning.** The end-panel detector uses one 640×360 screenshot. Collect Activity "End panel seen · match x / y" scores on SD/HD graphics and other window sizes; adjust `THRESHOLD` or add references if needed.
- **Who left early, live.** The UI socket never reports in-game leaves. The replay covers it after the match; nothing known for during the match.

## Features
- **Whisper banned players** the reason (`SendWhisperMessage`). Optional setting.
- **Advertise the lobby** in a Battle.net chat channel (`SendChatMessage` / `SendChatCommand`).
- **Invite friends** to the lobby (`FriendsSendInvitation`, `FriendsGetFriends`).
- **Report players** through Blizzard (`SendLobbyReport`).
- **Allow players not found on W3C** even when the DS filter is on (option), so a broken ds-report lookup cannot empty lobbies.
- **Keep "Last game" across launcher restarts** (currently in memory only).
- **Warn before quitting mid-match** ("You are in an active game") in the close dialog.
- **Close Battle.net and Warcraft III** together (W3Champions has this action), e.g. as an option on Exit W3.
- **Game session line** (from W3Champions' "Game Session: Lobby / Loading / Running / Ended"): one short state chip in the status bar instead of mixed status text.
- **Seat: check the DS colour layout.** `seat.rs` assumes `availableTeamColors` lists each team's colours. If "Your position" does not move you, send a `w3-protocol.log` from a DS lobby.
- **Background music** (looping track while idle/in lobby). Needs a mixer (PlaySound plays one sound at a time, so music would cut off cues).
- **Auto-login**: declined for now (plain-text password risk; Battle.net login is a web page). If revisited: Windows Credential Manager, and a protocol log of a real sign-in first.

## Warcraft III executable findings (3.0.1.24371)

- **Whisper limitation (player test):** `/w` did not reach non-friends. Automatic join welcomes use lobby chat again, including profiles that previously enabled whisper. Native leads for future friend-only use: `SendWhisperMessage` (`0x280d798`), `SendChatCommand` (`0x280d7b0`), `whisper_outbound`, `whisper_error`. Confirm WebUI payload and recipient-specific results before using these; the legacy CBNET `/w <user> <message>` queue alone does not confirm delivery.
- Other leads from static inspection: `ChatGetChannels` and `SendChatMessage` (channel selection), `GetGameInfo`, `GetGameScore`, `GetLastGameLaunched`, `LoadRecentReplay` (results/replays), and `FriendsGetFriends`, `FriendsSendInvitation`, `FriendsGetInvitations` (verify what kind of invite). `ReportWhisper` was found as a string; `SendLobbyReport` was seen in callback diagnostics, not verified as a WebUI command. Verify payload and behavior before use.

## Maintenance
- **CI actions still `@v4`** in `.github/workflows/*.yml` (Node 20 warning). Move to `checkout@v6`, `cache@v5`, `upload-artifact@v6` (patch bump).
- **README is out of date**: says `ban.txt` (now `bans.json`), game build 3.0.0.24268 vs `Config::default()` 3.0.1.24371, no mention of Play-as-host, DS filter, replays.
- **Remove the temporary protocol logger** (`src/protocol_log.rs`, calls in `src/transport.rs`) when investigation is finished.
- **Long lobby names** may wrap in the Hosting status bar at 1000 px; shorten with "…".

## Match history

- To transfer usage and matches, close the launcher and copy `history.sqlite3` from the active data directory. Existing `bans.json` is separate. History is collected from v0.31.0 onwards; no backfill. Future options: weekly summary and export.

## Direct Strike map updater and W3C-style rules

- v0.34.0 adds a dismissible popup for newer listed Direct Strike builds. Automatic checks remember the W3Champions map folder and never download or change maps. DS Report's release and patch-note feeds provide metadata, not trusted download URLs or expected hashes. Before adding downloads, verify the W3Champions manifest, cache path layout and integrity data. Never put modified copies in the W3Champions cache.

- Direct Strike only. Identify the selected local `.w3x` version from the map's metadata, compare it against a maintainer-approved release source for the same variant, and show both versions. Do not equate the W3Champions stats patch with the map version.
- Offer an explicit download, stage it separately, verify its hash where available and open the MPQ archive before exposing it as a selectable map. Keep the current map and settings intact on any failure.
- With the exact rules and permission to modify the map confirmed, patch only `war3map.j` in a separately named copy. Check the original file hash and expected script anchors before editing. Reject a version we do not recognise, validate the revised JASS, and test the copy in a private lobby before selecting it for hosting. Never overwrite the original or publish the modified map automatically.
- Inputs needed: trusted map release source, example `.w3x`, and the exact W3C-style gameplay changes to apply. Keep lobby-only rules in the bot where possible.

## Direct Strike W3C-mode patch

- Done by hand for 6.5.13f; details, exact code and a reference patcher in `tools/ds-w3c-patch/` (no need to re-share the map). Next: port the patcher to Rust as a separate `ds-w3c-patch` binary in this repo, and offer "Make W3C copy" from the map-update popup. It must refuse when the expected code blocks are not found.
- Map download (v0.43.0): W3Champions public routes, confirmed by the user's browser and W3C's website code (`src/services/MapsService.ts`, `src/store/ranking/types.ts`): `GET website-backend.w3champions.com/api/ladder/active-modes` (mode 1101 "Direct Strike 3v3", map name "Direct Strike", path `W3Champions/5335_Direct Strike 6.5.13f.w3x`) and `GET update-service.w3champions.com/api/maps/download?mapPath=<path>`. Not an official API: if it changes, the bot reports it and nothing is saved. Other W3C map routes (files, checksums) need admin login and are not used.

## Bans

- `bans.json` is the only lasting ban; Options → Ban list can search and unban. Warcraft III's native lobby ban (`BanPlayerFromGameLobby`) reportedly lasts only for that lobby session (player report, not verified by us), so removing a player from `bans.json` lets them join the next lobby. Bans deliberately stay in JSON rather than SQLite: the hosting worker re-reads the file every second and it stays hand-editable.

## Chat colours

- v0.39.0 sends Warcraft III colour codes (`|cffRRGGBB…|r`) in the welcome and, optionally, in your own chat. Players report codes pasted into lobby chat show as colours; still to confirm for messages sent through the bot's UI socket (`SendGameChatMessage`). If raw codes show, consider an option that strips colours before sending.
- Message length: the real Warcraft III lobby chat limit is not confirmed (reports range 120–255). v0.40.0 makes it a setting ("Max characters per message", default 240) and lets the welcome continue in up to 3 messages.
