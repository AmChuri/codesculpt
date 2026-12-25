"""Standard-library image helpers for bench/render_bench.py (no PIL, no numpy).

  read_png / write_png      8- and 16-bit grey / RGB / RGBA PNG, non-interlaced (what CodeSculpt,
                            Blender and ffmpeg write); images are (width, height, bytearray RGB)
  read_gif_frame            first frame of a GIF (LZW), for animation outputs
  image_info                width, height and frame count from PNG / GIF / Y4M headers
  read_y4m_frame            first frame of a YUV4MPEG2 4:2:0 / 4:4:4 stream
  write_hdr                 Radiance RGBE .hdr (run-length scanlines) from float RGB rows
  contact_sheet             labelled grid of thumbnails with a 5x7 bitmap font
"""
from __future__ import annotations

import struct
import zlib
from pathlib import Path
from typing import Callable, List, Optional, Sequence, Tuple

Image = Tuple[int, int, bytearray]  # width, height, RGB bytes (row-major, 3 bytes per pixel)

# ----------------------------------------------------------------------------------------------
# PNG
# ----------------------------------------------------------------------------------------------


def _unfilter(raw: bytes, w: int, h: int, bpp: int) -> bytearray:
    stride = w * bpp
    out = bytearray(stride * h)
    prev = bytearray(stride)
    pos = 0
    for y in range(h):
        ft = raw[pos]
        line = bytearray(raw[pos + 1:pos + 1 + stride])
        pos += 1 + stride
        if ft == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 255
        elif ft == 2:
            line = bytearray((a + b) & 255 for a, b in zip(line, prev))
        elif ft == 3:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 255
        elif ft == 4:
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pr) & 255
        out[y * stride:(y + 1) * stride] = line
        prev = line
    return out


def read_png(path: Path) -> Image:
    data = Path(path).read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path}: not a PNG")
    pos, idat = 8, []
    w = h = depth = ctype = interlace = 0
    palette = b""
    while pos < len(data):
        n, kind = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        pos += 12 + n
        if kind == b"IHDR":
            w, h, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
        elif kind == b"PLTE":
            palette = body
        elif kind == b"IDAT":
            idat.append(body)
        elif kind == b"IEND":
            break
    if interlace or depth not in (8, 16) and ctype != 3:
        raise ValueError(f"{path}: unsupported PNG (depth {depth}, interlace {interlace})")
    chans = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]
    bps = depth // 8 if depth >= 8 else 1
    if ctype == 3 and depth != 8:
        raise ValueError(f"{path}: only 8-bit palette PNGs are supported")
    px = _unfilter(zlib.decompress(b"".join(idat)), w, h, chans * bps)
    if bps == 2:  # 16-bit: keep the high byte
        px = px[0::2]
    rgb = bytearray(w * h * 3)
    if ctype == 2:
        rgb = px
    elif ctype == 6:
        for c in range(3):
            rgb[c::3] = px[c::4]
    elif ctype == 0:
        for c in range(3):
            rgb[c::3] = px
    elif ctype == 4:
        for c in range(3):
            rgb[c::3] = px[0::2]
    else:  # palette
        for i, v in enumerate(px):
            rgb[i * 3:i * 3 + 3] = palette[v * 3:v * 3 + 3]
    return w, h, rgb


def _chunk(kind: bytes, body: bytes) -> bytes:
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)


def write_png(path: Path, w: int, h: int, px: bytes, channels: int = 3) -> None:
    """Write 8-bit grey (channels=1) or RGB (3) PNG; every row uses the Sub filter."""
    stride = w * channels
    raw = bytearray()
    for y in range(h):
        row = px[y * stride:(y + 1) * stride]
        sub = bytearray(row)
        for i in range(stride - 1, channels - 1, -1):
            sub[i] = (row[i] - row[i - channels]) & 255
        raw += b"\x01" + sub
    ctype = {1: 0, 3: 2}[channels]
    png = b"\x89PNG\r\n\x1a\n" + _chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, ctype, 0, 0, 0))
    png += _chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + _chunk(b"IEND", b"")
    Path(path).write_bytes(png)


# ----------------------------------------------------------------------------------------------
# GIF (first frame) and Y4M (first frame)
# ----------------------------------------------------------------------------------------------


