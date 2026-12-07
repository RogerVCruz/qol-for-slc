"""Generate crates/er_seamless_qol/src/graces.rs from a decrypted regulation.

    powershell -File tools/re/decrypt-regulation.ps1 -In "<game>/regulation.bin" -Out regulation.dcx
    python -I tools/re/gen_graces.py regulation.dcx crates/er_seamless_qol/src/graces.rs

Needs Python 3.14+ (compression.zstd).

BonfireWarpParam: +0x08 bonfireEntityId (u32), +0x20 areaNo/gridXNo/gridZNo/dd (u8),
+0x24 posX/Y/Z (f32, coordinates of that map block).

Every Site of Grace is kept, in every region (open world, Realm of Shadow, legacy
dungeons, underground, catacombs, caves). For each one we record:
- the map it really is in, from its entity id (`AABBxxxx` = mAA_BB, `10XXZZxxxx` =
  m60_XX_ZZ, `20XXZZxxxx` = m61_XX_ZZ), and its position there when the param gives it;
- its position in the open-world grid (m60 or m61 tiles of 256 m), which is what the
  world map shows. Positions in other maps are carried over with
  WorldMapLegacyConvParam, the table the game itself uses to place dungeons on the
  world map: dst = dst_point + (pos - src_point), following chains (m35 -> m11 -> m60).

WorldMapLegacyConvParam row (0x30 bytes): +0x04 src map (bytes AA BB CC DD),
+0x08 src x/y/z, +0x14 dst map, +0x18 dst x/y/z, +0x24 isBasePoint (u8).
"""
import struct, sys
from compression import zstd

src, out = sys.argv[1], sys.argv[2]
d = open(src, 'rb').read()
assert d[:4] == b'DCX\0', 'not a decrypted regulation (DCX)'
csize = struct.unpack('>I', d[0x20:0x24])[0]
a = d.index(b'DCA\0')
bnd = zstd.decompress(d[a + struct.unpack('>I', d[a + 4:a + 8])[0]:][:csize])
assert bnd[:4] == b'BND4'
count, entry = struct.unpack('<I', bnd[0x0C:0x10])[0], struct.unpack('<q', bnd[0x20:0x28])[0]


def get_param(name):
    for i in range(count):
        e = 0x40 + i * entry
        size = struct.unpack('<q', bnd[e + 8:e + 16])[0]
        off, _, noff = struct.unpack('<III', bnd[e + 24:e + 36])
        end = bnd.index(b'\0\0', noff)
        end += (end - noff) % 2
        if bnd[noff:end].decode('utf-16le').endswith(chr(92) + name + '.param'):
            return bnd[off:off + size]
    raise SystemExit(f'{name} not found')


def rows_of(param):
    n = struct.unpack('<H', param[0x0A:0x0C])[0]
    offs = [struct.unpack('<I4xQQ', param[0x40 + i * 0x18:0x58 + i * 0x18])[:2] for i in range(n)]
    size = offs[1][1] - offs[0][1]
    return [(rid, param[o:o + size]) for rid, o in offs]


OPEN = (60, 61)
TILE = 256.0


def pack(m):
    return (m[0] << 24) | (m[1] << 16) | (m[2] << 8) | m[3]


def world(m, p):
    """Open-world grid position of block position p in open-world tile m."""
    return (m[1] * TILE + p[0], p[1], m[2] * TILE + p[2])


# Legacy conversion table: src (area, block) -> list of (src pos, dst map, dst pos, base).
conv = {}
for rid, b in rows_of(get_param('WorldMapLegacyConvParam')):
    sm = tuple(b[4:8])
    sp = struct.unpack('<fff', b[8:0x14])
    dm = tuple(b[0x14:0x18])
    dp = struct.unpack('<fff', b[0x18:0x24])
    base = b[0x24]
    conv.setdefault(sm[:2], []).append((sp, dm, dp, base))


