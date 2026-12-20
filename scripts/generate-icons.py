#!/usr/bin/env python3
"""Generate the app icons and splash from one procedural design (pure Python, no PIL).

Colours follow the liquid-glass theme: deep-navy canvas, gold crescent, soft cyan glow.
"""

import math
import struct
import zlib

NAVY_TOP = (10, 34, 54)
NAVY_BOTTOM = (5, 13, 24)
GOLD = (244, 217, 130)
GOLD_DEEP = (212, 168, 67)
CYAN = (56, 189, 248)


def lerp(a, b, t):
    return a + (b - a) * t


def mix(c1, c2, t):
    t = max(0.0, min(1.0, t))
    return tuple(lerp(c1[i], c2[i], t) for i in range(3))


def smoothstep(e0, e1, x):
    if e0 == e1:
        return 0.0
    t = max(0.0, min(1.0, (x - e0) / (e1 - e0)))
    return t * t * (3 - 2 * t)


def render(size, square=False, splash=False):
    w, h = size
    out = bytearray(w * h * 3)
    cx, cy = w / 2.0, h / 2.0
    scale = min(w, h) / 512.0
    for y in range(h):
        for x in range(w):
            u = x / w
            v = y / h
            col = mix(NAVY_TOP, NAVY_BOTTOM, smoothstep(0.0, 1.0, v))
            if square:
                # rounded-square canvas for the launcher tile
                r = 120.0 * scale
                dx = max(0.0, abs(x - cx) - (w / 2.0 - r))
                dy = max(0.0, abs(y - cy) - (h / 2.0 - r))
                d = math.hypot(dx, dy) - r
                if d > 0:
                    col = (0.0, 0.0, 0.0)
                edge = smoothstep(-2.0 * scale, 0.0, d)
                col = mix(col, (0.0, 0.0, 0.0), edge)

            # soft glows behind the glyph
            gx, gy = cx - 120 * scale, cy - 140 * scale
            gd = math.hypot(x - gx, y - gy) / (420 * scale)
            col = mix(col, CYAN, 0.22 * max(0.0, 1.0 - gd) ** 2)
            gx2, gy2 = cx + 140 * scale, cy + 120 * scale
            gd2 = math.hypot(x - gx2, y - gy2) / (380 * scale)
            col = mix(col, GOLD_DEEP, 0.18 * max(0.0, 1.0 - gd2) ** 2)

            if splash:
                col = mix(col, NAVY_BOTTOM, 0.35 * smoothstep(0.55, 1.0, v))

            # gold crescent: disc minus offset disc
            r_out = 150.0 * scale * (0.72 if splash else 1.0)
            ox = 62.0 * scale * (0.72 if splash else 1.0)
            oy = -20.0 * scale * (0.72 if splash else 1.0)
            d1 = math.hypot(x - cx, y - cy) - r_out
            d2 = math.hypot(x - (cx + ox), y - (cy + oy)) - r_out * 0.86
            crescent = max(d1, -d2)
            # soft outer glow then the solid crescent
            glow = max(0.0, 1.0 - max(0.0, crescent) / (26.0 * scale)) * 0.35
            col = mix(col, GOLD_DEEP, glow)
            inside = 1.0 - smoothstep(-1.0 * scale, 1.0 * scale, crescent)
            if inside > 0.0:
                grad = smoothstep(-r_out, r_out, (y - cy))
                gold = mix(GOLD, GOLD_DEEP, grad * 0.55)
                col = mix(col, gold, inside)

            # small four-point star beside the crescent
            sx, sy = cx + 128 * scale, cy - 108 * scale
            if splash:
                sx, sy = cx + 92 * scale, cy - 78 * scale
            star_r = 22.0 * scale * (0.72 if splash else 1.0)
            px = abs(x - sx)
            py = abs(y - sy)
            star = (px ** 0.5 + py ** 0.5) - star_r ** 0.5
            star_in = 1.0 - smoothstep(-1.0 * scale, 1.0 * scale, star)
            if star_in > 0.0:
                col = mix(col, GOLD, star_in)

            i = (y * w + x) * 3
            out[i] = int(max(0.0, min(255.0, col[0])))
            out[i + 1] = int(max(0.0, min(255.0, col[1])))
            out[i + 2] = int(max(0.0, min(255.0, col[2])))
    return out


def downsample(buf, w, h, factor):
    nw, nh = w // factor, h // factor
    out = bytearray(nw * nh * 3)
    for y in range(nh):
        for x in range(nw):
            r = g = b = 0
            for dy in range(factor):
                row = (y * factor + dy) * w
                for dx in range(factor):
                    i = (row + x * factor + dx) * 3
                    r += buf[i]
                    g += buf[i + 1]
                    b += buf[i + 2]
            n = factor * factor
            o = (y * nw + x) * 3
            out[o] = r // n
            out[o + 1] = g // n
            out[o + 2] = b // n
    return out, nw, nh


def write_png(path, w, h, rgb):
    def chunk(tag, data):
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    raw = bytearray()
    stride = w * 3
    for y in range(h):
        raw.append(0)
        raw.extend(rgb[y * stride : (y + 1) * stride])
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(bytes(raw), 9))
    png += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def main():
    for size, name in ((80, "icon.png"), (130, "largeIcon.png")):
        w = size * 4
        buf = render((w, w), square=True)
        small, sw, sh = downsample(buf, w, w, 4)
        write_png("pkg/" + name, sw, sh, small)
    sw, sh = 960, 540
    splash = render((sw, sh), square=False, splash=True)
    write_png("pkg/splash.png", sw, sh, splash)


if __name__ == "__main__":
    main()