def _lzw_decode(data: bytes, min_size: int, npix: int) -> bytearray:
    clear, end = 1 << min_size, (1 << min_size) + 1
    out = bytearray()
    table: List[bytes] = []
    size = min_size + 1
    prev: Optional[bytes] = None
    bitbuf = nbits = 0

    def reset() -> None:
        nonlocal table, size, prev
        table = [bytes([i]) for i in range(clear)] + [b"", b""]
        size = min_size + 1
        prev = None

    reset()
    for byte in data:
        bitbuf |= byte << nbits
        nbits += 8
        while nbits >= size:
            code = bitbuf & ((1 << size) - 1)
            bitbuf >>= size
            nbits -= size
            if code == clear:
                reset()
                continue
            if code == end:
                return out
            if code < len(table):
                entry = table[code]
                if prev is not None:
                    table.append(prev + entry[:1])
            elif prev is not None:
                entry = prev + prev[:1]
                table.append(entry)
            else:
                raise ValueError("bad GIF LZW stream")
            out += entry
            prev = entry
            if len(table) == (1 << size) and size < 12:
                size += 1
            if len(out) >= npix:
                return out
    return out


def read_gif_frame(path: Path) -> Image:
    """First frame of a GIF as RGB (global or local colour table, no disposal handling)."""
    d = Path(path).read_bytes()
    if d[:3] != b"GIF":
        raise ValueError(f"{path}: not a GIF")
    sw, sh, flags = struct.unpack("<HHB", d[6:11])
    pos = 13
    gct = b""
    if flags & 0x80:
        n = 3 * (2 << (flags & 7))
        gct = d[pos:pos + n]
        pos += n
    while pos < len(d):
        b = d[pos]
        if b == 0x21:  # extension: skip sub-blocks
            pos += 2
            while d[pos]:
                pos += d[pos] + 1
            pos += 1
        elif b == 0x2C:
            x, y, w, h, f = struct.unpack("<HHHHB", d[pos + 1:pos + 10])
            pos += 10
            ct = gct
            if f & 0x80:
                n = 3 * (2 << (f & 7))
                ct = d[pos:pos + n]
                pos += n
            min_size = d[pos]
            pos += 1
            blocks = bytearray()
            while d[pos]:
                blocks += d[pos + 1:pos + 1 + d[pos]]
                pos += d[pos] + 1
            idx = _lzw_decode(bytes(blocks), min_size, w * h)
            if f & 0x40:
                raise ValueError(f"{path}: interlaced GIF frames are not supported")
            rgb = bytearray(sw * sh * 3)
            for j in range(h):
                for i in range(w):
                    k = j * w + i
                    if k >= len(idx):
                        break
                    o = ((y + j) * sw + x + i) * 3
                    c = idx[k] * 3
                    rgb[o:o + 3] = ct[c:c + 3]
            return sw, sh, rgb
        else:
            break
    raise ValueError(f"{path}: no image in GIF")


