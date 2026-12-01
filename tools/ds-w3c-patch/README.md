# Direct Strike W3C-mode patch (reference)

The bot does this itself since v0.44.0 (`src/w3c_patch.rs`, Get W3C copy). This Python
version is kept as a reference and for manual use.

Verified on **Direct Strike 6.5.13f** (Hive / DS Report build `5Direct Strike 6_5_13f`,
76,666,124 bytes, JASS script `war3map.j`, 1,378,381 bytes). Not yet tested in a live game.

## What the map does

`war3map.j` has a global `boolean Tn= false` = "this is a W3Champions match". It is
switched on 0 s after start, only when player slot 23 is named `FLO` (the W3C host):

```jass
function EFa takes nothing returns nothing
if GetPlayerName(Player(23)) == "FLO" then
set Tn=true
endif
endfunction
```

`Tn == true` turns on: W3C victory/defeat results, `-draw` and Fast Finish, team layout
1/3/5 vs 2/4/6, W3C replay behaviour, and **a 6-player check**:

```jass
function KFa takes nothing returns nothing
if Tn == true and GFa() != 6 then
call HFa()          // "does not have 6 players", game ends after 10 s
endif
endfunction
```

## The patch

| Copy | Change |
|---|---|
| `<map> W3C.w3x` | `EFa` body becomes `set Tn=true` (FLO check removed) |
| `<map> W3C any-size.w3x` | same, and `KFa` becomes empty (no 6-player end) |

The patcher matches these exact byte blocks (CRLF line endings). If a new map version
renames the functions/variables (the script is name-optimised, names like `EFa`, `Tn`
change between builds) or switches to Lua (`war3map.lua`), it **refuses** instead of
guessing. Then re-find the blocks by searching `== "FLO"` and `does not have 6 players`.

## How the MPQ is rewritten

- Map archive: MPQ v1, sector size 131072, hash table 32768 entries, 2071 blocks, no
  `(listfile)` contents, no `(attributes)`, no `(signature)`. Files are zlib-compressed
  (`0x80000200`), not encrypted; `war3map.j` is block 1.
- The new `war3map.j` is zlib-compressed into sectors and appended after the original
  file data; the hash table is copied unchanged; the block table entry for `war3map.j`
  is updated and the block table re-encrypted; the header's table offsets and archive
  size are updated. Every other file is byte-identical (checked after writing).

## Usage

```
python tools/ds-w3c-patch/patch.py "C:\...\Direct Strike 6.5.13f.w3x"            # W3C
python tools/ds-w3c-patch/patch.py "C:\...\Direct Strike 6.5.13f.w3x" --any-size # W3C any-size
```

The copy is written next to the source. Keep modified copies out of the W3Champions map
folder. Modified maps are for your own hosted games; sharing them needs the author's OK.