def to_open(m, p, depth=0):
    """(region, world position) for position p in map m, or None."""
    if m[0] in OPEN:
        return m[0], world(m, p)
    if depth > 6:
        return None
    cands = conv.get(m[:2], [])
    # Prefer base points with a real reference point (some rows map the block
    # origin to a tile corner) that land in the open world directly.
    cands = sorted(cands, key=lambda c: (c[1][0] not in OPEN, not c[3], c[0] == (0.0, 0.0, 0.0)))
    for sp, dm, dp, _ in cands:
        q = tuple(dp[i] + p[i] - sp[i] for i in range(3))
        r = to_open(dm, q, depth + 1)
        if r:
            return r
    return None


def real_map(ent):
    if ent >= 1_000_000_000:
        pre = ent // 100_000_000
        area = {10: 60, 20: 61}.get(pre)
        return (area, (ent // 1_000_000) % 100, (ent // 10_000) % 100, 0) if area else None
    if ent >= 1_000_000:
        return (ent // 1_000_000, (ent // 10_000) % 100, 0, 0)
    return None


graces, skipped, spread = [], [], 0.0
for rid, b in rows_of(get_param('BonfireWarpParam')):
    ent = struct.unpack('<I', b[8:12])[0]
    pm = tuple(b[0x20:0x24])
    pos = struct.unpack('<fff', b[0x24:0x30])
    rm = real_map(ent)
    if rm is None or ent % 10_000 < 1000:
        skipped.append((rid, ent, 'entity id'))
        continue
    same = pm == rm if rm[0] in OPEN else (pm[0] == rm[0] and pm[1] == rm[1])
    opened = to_open(pm, pos)
    if opened is None:
        skipped.append((rid, ent, f'no conversion for m{pm[0]:02}_{pm[1]:02}'))
        continue
    # Check that every conversion path agrees (they are all translations).
    if pm[0] not in OPEN:
        for sp, dm, dp, base in conv.get(pm[:2], []):
            if dm[0] in OPEN and base and sp != (0.0, 0.0, 0.0):
                alt = world(dm, tuple(dp[i] + pos[i] - sp[i] for i in range(3)))
                spread = max(spread, max(abs(alt[i] - opened[1][i]) for i in (0, 2)))
    graces.append((rid, ent, pack(rm), pos if same else None, opened[0], opened[1]))

with open(out, 'w', newline='\n') as f:
    f.write('//! Every Site of Grace (BonfireWarpParam), generated by `tools/re/gen_graces.py`\n')
    f.write('//! from the regulation.bin of exe 2.4.0.0 (with WorldMapLegacyConvParam). Do not edit.\n\n')
    f.write('#[derive(Debug, Clone, Copy, PartialEq)]\npub struct Grace {\n')
    f.write('    /// BonfireWarpParam row id.\n    pub row: u32,\n')
    f.write('    /// Grace entity id; the warp target is this minus 1000.\n    pub entity: u32,\n')
    f.write('    /// Map the grace is really in, `mAA_BB_CC_DD` packed as `0xAABBCCDD`.\n    pub map: u32,\n')
    f.write("    /// Position in that map's coordinates, when the param has it.\n    pub pos: Option<[f32; 3]>,\n")
    f.write('    /// Open-world region its map position belongs to: 60 (Lands Between) or 61 (Realm of Shadow).\n')
    f.write('    pub region: u8,\n')
    f.write('    /// Position on the open-world grid of that region (tile * 256 + block position).\n')
    f.write('    pub world: [f32; 3],\n}\n\n')
    f.write('#[rustfmt::skip]\n#[allow(clippy::excessive_precision, clippy::unreadable_literal)]\npub const GRACES: &[Grace] = &[\n')
    for rid, ent, m, pos, reg, w in graces:
        p = 'None' if pos is None else f'Some([{pos[0]:.3f}, {pos[1]:.3f}, {pos[2]:.3f}])'
        f.write(f'    Grace {{ row: {rid}, entity: {ent}, map: {m:#010x}, pos: {p}, region: {reg}, '
                f'world: [{w[0]:.3f}, {w[1]:.3f}, {w[2]:.3f}] }},\n')
    f.write('];\n')
print(f'{len(graces)} graces written to {out}; skipped {len(skipped)}: {skipped}')
print(f'largest disagreement between conversion paths: {spread:.2f} m')
