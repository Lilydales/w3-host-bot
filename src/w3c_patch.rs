//! Makes a "W3C mode" copy of a Direct Strike map for your own hosted games.
//!
//! Direct Strike turns on its W3Champions rules (results, `-draw`, Fast Finish, team
//! layout) only when player slot 24 is named "FLO" (the W3C host):
//!
//! ```jass
//! if GetPlayerName(Player(23)) == "FLO" then
//! set Tn=true
//! endif
//! ```
//!
//! The patch keeps `set Tn=true` and drops the check. Optionally it also drops the W3C
//! "this match does not have 6 players, the game ends in 10 seconds" rule:
//!
//! ```jass
//! if Tn == true and GFa() != 6 then
//! call HFa()
//! endif
//! ```
//!
//! Function and variable names are generated and change between map versions, so the
//! code is matched by shape, not by name. If the shape is not found exactly once the
//! patch refuses instead of guessing. Details: `tools/ds-w3c-patch/README.md`.
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use std::{
    io::{Read, Write},
    path::Path,
    sync::OnceLock,
};

const SCRIPT: &str = "war3map.j";
const EXISTS: u32 = 0x8000_0000;
const COMPRESS: u32 = 0x0000_0200;
const EMPTY: u32 = 0xFFFF_FFFF;
const DELETED: u32 = 0xFFFF_FFFE;

// ---------- JASS ----------

/// One line without its line ending.
fn bare(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

fn ident(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Applies the W3C-mode patch to the map script. `keep_six` keeps the 6-player rule.
pub fn patch_script(script: &str, keep_six: bool) -> Result<String, String> {
    let lines: Vec<&str> = script.split_inclusive('\n').collect();
    // 1. The FLO check.
    let flo: Vec<usize> = (0..lines.len())
        .filter(|&i| bare(lines[i]).trim() == "if GetPlayerName(Player(23)) == \"FLO\" then")
        .collect();
    let &[at] = flo.as_slice() else {
        return Err(format!(
            "The W3C check (Player 24 named \"FLO\") was found {} times instead of once; \
             this map version is not supported yet.",
            flo.len()
        ));
    };
    let variable = lines
        .get(at + 1)
        .and_then(|line| bare(line).trim().strip_prefix("set "))
        .and_then(|rest| rest.strip_suffix("=true"))
        .filter(|name| ident(name))
        .ok_or("The W3C check does not set a true/false switch as expected.")?
        .to_owned();
    if lines.get(at + 2).map(|line| bare(line).trim()) != Some("endif") {
        return Err("The W3C check is not a simple if … endif block.".into());
    }
    let mut drop = vec![at, at + 2];
    // 2. The 6-player rule.
    if !keep_six {
        let prefix = format!("if {variable} == true and ");
        let six: Vec<usize> = (0..lines.len())
            .filter(|&i| {
                let line = bare(lines[i]).trim();
                line.strip_prefix(&prefix)
                    .and_then(|rest| rest.strip_suffix("() != 6 then"))
                    .is_some_and(ident)
                    && lines.get(i + 1).is_some_and(|next| {
                        bare(next)
                            .trim()
                            .strip_prefix("call ")
                            .and_then(|rest| rest.strip_suffix("()"))
                            .is_some_and(ident)
                    })
                    && lines.get(i + 2).map(|end| bare(end).trim()) == Some("endif")
            })
            .collect();
        let &[at] = six.as_slice() else {
            return Err(format!(
                "The W3C 6-player rule was found {} times instead of once; \
                 make the copy with \"Keep the 6-player rule\" on, or wait for an update.",
                six.len()
            ));
        };
        drop.extend([at, at + 1, at + 2]);
    }
    Ok(lines
        .iter()
        .enumerate()
        .filter(|(i, _)| !drop.contains(i))
        .map(|(_, line)| *line)
        .collect())
}

// ---------- MPQ ----------

fn crypt_table() -> &'static [u32; 0x500] {
    static TABLE: OnceLock<[u32; 0x500]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0u32; 0x500];
        let mut seed: u32 = 0x0010_0001;
        for i in 0..0x100 {
            let mut index = i;
            for _ in 0..5 {
                seed = (seed * 125 + 3) % 0x2A_AAAB;
                let high = (seed & 0xFFFF) << 16;
                seed = (seed * 125 + 3) % 0x2A_AAAB;
                table[index] = high | (seed & 0xFFFF);
                index += 0x100;
            }
        }
        table
    })
}

