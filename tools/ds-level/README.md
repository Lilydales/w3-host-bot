# Direct Strike profile level from a replay (reference)

Worked out on **Direct Strike 6.5.13f** with a real replay (`replay_report_26083`).
Built into the bot in v0.46.0 (`src/ds_level.rs`); the levels below were confirmed
against the in-game end panel.

## Where the level comes from

Each player's progress is a save file on their own PC. At game start the map sends it
to everyone with `BlzSendSyncData`: an empty `"LoadDataHeader"` per chunk, then the
chunks as `"LoadData"`. These sync actions are recorded in the replay (action block
`0x77` inside each player's command data), so **every player's save is in the replay**,
W3Champions or not.

## Decoding (war3map.j, functions `tDa`, `XX`, `Kia`, `zZa`)

1. Join the player's `LoadData` chunks in order.
2. Substitution cipher: character *i* is looked up in `gE[i % 10]` and replaced by the
   character at the same index of `fE` (both strings are in `decode.py`).
3. The result is a JSON-like map: `{'0':<StringHash(name)>, '2':{…}, '3':{'0':…,'4':…},
   '4':<currency>, '5':[…], '6':[…], '7':…}`.
4. **Profile XP = sum of `'3'` values `'0'..'4'`** (`zZa`, key `uD = 3`, `by = 4`).
5. **Level = number of thresholds reached** (`Kia`): `mT = 0, 100, 300, 1000`, then
   `mT[n] = mT[n-1] + 35 × (n + 100)` for n ≤ 1000 (`XB`). This is the number the map
   shows in the end-panel level column (`hT[...]`).
6. Key `'0'` is `StringHash(player name)`; the map resets stats if it does not match.

## Result on the sample replay

| Player | XP | Level |
|---|---|---|
| Amme#21866 | 895,499 | 149 |
| guccimane27#2369 | 797,700 | 137 |
| Dainis#21981 | 1,108,040 | 172 |
| Albatros#2470 | 968,072 | 157 |
| IceMaN#24239 | 110,300 | 30 |
| L0v31yC0rn#1238 | 14,025,972 | 801 |

## Caveats

- The cipher strings, key numbers and level formula are map data and may change in a
  new map version. Re-check `fE`/`gE` (search `set gE[0]=`) and `Kia`/`zZa`.
- Unknown keys (`'2'`, `'4'`–`'7'`) are left alone.
- Usage: `python tools/ds-level/decode.py LastReplay.w3g`
