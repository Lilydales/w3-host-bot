//! Direct Strike profile level from a player's save data.
//!
//! Each player's progress lives in a save file on their own PC. At game start the map
//! sends it to everyone (`BlzSendSyncData("LoadData", …)`), so it is recorded in the
//! replay for every player, W3Champions or not. Worked out on Direct Strike 6.5.13f
//! from `war3map.j` (functions `tDa` decode, `zZa` XP, `Kia` level); details and a
//! reference decoder in `tools/ds-level/`.
//!
//! The cipher and formula are map data. If a map version changes them, `read` returns
//! `None` (the decoded text no longer starts as expected) instead of a wrong level.

const PLAIN: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789,.{}[]-':";
const KEYS: [&[u8]; 10] = [
    b"]Z-S9MIa'TcxyiCW:8QjO,vRuXgEwd7qU3NVsKbzt[6hFkpo5eBG.f{0JA21Yl4DLrmPHn}",
    b"-O3ze,Cu[bG2tA8'XnjkSYFZHgWBVoR5JcQITDEi:v]shL7p1fx{mlM9aP}0Kd6yr.q4UNw",
    b"8nZp'X1qP3:YAR{aQeLS90}4xi5Hzhv-cCruFMystk[7GO6KjEVWlogJd,]TmDwBbI.fN2U",
    b"PLV[kvqSh9T]Il-.tJAQY5jrxzoXBuU1CMdR7cZs}D8{KyH34,i0GEnmfFpgw'N6a2bWO:e",
    b"LBCju0fyA4oFa7n6px1}s32t:{5lhqQJezIS9rbwDgiXvGWkOd],R'8[KZEVMHmUPTNY.c-",
    b"W8IrPDjcbKo2tCl:5,'mL[VYnFG0BpSsuZwX}qTk4-Ad]9.6xHRO3eQN7UvfzaJEM1hi{yg",
    b"Qr[zfyxhuqt6s,Mw5UOjEXc.a]gWR}d9Ck0Ni7VlPonLJB4H3ZGeIvY1SA'D:mT82K{Fb-p",
    b"AJ7x14on2wrVsizj:Od'}fGv,aI08Db{Yh]lgBy5NmSeMULuq6TRtE.WkK9ZXQ3FP[CH-cp",
    b"]wYT2bQ4.vRmfiLXrx0zpIGht,E}-FHcCB98OySAs:Wujl1DKZd3n[Vq57{NUa6oePkJ'gM",
    b"43crL9zFDjwBYAlqfgNKZE-}GCmP[nip0ke'MS{ds:2a.u815VWJobhv6HUytxQ,]TRXI7O",
];
/// Highest level index in the map's table (`XB`).
const MAX_LEVEL: u64 = 1000;

/// Undoes the map's save cipher: character `i` is looked up in key `i % 10`.
pub fn decode(text: &str) -> String {
    text.bytes()
        .enumerate()
        .map(|(i, byte)| {
            KEYS[i % 10]
                .iter()
                .position(|&k| k == byte)
                .map_or('?', |at| PLAIN[at] as char)
        })
        .collect()
}

/// Profile XP: the sum of the values in the save's `'3':{…}` section.
pub fn xp(plain: &str) -> Option<u64> {
    let start = plain.find("'3':{")? + 5;
    let section = &plain[start..start + plain[start..].find('}')?];
    let mut total: u64 = 0;
    for entry in section.split(',') {
        let value = entry.split_once(':').map_or("", |(_, v)| v).trim();
        if !value.is_empty() {
            total = total.saturating_add(value.parse::<u64>().ok()?);
        }
    }
    Some(total)
}

/// The level the map shows for this XP: how many thresholds are reached, with
/// thresholds 0, 100, 300, 1000, then `previous + 35 × (n + 100)` up to n = 1000.
pub fn level(xp: u64) -> u32 {
    let threshold = [0u64, 100, 300, 1000];
    let mut reached = threshold.iter().filter(|&&t| xp >= t).count() as u32;
    if reached < 4 {
        return reached;
    }
    let mut current = threshold[3];
    for n in 4..=MAX_LEVEL {
        current += 35 * (n + 100);
        if xp < current {
            break;
        }
        reached += 1;
    }
    reached
}

/// (level, XP) from a player's raw save data, or `None` if it does not look like a
/// Direct Strike save this decoder understands.
pub fn read(save: &str) -> Option<(u32, u64)> {
    let plain = decode(save);
    if !plain.starts_with("{'0':") {
        return None;
    }
    let xp = xp(&plain)?;
    Some((level(xp), xp))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(plain: &str) -> String {
        plain
            .bytes()
            .enumerate()
            .map(|(i, byte)| {
                let at = PLAIN.iter().position(|&p| p == byte).unwrap();
                KEYS[i % 10][at] as char
            })
            .collect()
    }

    #[test]
    fn levels_match_the_end_panel() {
        // From a real 6.5.13f replay, confirmed against the in-game end panel.
        for (xp, expected) in [(895_499, 149), (797_700, 137), (1_108_040, 172), (968_072, 157), (110_300, 30), (14_025_972, 801)] {
            assert_eq!(level(xp), expected, "{xp}");
        }
        assert_eq!(level(0), 1);
        assert_eq!(level(99), 1);
        assert_eq!(level(100), 2);
    }

    #[test]
    fn a_save_is_decoded_and_its_xp_summed() {
        let plain = "{'0':-563465919,'1':,'2':{'0':436,'1':777,'2':},'3':{'0':894509,'1':,'2':,'3':471,'4':519},'4':4631}";
        let save = encode(plain);
        assert_eq!(decode(&save), plain);
        assert_eq!(read(&save), Some((149, 895_499)));
        // Not a save this decoder understands: no level rather than a wrong one.
        assert_eq!(read("not a save"), None);
        assert_eq!(read(&encode("{'0':1,'4':5}")), None);
    }
}