fn hash(name: &str, kind: u32) -> u32 {
    let table = crypt_table();
    let (mut seed1, mut seed2): (u32, u32) = (0x7FED_7FED, 0xEEEE_EEEE);
    for byte in name.bytes() {
        let c = u32::from(byte.to_ascii_uppercase());
        seed1 = table[((kind << 8) + c) as usize] ^ seed1.wrapping_add(seed2);
        seed2 = c
            .wrapping_add(seed1)
            .wrapping_add(seed2)
            .wrapping_add(seed2 << 5)
            .wrapping_add(3);
    }
    seed1
}

fn decrypt(words: &mut [u32], mut key: u32) {
    let table = crypt_table();
    let mut seed: u32 = 0xEEEE_EEEE;
    for word in words {
        seed = seed.wrapping_add(table[0x400 + (key & 0xFF) as usize]);
        let value = *word ^ key.wrapping_add(seed);
        key = ((!key << 0x15).wrapping_add(0x1111_1111)) | (key >> 0x0B);
        seed = value.wrapping_add(seed).wrapping_add(seed << 5).wrapping_add(3);
        *word = value;
    }
}

fn encrypt(words: &mut [u32], mut key: u32) {
    let table = crypt_table();
    let mut seed: u32 = 0xEEEE_EEEE;
    for word in words {
        seed = seed.wrapping_add(table[0x400 + (key & 0xFF) as usize]);
        let value = *word;
        *word = value ^ key.wrapping_add(seed);
        key = ((!key << 0x15).wrapping_add(0x1111_1111)) | (key >> 0x0B);
        seed = value.wrapping_add(seed).wrapping_add(seed << 5).wrapping_add(3);
    }
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn u32_at(data: &[u8], at: usize) -> Result<u32, String> {
    data.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "The map archive is truncated.".to_owned())
}

struct Archive {
    base: usize,
    header_size: u32,
    version: u16,
    sector: usize,
    hash_pos: usize,
    block_pos: usize,
    hash_count: usize,
    /// Decrypted hash table, 4 words per entry.
    hashes: Vec<u32>,
    /// Decrypted block table, 4 words per entry: offset, packed, size, flags.
    blocks: Vec<u32>,
}

fn open(data: &[u8]) -> Result<Archive, String> {
    open_with(data, true)
}

/// `strict`: refuse archives the patcher cannot rewrite safely (extra data after the
/// archive). Reading a single file (map preview) does not need that.
fn open_with(data: &[u8], strict: bool) -> Result<Archive, String> {
    // The MPQ header is at 0 or after a 512-byte map header, on a 512-byte boundary.
    let base = (0..data.len().min(1 << 20))
        .step_by(512)
        .find(|&at| data[at..].starts_with(b"MPQ\x1a"))
        .ok_or("Not a Warcraft III map (no MPQ archive found).")?;
    if data.len() < base + 32 {
        return Err("The map archive is truncated.".into());
    }
    let header_size = u32_at(data, base + 4)?;
    let archive_size = u32_at(data, base + 8)? as usize;
    let version = u16::from_le_bytes([data[base + 12], data[base + 13]]);
    let shift = u16::from_le_bytes([data[base + 14], data[base + 15]]);
    if version > 1 || shift > 16 {
        return Err("This map archive format is not supported.".into());
    }
    if version == 1 && header_size >= 44 {
        let high = data.get(base + 32..base + 44).ok_or("The map archive is truncated.")?;
        if high.iter().any(|&b| b != 0) {
            return Err("This map archive is too large to patch.".into());
        }
    }
    if strict && base + archive_size != data.len() {
        return Err("The map has extra data after its archive; not patched.".into());
    }
    let hash_pos = u32_at(data, base + 16)? as usize;
    let block_pos = u32_at(data, base + 20)? as usize;
    let hash_count = u32_at(data, base + 24)? as usize;
    let block_count = u32_at(data, base + 28)? as usize;
    let table = |pos: usize, count: usize, key: &str| -> Result<Vec<u32>, String> {
        let start = base + pos;
        let raw = data
            .get(start..start + count * 16)
            .ok_or("The map archive tables are damaged.")?;
        let mut table = words(raw);
        decrypt(&mut table, hash(key, 3));
        Ok(table)
    };
    Ok(Archive {
        base,
        header_size,
        version,
        sector: 512usize << shift,
        hash_pos,
        block_pos,
        hash_count,
        hashes: table(hash_pos, hash_count, "(hash table)")?,
        blocks: table(block_pos, block_count, "(block table)")?,
    })
}

