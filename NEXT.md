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
- **Ban list manager**: list, search and unban from the Options page (today: edit `bans.json`).
- **Keep "Last game" across launcher restarts** (currently in memory only).
- **Warn before quitting mid-match** ("You are in an active game") in the close dialog.
- **Close Battle.net and Warcraft III** together (W3Champions has this action), e.g. as an option on Exit W3.
- **Game session line** (from W3Champions' "Game Session: Lobby / Loading / Running / Ended"): one short state chip in the status bar instead of mixed status text.
- **Seat: check the DS colour layout.** `seat.rs` assumes `availableTeamColors` lists each team's colours. If "Your position" does not move you, send a `w3-protocol.log` from a DS lobby.
- **Background music** (looping track while idle/in lobby). Needs a mixer (PlaySound plays one sound at a time, so music would cut off cues).
- **Auto-login**: declined for now (plain-text password risk; Battle.net login is a web page). If revisited: Windows Credential Manager, and a protocol log of a real sign-in first.

## Warcraft III executable findings (2026-11-29)

Source: static inspection of the x64 `Warcraft III.exe` (Windows file/product version `3.0.1.24371`, uploaded as `Warcraft III - Copy.txt`). SHA-256: `eb39ab298ae1d84d307aba4d400f2a7dbda2900a46964bb28aeba592f45fa97a`. The executable was not run. Offsets below are hexadecimal **file offsets for this exact binary**, not runtime addresses. Names are clues, not a verified API contract.

| Lead | Evidence | What to verify before wiring it up |
| --- | --- | --- |
| **Private join welcome** | `SendWhisperMessage` (`0x280d798`) is distinct from `SendGameChatMessage` (`0x280d780`). Also found `whisper_inbound`, `whisper_outbound`, `whisper_error`, and `CChatCallbacks::InternalOnSendWhisperResult`. | Inspect or capture one legitimate native whisper in a private lobby. Confirm exact payload, recipient identifier/type and whether a non-friend joiner can receive it. Nearby `target`, `auroraId`, and `CHAT_USER_NOT_FRIEND` strings are not proof that the whisper handler uses those fields or enforces a friends-only rule. |
| **Channel chat** | `ChatGetChannels` (`0x280d750`), `SendChatMessage` (`0x280d760`), `SendChatCommand` (`0x280d7b0`). | Verify channel selection and command payloads before adding opt-in lobby announcements. Do not treat slash commands in public lobby chat as a verified whisper path. |
| **Match results and replay** | `GetGameInfo` (`0x2808350`), `GetGameScore` (`0x2808378`), `GetLastGameLaunched` (`0x28083b0`), `LoadRecentReplay` (`0x2808410`). | Verify request/reply shapes, when scores are ready, and whether replay lookup can identify the just-finished match. Do not assume `LoadRecentReplay` returns a file path; it may open playback. |
| **Friends and invites** | `FriendsSendInvitation` (`0x2808250`), `FriendsGetFriends` (`0x28082d0`), `FriendsGetInvitations` (`0x28082a0`). | Check whether `FriendsSendInvitation` is a friend request or a game invitation before putting it behind a lobby button. |
| **Reporting** | `ReportWhisper` (`0x2808a68`) is a standalone string. `SendLobbyReport` was seen in `CPlayerReportingV3Callbacks::SendLobbyReport` diagnostics, not verified as a WebUI command by this scan. | Keep these as investigation leads, not automatic actions. |

**Whisper acceptance test:** send a harmless marker through the native game UI in a private lobby with a consenting non-friend and a third participant; verify only the intended recipient gets it. Keep only the redacted request/result shape if available. The bot's protocol log may see results but not the UI-originated request. If implemented later, preserve the custom welcome and optional level line, use private delivery for both in whisper mode, and skip delivery if there is no verified target. Never fall back to public chat in whisper mode. Current welcome behavior is unchanged.

## Maintenance
- **CI actions still `@v4`** in `.github/workflows/*.yml` (Node 20 warning). Move to `checkout@v6`, `cache@v5`, `upload-artifact@v6` (patch bump).
- **README is out of date**: says `ban.txt` (now `bans.json`), game build 3.0.0.24268 vs `Config::default()` 3.0.1.24371, no mention of Play-as-host, DS filter, replays.
- **Remove the temporary protocol logger** (`src/protocol_log.rs`, calls in `src/transport.rs`) when investigation is finished.
- **Long lobby names** may wrap in the Hosting status bar at 1000 px; shorten with "…".