def read_y4m_frame(path: Path) -> Image:
    with open(path, "rb") as f:
        head = f.readline().decode("ascii", "replace").split()
        w = int(next(t[1:] for t in head if t.startswith("W")))
        h = int(next(t[1:] for t in head if t.startswith("H")))
        cs = next((t[1:] for t in head if t.startswith("C")), "420")
        f.readline()  # FRAME
        y = f.read(w * h)
        full = cs.startswith("444")
        cw, ch = (w, h) if full else ((w + 1) // 2, (h + 1) // 2)
        u = f.read(cw * ch)
        v = f.read(cw * ch)
    rgb = bytearray(w * h * 3)
    for j in range(h):
        for i in range(w):
            k = (j * cw + i) if full else ((j // 2) * cw + i // 2)
            yy, uu, vv = y[j * w + i] - 16, u[k] - 128, v[k] - 128
            o = (j * w + i) * 3
            rgb[o] = max(0, min(255, int(1.164 * yy + 1.596 * vv)))
            rgb[o + 1] = max(0, min(255, int(1.164 * yy - 0.392 * uu - 0.813 * vv)))
            rgb[o + 2] = max(0, min(255, int(1.164 * yy + 2.017 * uu)))
    return w, h, rgb


def image_info(path: Path) -> Tuple[int, int, int]:
    """(width, height, frames) from the header of a PNG, GIF (frames counted) or Y4M (frames counted)."""
    d = Path(path).read_bytes()
    if d[:8] == b"\x89PNG\r\n\x1a\n":
        w, h = struct.unpack(">II", d[16:24])
        return w, h, 1
    if d[:3] == b"GIF":
        w, h, flags = struct.unpack("<HHB", d[6:11])
        pos = 13 + (3 * (2 << (flags & 7)) if flags & 0x80 else 0)
        frames = 0
        while pos < len(d) and d[pos] != 0x3B:
            if d[pos] == 0x21:
                pos += 2
            elif d[pos] == 0x2C:
                f = d[pos + 9]
                pos += 10 + (3 * (2 << (f & 7)) if f & 0x80 else 0) + 1
                frames += 1
            else:
                break
            while pos < len(d) and d[pos]:
                pos += d[pos] + 1
            pos += 1
        return w, h, frames
    if d[:9] == b"YUV4MPEG2":
        head = d[:d.index(b"\n")].decode("ascii", "replace").split()
        w = int(next(t[1:] for t in head if t.startswith("W")))
        h = int(next(t[1:] for t in head if t.startswith("H")))
        return w, h, d.count(b"FRAME")
    raise ValueError(f"{path}: unknown image format")


def read_image(path: Path) -> Image:
    p = str(path).lower()
    if p.endswith(".gif"):
        return read_gif_frame(Path(path))
    if p.endswith(".y4m"):
        return read_y4m_frame(Path(path))
    return read_png(Path(path))


# ----------------------------------------------------------------------------------------------
# Radiance HDR
# ----------------------------------------------------------------------------------------------


def _rgbe(r: float, g: float, b: float) -> Tuple[int, int, int, int]:
    import math

    m = max(r, g, b)
    if m < 1e-32:
        return 0, 0, 0, 0
    mant, exp = math.frexp(m)
    s = mant * 256.0 / m
    return int(r * s), int(g * s), int(b * s), exp + 128


def write_hdr(path: Path, w: int, h: int, pixel: Callable[[int, int], Tuple[float, float, float]]) -> None:
    """Radiance .hdr, new-style run-length scanlines (literal runs only), top row first."""
    out = bytearray(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n" + f"-Y {h} +X {w}\n".encode())
    for y in range(h):
        row = [_rgbe(*pixel(x, y)) for x in range(w)]
        out += bytes([2, 2, w >> 8, w & 255])
        for c in range(4):
            chan = bytes(p[c] for p in row)
            for i in range(0, w, 128):
                run = chan[i:i + 128]
                out += bytes([len(run)]) + run
    Path(path).write_bytes(bytes(out))


# ----------------------------------------------------------------------------------------------
# Contact sheet
# ----------------------------------------------------------------------------------------------

_FONT = {  # 5x7, rows top to bottom, bit 4 = left column
    "A": "0E 11 11 1F 11 11 11", "B": "1E 11 11 1E 11 11 1E", "C": "0E 11 10 10 10 11 0E",
    "D": "1C 12 11 11 11 12 1C", "E": "1F 10 10 1E 10 10 1F", "F": "1F 10 10 1E 10 10 10",
    "G": "0E 11 10 17 11 11 0F", "H": "11 11 11 1F 11 11 11", "I": "0E 04 04 04 04 04 0E",
    "J": "07 02 02 02 02 12 0C", "K": "11 12 14 18 14 12 11", "L": "10 10 10 10 10 10 1F",
    "M": "11 1B 15 15 11 11 11", "N": "11 11 19 15 13 11 11", "O": "0E 11 11 11 11 11 0E",
    "P": "1E 11 11 1E 10 10 10", "Q": "0E 11 11 11 15 12 0D", "R": "1E 11 11 1E 14 12 11",
    "S": "0F 10 10 0E 01 01 1E", "T": "1F 04 04 04 04 04 04", "U": "11 11 11 11 11 11 0E",
    "V": "11 11 11 11 11 0A 04", "W": "11 11 11 15 15 15 0A", "X": "11 11 0A 04 0A 11 11",
    "Y": "11 11 0A 04 04 04 04", "Z": "1F 01 02 04 08 10 1F", "0": "0E 11 13 15 19 11 0E",
    "1": "04 0C 04 04 04 04 0E", "2": "0E 11 01 02 04 08 1F", "3": "1F 02 04 02 01 11 0E",
    "4": "02 06 0A 12 1F 02 02", "5": "1F 10 1E 01 01 11 0E", "6": "06 08 10 1E 11 11 0E",
    "7": "1F 01 02 04 08 08 08", "8": "0E 11 11 0E 11 11 0E", "9": "0E 11 11 0F 01 02 0C",
    " ": "00 00 00 00 00 00 00", ".": "00 00 00 00 00 0C 0C", "-": "00 00 00 1F 00 00 00",
    ":": "00 0C 0C 00 0C 0C 00", "/": "00 01 02 04 08 10 00", "(": "02 04 08 08 08 04 02",
    ")": "08 04 02 02 02 04 08", "%": "18 19 02 04 08 13 03", "+": "00 04 04 1F 04 04 00",
    "=": "00 00 1F 00 1F 00 00", "_": "00 00 00 00 00 00 1F", ",": "00 00 00 00 0C 04 08",
}
_GLYPHS = {k: [int(x, 16) for x in v.split()] for k, v in _FONT.items()}


def draw_text(img: bytearray, w: int, x0: int, y0: int, text: str, scale: int = 2, color=(20, 20, 20)) -> None:
    h = len(img) // (w * 3)
    for n, ch in enumerate(text.upper()):
        rows = _GLYPHS.get(ch, _GLYPHS[" "])
        for ry, bits in enumerate(rows):
            for rx in range(5):
                if bits & (16 >> rx):
                    for sy in range(scale):
                        for sx in range(scale):
                            x = x0 + (n * 6 + rx) * scale + sx
                            y = y0 + ry * scale + sy
                            if 0 <= x < w and 0 <= y < h:
                                o = (y * w + x) * 3
                                img[o:o + 3] = bytes(color)


def thumbnail(src: Image, tw: int, th: int) -> Image:
    """Box-filtered downscale that keeps the aspect ratio inside tw x th."""
    w, h, px = src
    s = max(w / tw, h / th, 1.0)
    ow, oh = max(1, int(w / s)), max(1, int(h / s))
    out = bytearray(ow * oh * 3)
    for y in range(oh):
        y0, y1 = int(y * s), max(int(y * s) + 1, int((y + 1) * s))
        for x in range(ow):
            x0, x1 = int(x * s), max(int(x * s) + 1, int((x + 1) * s))
            acc = [0, 0, 0]
            n = 0
            for yy in range(y0, min(y1, h)):
                base = (yy * w + x0) * 3
                for xx in range(x1 - x0):
                    o = base + xx * 3
                    acc[0] += px[o]
                    acc[1] += px[o + 1]
                    acc[2] += px[o + 2]
                    n += 1
            o = (y * ow + x) * 3
            n = max(n, 1)
            out[o:o + 3] = bytes((acc[0] // n, acc[1] // n, acc[2] // n))
    return ow, oh, out


def contact_sheet(path: Path, title: str, rows: Sequence[Tuple[str, Sequence[Tuple[str, str, Optional[Path]]]]],
                  tile_w: int = 360, tile_h: int = 280) -> None:
    """rows: (row label, [(caption line 1, caption line 2, image path or None for a grey 'pending' tile)])."""
    pad, cap, head = 10, 40, 34
    ncol = max(len(r[1]) for r in rows)
    w = pad + ncol * (tile_w + pad)
    row_h = 22 + cap + tile_h + pad
    h = head + len(rows) * row_h + pad
    img = bytearray(b"\xff" * (w * h * 3))
    draw_text(img, w, pad, 10, title, 2)
    for r, (label, cells) in enumerate(rows):
        y0 = head + r * row_h
        draw_text(img, w, pad, y0 + 4, label, 2, (0, 60, 140))
        for c, (cap1, cap2, src) in enumerate(cells):
            x0 = pad + c * (tile_w + pad)
            draw_text(img, w, x0, y0 + 24, cap1, 2)
            draw_text(img, w, x0, y0 + 42, cap2, 1, (90, 90, 90))
            ty = y0 + 22 + cap
            tile: Optional[Image] = None
            if src is not None and Path(src).exists():
                try:
                    tile = thumbnail(read_image(Path(src)), tile_w, tile_h)
                except Exception:  # noqa: BLE001 - an unreadable output still gets a tile
                    tile = None
            if tile is None:
                for yy in range(tile_h):
                    o = ((ty + yy) * w + x0) * 3
                    img[o:o + tile_w * 3] = b"\xe4" * (tile_w * 3)
                draw_text(img, w, x0 + 20, ty + tile_h // 2 - 8, "pending feature" if src is None else "no output", 2, (120, 120, 120))
                continue
            tw, th_, tpx = tile
            ox, oy = x0 + (tile_w - tw) // 2, ty + (tile_h - th_) // 2
            for yy in range(th_):
                o = ((oy + yy) * w + ox) * 3
                img[o:o + tw * 3] = tpx[yy * tw * 3:(yy + 1) * tw * 3]
    write_png(path, w, h, bytes(img))