impl Archive {
    fn block_of(&self, name: &str) -> Option<usize> {
        let (a, b) = (hash(name, 1), hash(name, 2));
        let count = self.hash_count;
        let start = hash(name, 0) as usize % count;
        for step in 0..count {
            let entry = &self.hashes[(start + step) % count * 4..][..4];
            match entry[3] {
                EMPTY => return None,
                DELETED => continue,
                index if entry[0] == a && entry[1] == b && (index as usize) * 4 < self.blocks.len() => {
                    return Some(index as usize);
                }
                _ => {}
            }
        }
        None
    }

    fn read(&self, data: &[u8], name: &str) -> Result<(usize, Vec<u8>), String> {
        let index = self.block_of(name).ok_or_else(|| format!("The map has no {name}."))?;
        let &[offset, packed, size, flags] = &self.blocks[index * 4..index * 4 + 4] else {
            return Err("The map archive is damaged.".into());
        };
        if flags != EXISTS | COMPRESS {
            return Err(format!("{name} is stored in a way this patcher does not support."));
        }
        let start = self.base + offset as usize;
        let raw = data
            .get(start..start + packed as usize)
            .ok_or("The map archive is damaged.")?;
        let size = size as usize;
        let count = size.div_ceil(self.sector);
        let table: Vec<usize> = (0..=count)
            .map(|i| u32_at(raw, i * 4).map(|v| v as usize))
            .collect::<Result<_, _>>()?;
        let mut out = Vec::with_capacity(size);
        for i in 0..count {
            let piece = raw
                .get(table[i]..table[i + 1])
                .ok_or("The map archive is damaged.")?;
            let expected = self.sector.min(size - i * self.sector);
            if piece.len() == expected {
                out.extend_from_slice(piece);
            } else if piece.first() == Some(&0x02) {
                let mut sector = Vec::with_capacity(expected);
                ZlibDecoder::new(&piece[1..])
                    .read_to_end(&mut sector)
                    .map_err(|_| "The map script could not be unpacked.")?;
                if sector.len() != expected {
                    return Err("The map script could not be unpacked.".into());
                }
                out.extend_from_slice(&sector);
            } else {
                return Err(format!("{name} uses a compression this patcher does not support."));
            }
        }
        Ok((index, out))
    }
}

/// Reads one file from a map archive (for example its preview image). Supports the
/// storage Warcraft III maps use: zlib-compressed sectors, single-unit and uncompressed
/// files. Encrypted or otherwise compressed files are reported as unsupported.
pub fn read_member(data: &[u8], name: &str) -> Result<Vec<u8>, String> {
    const SINGLE_UNIT: u32 = 0x0100_0000;
    const ENCRYPTED: u32 = 0x0001_0000;
    let archive = open_with(data, false)?;
    let index = archive.block_of(name).ok_or_else(|| format!("The map has no {name}."))?;
    let &[offset, packed, size, flags] = &archive.blocks[index * 4..index * 4 + 4] else {
        return Err("The map archive is damaged.".into());
    };
    if flags & EXISTS == 0 || flags & ENCRYPTED != 0 {
        return Err(format!("{name} is stored in a way that cannot be read."));
    }
    if flags & COMPRESS != 0 && flags & SINGLE_UNIT == 0 {
        if flags != EXISTS | COMPRESS {
            return Err(format!("{name} is stored in a way that cannot be read."));
        }
        return archive.read(data, name).map(|(_, bytes)| bytes);
    }
    let start = archive.base + offset as usize;
    let raw = data
        .get(start..start + packed as usize)
        .ok_or("The map archive is damaged.")?;
    let size = size as usize;
    if flags & COMPRESS == 0 || raw.len() >= size {
        return raw.get(..size).map(<[u8]>::to_vec).ok_or_else(|| "The map archive is damaged.".into());
    }
    if raw.first() != Some(&0x02) {
        return Err(format!("{name} uses a compression that cannot be read."));
    }
    let mut out = Vec::with_capacity(size);
    ZlibDecoder::new(&raw[1..])
        .read_to_end(&mut out)
        .map_err(|_| format!("{name} could not be unpacked."))?;
    if out.len() != size {
        return Err(format!("{name} could not be unpacked."));
    }
    Ok(out)
}

