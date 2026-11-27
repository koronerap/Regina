"""Arayüz yazı tipinin karakter tablosundan (cmap) özel kullanım alanını çıkarır.

Inter, U+E000–U+F8FF aralığında yüzlerce alternatif glif tanımlar. Bu aralık Phosphor simge
yazı tipinin kod noktalarıyla çakıştığı için egui'de Inter, simgelerin yerine harf çizer.
Betik yalnızca cmap tablosunu yeniden yazar; glifler ve diğer tablolar aynen kalır.
(SIL OFL 1.1 değiştirilmiş sürümün dağıtımına izin verir; Inter ayrılmış ad tanımlamaz.)

Kullanım:
    python scripts/patch-fonts.py <girdi.ttf> <çıktı.ttf>
Kaynak: cosmic-text crate'indeki fonts/InterVariable.ttf (Inter 4.x).
"""

import struct
import sys

PUA = range(0xE000, 0xF900)


def read_tables(b):
    num = struct.unpack(">H", b[4:6])[0]
    out = []
    for i in range(num):
        tag, chk, off, ln = struct.unpack(">4sIII", b[12 + 16 * i: 28 + 16 * i])
        out.append([tag, off, ln])
    return out


def read_cmap(data):
    n = struct.unpack(">H", data[2:4])[0]
    mapping = {}
    uvs = None
    for i in range(n):
        pid, eid, so = struct.unpack(">HHI", data[4 + 8 * i: 12 + 8 * i])
        fmt = struct.unpack(">H", data[so: so + 2])[0]
        if fmt == 4:
            segx2 = struct.unpack(">H", data[so + 6: so + 8])[0]
            seg = segx2 // 2
            p = so + 14
            ends = struct.unpack(f">{seg}H", data[p: p + segx2])
            p += segx2 + 2
            starts = struct.unpack(f">{seg}H", data[p: p + segx2])
            p += segx2
            deltas = struct.unpack(f">{seg}h", data[p: p + segx2])
            p += segx2
            ro_pos = p
            ranges = struct.unpack(f">{seg}H", data[p: p + segx2])
            for k in range(seg):
                s, e, d, ro = starts[k], ends[k], deltas[k], ranges[k]
                if s == 0xFFFF:
                    continue
                for c in range(s, e + 1):
                    if ro == 0:
                        g = (c + d) & 0xFFFF
                    else:
                        addr = ro_pos + 2 * k + ro + 2 * (c - s)
                        g = struct.unpack(">H", data[addr: addr + 2])[0]
                        if g:
                            g = (g + d) & 0xFFFF
                    if g:
                        mapping.setdefault(c, g)
        elif fmt == 12:
            ng = struct.unpack(">I", data[so + 12: so + 16])[0]
            for k in range(ng):
                s, e, g0 = struct.unpack(">III", data[so + 16 + 12 * k: so + 28 + 12 * k])
                for c in range(s, e + 1):
                    mapping.setdefault(c, g0 + (c - s))
        elif fmt == 14:
            ln = struct.unpack(">I", data[so + 2: so + 6])[0]
            uvs = data[so: so + ln]
    return mapping, uvs


def build_fmt4(mapping):
    cps = sorted(c for c in mapping if c <= 0xFFFF)
    segs = []
    for c in cps:
        g = mapping[c]
        if segs and segs[-1][1] == c - 1 and (g - c) == segs[-1][2]:
            segs[-1][1] = c
        else:
            segs.append([c, c, g - c])
    segs.append([0xFFFF, 0xFFFF, 1])
    n = len(segs)
    pow2 = 1
    while pow2 * 2 <= n:
        pow2 *= 2
    search = 2 * pow2
    selector = pow2.bit_length() - 1
    shift = 2 * n - search
    body = struct.pack(f">{n}H", *[s[1] for s in segs]) + b"\0\0"
    body += struct.pack(f">{n}H", *[s[0] for s in segs])
    body += struct.pack(f">{n}H", *[s[2] & 0xFFFF for s in segs])
    body += struct.pack(f">{n}H", *([0] * n))
    length = 14 + len(body)
    assert length < 0x10000, "format 4 tablosu çok büyük"
    return struct.pack(">HHHHHHH", 4, length, 0, 2 * n, search, selector, shift) + body


def build_fmt12(mapping):
    cps = sorted(mapping)
    groups = []
    for c in cps:
        g = mapping[c]
        if groups and groups[-1][1] == c - 1 and groups[-1][2] + (c - groups[-1][0]) == g:
            groups[-1][1] = c
        else:
            groups.append([c, c, g])
    body = b"".join(struct.pack(">III", *gr) for gr in groups)
    return struct.pack(">HHIII", 12, 0, 16 + len(body), 0, len(groups)) + body


def build_cmap(mapping, uvs):
    f4 = build_fmt4(mapping)
    f12 = build_fmt12(mapping)
    entries = [(0, 3, "f4"), (0, 4, "f12")]
    if uvs:
        entries.append((0, 5, "uvs"))
    entries += [(3, 1, "f4"), (3, 10, "f12")]
    header_len = 4 + 8 * len(entries)
    blobs = {"f4": f4, "f12": f12, "uvs": uvs}
    offsets = {}
    pos = header_len
    out_tail = b""
    for key in ["f4", "f12", "uvs"]:
        if blobs[key]:
            offsets[key] = pos
            out_tail += blobs[key]
            pos += len(blobs[key])
    head = struct.pack(">HH", 0, len(entries))
    for pid, eid, key in entries:
        head += struct.pack(">HHI", pid, eid, offsets[key])
    return head + out_tail


def checksum(data):
    data = data + b"\0" * ((4 - len(data) % 4) % 4)
    return sum(struct.unpack(f">{len(data) // 4}I", data)) & 0xFFFFFFFF


def main(src, dst):
    b = open(src, "rb").read()
    tabs = read_tables(b)
    datas = {}
    for tag, off, ln in tabs:
        datas[tag] = bytearray(b[off: off + ln])
    mapping, uvs = read_cmap(bytes(datas[b"cmap"]))
    before = len(mapping)
    mapping = {c: g for c, g in mapping.items() if c not in PUA}
    datas[b"cmap"] = bytearray(build_cmap(mapping, uvs))
    datas[b"head"][8:12] = b"\0\0\0\0"
    num = len(tabs)
    header = bytearray(b[:12])
    order = sorted(datas)
    pos = 12 + 16 * num
    directory = b""
    body = b""
    for tag in order:
        d = bytes(datas[tag])
        directory += struct.pack(">4sIII", tag, checksum(d), pos, len(d))
        pad = (4 - len(d) % 4) % 4
        body += d + b"\0" * pad
        pos += len(d) + pad
    font = bytearray(bytes(header) + directory + body)
    adj = (0xB1B0AFBA - checksum(bytes(font))) & 0xFFFFFFFF
    head_off = 12 + 16 * num + sum(
        len(datas[t]) + (4 - len(datas[t]) % 4) % 4 for t in order[: order.index(b"head")]
    )
    font[head_off + 8: head_off + 12] = struct.pack(">I", adj)
    open(dst, "wb").write(bytes(font))
    print(f"{src} -> {dst}: {before} -> {len(mapping)} kod noktası")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
