"""Builds an iPhone-style HEIC: a 2x2 grid of HEVC tiles plus an irot on the
grid item. Tiles come from single-image .heic files made by heif-enc.

usage: make_grid.py out.heic tl.heic tr.heic bl.heic br.heic
"""
import struct
import sys


def boxes(data, start=0, end=None):
    end = len(data) if end is None else end
    i = start
    while i < end:
        size, typ = struct.unpack(">I4s", data[i:i + 8])
        hdr = 8
        if size == 1:
            size = struct.unpack(">Q", data[i + 8:i + 16])[0]
            hdr = 16
        elif size == 0:
            size = end - i
        yield typ.decode(), i, i + hdr, i + size
        i += size


def find(data, typ, start=0, end=None):
    for t, s, b, e in boxes(data, start, end):
        if t == typ:
            return s, b, e
    raise KeyError(typ)


def read_tile(path):
    d = open(path, "rb").read()
    _, mb, me = find(d, "meta")
    mb += 4  # FullBox
    # hvcC property (first one in ipco)
    _, pb, pe = find(d, "iprp", mb, me)
    _, cb, ce = find(d, "ipco", pb, pe)
    hs, hb, he = find(d, "hvcC", cb, ce)
    hvcc = d[hs:he]
    # iloc: single item, single extent
    _, lb, le = find(d, "iloc", mb, me)
    ver = d[lb]
    p = lb + 4
    sizes = d[p]; sizes2 = d[p + 1]; p += 2
    off_sz, len_sz, base_sz = sizes >> 4, sizes & 15, sizes2 >> 4
    idx_sz = sizes2 & 15 if ver in (1, 2) else 0
    cnt = struct.unpack(">H", d[p:p + 2])[0]; p += 2

    def rd(n):
        nonlocal p
        v = int.from_bytes(d[p:p + n], "big") if n else 0
        p += n
        return v

    assert cnt == 1, cnt
    rd(2)  # item id
    if ver in (1, 2):
        rd(2)  # construction method
    rd(2)  # data ref
    base = rd(base_sz)
    ext = rd(2)
    assert ext == 1
    rd(idx_sz)
    off = rd(off_sz)
    ln = rd(len_sz)
    return hvcc, d[base + off: base + off + ln]


def box(typ, payload):
    return struct.pack(">I4s", 8 + len(payload), typ.encode()) + payload


def fullbox(typ, ver, flags, payload):
    return box(typ, struct.pack(">I", (ver << 24) | flags) + payload)


def main():
    out, *tiles = sys.argv[1:]
    tw = th = 64
    ow, oh = 128, 96  # output crops the bottom row of tiles
    parts = [read_tile(t) for t in tiles]
    grid_id = 5

    ftyp = box("ftyp", b"heic" + struct.pack(">I", 0) + b"mif1heic")
    hdlr = fullbox("hdlr", 0, 0, struct.pack(">I", 0) + b"pict" + b"\0" * 12 + b"\0")
    pitm = fullbox("pitm", 0, 0, struct.pack(">H", grid_id))
    infes = b""
    for i in range(1, 5):
        infes += fullbox("infe", 2, 1, struct.pack(">HH", i, 0) + b"hvc1" + b"\0")  # flags=1: hidden tile
    infes += fullbox("infe", 2, 0, struct.pack(">HH", grid_id, 0) + b"grid" + b"\0")
    iinf = fullbox("iinf", 0, 0, struct.pack(">H", 5) + infes)
    iref = fullbox("iref", 0, 0, box("dimg", struct.pack(">HH", grid_id, 4) + struct.pack(">HHHH", 1, 2, 3, 4)))

    # ipco: 1..4 hvcC, 5 tile ispe, 6 grid ispe, 7 irot (angle 3 = 270 CCW = 90 CW)
    ipco = b"".join(h for h, _ in parts)
    ipco += fullbox("ispe", 0, 0, struct.pack(">II", tw, th))
    ipco += fullbox("ispe", 0, 0, struct.pack(">II", ow, oh))
    ipco += box("irot", bytes([3]))
    ipco = box("ipco", ipco)
    ipma = struct.pack(">I", 5)
    for i in range(1, 5):
        ipma += struct.pack(">HB", i, 2) + bytes([0x80 | i, 5])
    ipma += struct.pack(">HB", grid_id, 2) + bytes([6, 0x80 | 7])
    iprp = box("iprp", ipco + fullbox("ipma", 0, 0, ipma))

    grid_data = struct.pack(">BBBBHH", 0, 0, 1, 1, ow, oh)
    payloads = [p for _, p in parts] + [grid_data]
    ids = [1, 2, 3, 4, grid_id]

    def build(mdat_start):
        entries = b""
        off = mdat_start + 8
        for item, pl in zip(ids, payloads):
            entries += struct.pack(">HHHII", item, 0, 1, off, len(pl))
            off += len(pl)
        iloc = fullbox("iloc", 0, 0, bytes([0x44, 0x00]) + struct.pack(">H", len(ids)) + entries)
        return fullbox("meta", 0, 0, hdlr + pitm + iinf + iref + iprp + iloc)

    meta = build(0)
    meta = build(len(ftyp) + len(meta))
    mdat = box("mdat", b"".join(payloads))
    open(out, "wb").write(ftyp + meta + mdat)


main()