/// Packs a file the way the original is stored: sector offset table, then each sector
/// zlib-compressed (marker 0x02) unless that does not make it smaller.
fn pack(content: &[u8], sector: usize) -> Vec<u8> {
    let count = content.len().div_ceil(sector);
    let mut sectors = Vec::with_capacity(count);
    for chunk in content.chunks(sector) {
        let mut encoder = ZlibEncoder::new(vec![0x02], Compression::best());
        let packed = encoder
            .write_all(chunk)
            .and_then(|()| encoder.finish())
            .unwrap_or_default();
        sectors.push(if !packed.is_empty() && packed.len() < chunk.len() { packed } else { chunk.to_vec() });
    }
    let mut offset = (count + 1) * 4;
    let mut out = Vec::new();
    let mut table = vec![offset as u32];
    for piece in &sectors {
        offset += piece.len();
        table.push(offset as u32);
    }
    out.extend(bytes(&table));
    for piece in sectors {
        out.extend(piece);
    }
    out
}

/// Returns a copy of the map archive with `war3map.j` patched. Every other file is
/// left byte-for-byte as it was; the result is checked by reading it back.
pub fn patch_map(data: &[u8], keep_six: bool) -> Result<Vec<u8>, String> {
    let archive = open(data)?;
    let (index, script) = archive.read(data, SCRIPT)?;
    let text = String::from_utf8(script).map_err(|_| "The map script is not plain text.")?;
    let patched = patch_script(&text, keep_six)?;
    let packed = pack(patched.as_bytes(), archive.sector);
    // New script after the old archive; tables after that. Old tables become unused.
    let file_pos = data.len() - archive.base;
    let hash_pos = file_pos + packed.len();
    let block_pos = hash_pos + archive.hash_count * 16;
    let mut blocks = archive.blocks.clone();
    blocks[index * 4] = file_pos as u32;
    blocks[index * 4 + 1] = packed.len() as u32;
    blocks[index * 4 + 2] = patched.len() as u32;
    blocks[index * 4 + 3] = EXISTS | COMPRESS;
    let mut hashes = archive.hashes.clone();
    encrypt(&mut hashes, hash("(hash table)", 3));
    encrypt(&mut blocks, hash("(block table)", 3));
    let total = block_pos + blocks.len() * 4;
    if total > u32::MAX as usize {
        return Err("The patched map would be too large.".into());
    }
    let mut out = data.to_vec();
    out.extend(packed);
    out.extend(bytes(&hashes));
    out.extend(bytes(&blocks));
    let header = archive.base;
    out[header + 8..header + 12].copy_from_slice(&(total as u32).to_le_bytes());
    out[header + 16..header + 20].copy_from_slice(&(hash_pos as u32).to_le_bytes());
    out[header + 20..header + 24].copy_from_slice(&(block_pos as u32).to_le_bytes());
    let _ = (archive.header_size, archive.version, archive.hash_pos, archive.block_pos);
    // Read the result back before anything is written to disk.
    let check = open(&out)?;
    let (_, again) = check.read(&out, SCRIPT)?;
    if again != patched.as_bytes() || check.blocks.len() != archive.blocks.len() {
        return Err("The patched map failed its self-check; nothing was saved.".into());
    }
    for (i, (old, new)) in archive.blocks.chunks(4).zip(check.blocks.chunks(4)).enumerate() {
        if i != index && old != new {
            return Err("The patched map failed its self-check; nothing was saved.".into());
        }
    }
    Ok(out)
}

