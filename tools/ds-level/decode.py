"""Reads each player's Direct Strike profile level from a replay (reference, 6.5.13f).

Usage: python decode.py LastReplay.w3g
See README.md in this folder.
"""
import re, struct, sys, zlib

FE = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789,.{}[]-':"
GE = ["]Z-S9MIa'TcxyiCW:8QjO,vRuXgEwd7qU3NVsKbzt[6hFkpo5eBG.f{0JA21Yl4DLrmPHn}",
      "-O3ze,Cu[bG2tA8'XnjkSYFZHgWBVoR5JcQITDEi:v]shL7p1fx{mlM9aP}0Kd6yr.q4UNw",
      "8nZp'X1qP3:YAR{aQeLS90}4xi5Hzhv-cCruFMystk[7GO6KjEVWlogJd,]TmDwBbI.fN2U",
      "PLV[kvqSh9T]Il-.tJAQY5jrxzoXBuU1CMdR7cZs}D8{KyH34,i0GEnmfFpgw'N6a2bWO:e",
      "LBCju0fyA4oFa7n6px1}s32t:{5lhqQJezIS9rbwDgiXvGWkOd],R'8[KZEVMHmUPTNY.c-",
      "W8IrPDjcbKo2tCl:5,'mL[VYnFG0BpSsuZwX}qTk4-Ad]9.6xHRO3eQN7UvfzaJEM1hi{yg",
      "Qr[zfyxhuqt6s,Mw5UOjEXc.a]gWR}d9Ck0Ni7VlPonLJB4H3ZGeIvY1SA'D:mT82K{Fb-p",
      "AJ7x14on2wrVsizj:Od'}fGv,aI08Db{Yh]lgBy5NmSeMULuq6TRtE.WkK9ZXQ3FP[CH-cp",
      "]wYT2bQ4.vRmfiLXrx0zpIGht,E}-FHcCB98OySAs:Wujl1DKZd3n[Vq57{NUa6oePkJ'gM",
      "43crL9zFDjwBYAlqfgNKZE-}GCmP[nip0ke'MS{ds:2a.u815VWJobhv6HUytxQ,]TRXI7O"]

def decode(text):
    out = []
    for i, ch in enumerate(text):
        at = GE[i % 10].find(ch)
        out.append(FE[at] if at >= 0 else "?")
    return "".join(out)

# Level thresholds: mT[0..3] = 0,100,300,1000; mT[n] = mT[n-1] + 35*(n+100), n <= 1000.
THRESHOLDS = [0, 100, 300, 1000]
for n in range(4, 1001):
    THRESHOLDS.append(THRESHOLDS[-1] + 35 * (n + 100))

def level(xp):
    return sum(1 for t in THRESHOLDS if xp >= t)  # thresholds are increasing

def xp_of(save):
    # key '3' = { '0'..'4': xp per category }; profile XP is their sum.
    m = re.search(r"'3':\{([^}]*)\}", save)
    if not m:
        return None
    return sum(int(v) for v in re.findall(r"'\d+':(-?\d+)", m.group(1)))

def replay_data(path):
    b = open(path, "rb").read()
    header = struct.unpack_from("<I", b, 0x1C)[0]
    version = struct.unpack_from("<I", b, 0x24)[0]
    blocks = struct.unpack_from("<I", b, 0x2C)[0]
    pos, data = header, bytearray()
    for _ in range(blocks):
        if version == 0:
            packed, size = struct.unpack_from("<HH", b, pos); pos += 8
        else:
            packed, size = struct.unpack_from("<II", b, pos); pos += 12
        data += zlib.decompressobj().decompress(b[pos:pos + packed])[:size]
        pos += packed
    return bytes(data)

def players(data):
    names = {}
    first = re.match(rb"\x00{4}\x00(.)([^\x00]+)\x00", data) or re.search(rb"^.{4}\x00(.)([^\x00]{1,40}#\d+)\x00", data[:200], re.S)
    if first:
        names[first.group(1)[0]] = first.group(2).decode("utf8", "replace")
    for m in re.finditer(rb"\x16(.)([^\x00]{1,40})\x00", data[:20000]):
        names.setdefault(m.group(1)[0], m.group(2).decode("utf8", "replace"))
    return names

def saves(data):
    start = data.find(b"\x1a\x01\x00\x00\x00")
    pos, chunks = start, {}
    while 0 <= pos < len(data):
        kind = data[pos]
        if kind in (0x1A, 0x1B, 0x1C): pos += 5
        elif kind in (0x1E, 0x1F):
            length = struct.unpack_from("<H", data, pos + 1)[0]
            block = data[pos + 5:pos + 3 + length]; pos += 3 + length
            j = 0
            while j < len(block):
                pid = block[j]; size = struct.unpack_from("<H", block, j + 1)[0]
                for m in re.finditer(rb"LoadData\x00([^\x00]*)\x00", block[j + 3:j + 3 + size]):
                    chunks.setdefault(pid, []).append(m.group(1).decode("latin1"))
                j += 3 + size
        elif kind == 0x17: pos += 14
        elif kind == 0x20: pos += 4 + struct.unpack_from("<H", data, pos + 2)[0]
        elif kind == 0x22: pos += 2 + data[pos + 1]
        elif kind == 0x23: pos += 11
        elif kind == 0x2F: pos += 9
        else: break
    return {pid: decode("".join(parts)) for pid, parts in chunks.items()}

if __name__ == "__main__":
    data = replay_data(sys.argv[1])
    names = players(data)
    for pid, save in sorted(saves(data).items()):
        xp = xp_of(save)
        print(f"{names.get(pid, pid)}: XP {xp} -> level {level(xp) if xp is not None else '?'}")