/// Patches `source` into a new file `target` (never overwrites; temp file + rename).
pub fn patch_file(source: &Path, target: &Path, keep_six: bool) -> Result<(), String> {
    let data = std::fs::read(source).map_err(|e| format!("Cannot read the map: {e}"))?;
    let out = patch_map(&data, keep_six)?;
    let folder = target.parent().ok_or("Invalid output folder.")?;
    std::fs::create_dir_all(folder).map_err(|e| format!("Cannot create {}: {e}", folder.display()))?;
    let mut file = tempfile::Builder::new()
        .prefix(".ghost-patch-")
        .tempfile_in(folder)
        .map_err(|e| format!("Cannot write to {}: {e}", folder.display()))?;
    file.write_all(&out).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    file.persist_noclobber(target)
        .map_err(|e| format!("Could not save the W3C copy: {}", e.error))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT_TEXT: &str = "globals\r\nboolean Tn= false\r\nendglobals\r\n\
        function EFa takes nothing returns nothing\r\n\
        if GetPlayerName(Player(23)) == \"FLO\" then\r\n\
        set Tn=true\r\n\
        endif\r\n\
        endfunction\r\n\
        function KFa takes nothing returns nothing\r\n\
        if Tn == true and GFa() != 6 then\r\n\
        call HFa()\r\n\
        endif\r\n\
        endfunction\r\n";

    #[test]
    fn script_patch_removes_only_the_checks() {
        let w3c = patch_script(SCRIPT_TEXT, true).unwrap();
        assert!(!w3c.contains("\"FLO\""));
        assert!(w3c.contains("function EFa takes nothing returns nothing\r\nset Tn=true\r\nendfunction"));
        assert!(w3c.contains("GFa() != 6"), "6-player rule kept");
        let any = patch_script(SCRIPT_TEXT, false).unwrap();
        assert!(any.contains("function KFa takes nothing returns nothing\r\nendfunction"));
        assert!(!any.contains("call HFa()"));
        // Renamed functions/variables in a later map version still match.
        let renamed = SCRIPT_TEXT.replace("Tn", "Xq7").replace("GFa", "Zz1").replace("HFa", "Yy2");
        assert!(patch_script(&renamed, false).is_ok());
        // Unknown shape: refuse, never guess.
        assert!(patch_script("set Tn=true\r\n", true).is_err());
        let twice = format!("{SCRIPT_TEXT}{SCRIPT_TEXT}");
        assert!(patch_script(&twice, true).is_err());
    }

    /// A tiny archive built like the real map: one compressed war3map.j and one other file.
    fn archive(script: &[u8]) -> Vec<u8> {
        let sector = 512usize << 3;
        let files: [(&str, Vec<u8>); 2] = [(SCRIPT, script.to_vec()), ("war3map.w3i", b"info".repeat(3000))];
        let mut body = Vec::new();
        let mut blocks = Vec::new();
        for (_, content) in &files {
            let packed = pack(content, sector);
            blocks.extend([32 + body.len() as u32, packed.len() as u32, content.len() as u32, EXISTS | COMPRESS]);
            body.extend(packed);
        }
        let count = 16usize;
        let mut hashes = vec![EMPTY; count * 4];
        for (i, (name, _)) in files.iter().enumerate() {
            let mut slot = hash(name, 0) as usize % count;
            while hashes[slot * 4 + 3] != EMPTY {
                slot = (slot + 1) % count;
            }
            hashes[slot * 4..slot * 4 + 4].copy_from_slice(&[hash(name, 1), hash(name, 2), 0, i as u32]);
        }
        encrypt(&mut hashes, hash("(hash table)", 3));
        encrypt(&mut blocks, hash("(block table)", 3));
        let hash_pos = 32 + body.len();
        let block_pos = hash_pos + count * 16;
        let total = block_pos + 2 * 16;
        let mut out = b"MPQ\x1a".to_vec();
        for value in [32u32, total as u32] {
            out.extend(value.to_le_bytes());
        }
        out.extend(0u16.to_le_bytes());
        out.extend(3u16.to_le_bytes());
        for value in [hash_pos as u32, block_pos as u32, count as u32, 2] {
            out.extend(value.to_le_bytes());
        }
        out.extend(body);
        out.extend(bytes(&hashes));
        out.extend(bytes(&blocks));
        out
    }

    #[test]
    fn a_single_file_can_be_read_without_patching() {
        let map = archive(SCRIPT_TEXT.as_bytes());
        assert_eq!(read_member(&map, SCRIPT).unwrap(), SCRIPT_TEXT.as_bytes());
        // Extra data after the archive (refused by the patcher) is fine for reading.
        let mut longer = map.clone();
        longer.extend_from_slice(b"trailing");
        assert_eq!(read_member(&longer, SCRIPT).unwrap(), SCRIPT_TEXT.as_bytes());
        assert!(read_member(&map, "war3mapPreview.tga").is_err());
    }

    #[test]
    fn map_patch_rewrites_only_the_script_and_reads_back() {
        // Make the script span several sectors.
        let script = format!("{}{}", "// filler line\r\n".repeat(1000), SCRIPT_TEXT);
        let original = archive(script.as_bytes());
        let patched = patch_map(&original, false).unwrap();
        let archive = open(&patched).unwrap();
        let (_, text) = archive.read(&patched, SCRIPT).unwrap();
        assert_eq!(text, patch_script(&script, false).unwrap().as_bytes());
        let (_, info) = archive.read(&patched, "war3map.w3i").unwrap();
        assert_eq!(info, b"info".repeat(3000));
        // The original archive is unchanged and still readable.
        let before = open(&original).unwrap();
        assert_eq!(before.read(&original, SCRIPT).unwrap().1, script.as_bytes());
        // Not a map: refused.
        assert!(patch_map(b"not a map at all", true).is_err());
    }
}
