"""Made-up online-course videos for the preview panel in the promo recordings.

They look like a recorded lecture: slides with typeset formulas (Cambria Math), diagrams computed
from the physics (field lines of a conducting sphere), the lecturer's pen notes drawn stroke by stroke,
a laser pointer that moves and rests, and a page turn half-way. Drawn at twice the size and scaled
down (no jagged lines). No real course material: a small “示例课程” mark stays in the corner.

  python lecture.py [gauss|conductor|practice …]   → promo/shots/lecture/<name>.mp4 (1280x720, 16 s)
"""
from __future__ import annotations

import math
import subprocess
import sys
from functools import lru_cache
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
OUT = HERE / "shots" / "lecture"
FONT = r"C:\Windows\Fonts\NotoSansSC-VF.ttf"
CAMBRIA = r"C:\Windows\Fonts\cambria.ttc"          # index 1: Cambria Math
CAMBRIA_I = r"C:\Windows\Fonts\cambriai.ttf"
CAMBRIA_BI = r"C:\Windows\Fonts\cambriaz.ttf"
W, H, FPS, SECONDS = 1280, 720, 30, 16
S = 2                                               # drawn at S times the size, then scaled down
TURN = 8.0                                          # the page turns here

INK = (28, 32, 42)
SOFT = (88, 96, 110)
FAINT = (150, 156, 168)
PEN = (214, 38, 48)
PAPER_TOP, PAPER_BOTTOM = (253, 253, 251), (246, 247, 244)


def ffmpeg() -> str:
    tools = HERE / ".tools" / "ffmpeg-env" / "Lib" / "site-packages" / "imageio_ffmpeg" / "binaries"
    return str(next(tools.glob("ffmpeg-*.exe")))


# ---------- small helpers (coordinates are in 1280x720 units; z() scales them) ----------
def z(v: float) -> int:
    return int(round(v * S))


def zp(pts):
    return [(x * S, y * S) for x, y in pts]


def clamp(x, a=0.0, b=1.0):
    return max(a, min(b, x))


def ease(x: float) -> float:
    x = clamp(x)
    return 1 - (1 - x) ** 3


def smooth(x: float) -> float:
    x = clamp(x)
    return x * x * (3 - 2 * x)


@lru_cache(maxsize=128)
def font(size: float, weight: int = 400) -> ImageFont.FreeTypeFont:
    f = ImageFont.truetype(FONT, z(size))
    try:
        f.set_variation_by_axes([weight])
    except Exception:  # noqa: BLE001 - not a variable font: default weight
        pass
    return f


@lru_cache(maxsize=128)
def mfont(kind: str, size: float) -> ImageFont.FreeTypeFont:
    if kind == "i":
        return ImageFont.truetype(CAMBRIA_I, z(size))
    if kind == "b":
        return ImageFont.truetype(CAMBRIA_BI, z(size))
    if kind == "c":
        return font(size, 450)
    return ImageFont.truetype(CAMBRIA, z(size), index=1)


def rgba(c, a: float):
    return tuple(c[:3]) + (int(255 * clamp(a)),)


def glyphs(d, xy, s, f, color, a=1.0, anchor="la"):
    """Text with an opacity: ImageDraw.text ignores the alpha of the colour, so the glyph mask is
    scaled instead (xy in drawing pixels)."""
    if a <= 0.004 or not s:
        return
    mask, (ox, oy) = f.getmask2(s, anchor=anchor, mode="L")
    m = Image.frombytes("L", mask.size, bytes(mask))
    if a < 0.999:
        m = m.point(lambda v: int(v * a))
    d.bitmap((xy[0] + ox, xy[1] + oy), m, fill=tuple(color[:3]))


def text(d, xy, s, size, color, a=1.0, weight=400, anchor="la"):
    glyphs(d, (z(xy[0]), z(xy[1])), s, font(size, weight), color, a, anchor)


def arrowhead(d, x0, y0, x1, y1, color, size=11):
    ang = math.atan2(y1 - y0, x1 - x0)
    pts = [(x1, y1),
           (x1 - size * math.cos(ang - 0.42), y1 - size * math.sin(ang - 0.42)),
           (x1 - size * 0.7 * math.cos(ang), y1 - size * 0.7 * math.sin(ang)),
           (x1 - size * math.cos(ang + 0.42), y1 - size * math.sin(ang + 0.42))]
    d.polygon(zp(pts), fill=color)


def arrow(d, x0, y0, x1, y1, color, width=2.2, head=11):
    ang = math.atan2(y1 - y0, x1 - x0)
    d.line(zp([(x0, y0), (x1 - head * 0.6 * math.cos(ang), y1 - head * 0.6 * math.sin(ang))]), fill=color, width=z(width))
    arrowhead(d, x0, y0, x1, y1, color, head)


# ---------- typeset formulas ----------
# tokens: ("i", "E") italic, ("r", "=") upright (Cambria Math), ("b", "E") bold italic (vectors),
# ("c", "内") Chinese, ("sub", [...]), ("sup", [...]), ("frac", [...], [...]), ("big", "∮"), ("sp", em)
def _lay(tokens, size, x=0.0, dy=0.0, ops=None, bars=None):
    ops = [] if ops is None else ops
    bars = [] if bars is None else bars
    asc, desc = size * 0.72, size * 0.24
    for tok in tokens:
        kind = tok[0]
        if kind in ("i", "r", "b", "c"):
            f = mfont(kind, size)
            ops.append((x, dy, kind, tok[1], size))
            x += f.getlength(tok[1]) / S + (size * 0.04 if kind == "i" else 0)
        elif kind == "sp":
            x += size * tok[1]
        elif kind == "big":
            bs = size * 1.45
            ops.append((x, dy + size * 0.12, "r", tok[1], bs))
            x += mfont("r", bs).getlength(tok[1]) / S
            asc, desc = max(asc, bs * 0.8), max(desc, bs * 0.3)
        elif kind in ("sub", "sup"):
            ss = size * 0.62
            off = size * 0.22 if kind == "sub" else -size * 0.4
            w, a2, d2 = _lay(tok[1], ss, x, dy + off, ops, bars)
            x = w
            if kind == "sup":
                asc = max(asc, -off + a2)
            else:
                desc = max(desc, off + d2)
        elif kind == "frac":
            fs = size * 0.86
            nw, na, nd = _measure(tok[1], fs)
            dw, da, dd = _measure(tok[2], fs)
            wide = max(nw, dw) + size * 0.3
            axis = dy - size * 0.27
            _lay(tok[1], fs, x + (wide - nw) / 2, axis - size * 0.16 - nd, ops, bars)
            _lay(tok[2], fs, x + (wide - dw) / 2, axis + size * 0.16 + da, ops, bars)
            bars.append((x + size * 0.05, x + wide - size * 0.05, axis, size * 0.055))
            asc = max(asc, -(axis - size * 0.16 - nd - na) + dy)
            desc = max(desc, axis + size * 0.16 + da + dd - dy)
            x += wide
    return x, asc, desc


def _measure(tokens, size):
    w, a, d = _lay(tokens, size)
    return w, a, d


def formula(d, x, baseline, tokens, size, color=INK, a=1.0) -> float:
    ops, bars = [], []
    w, _, _ = _lay(tokens, size, x, 0.0, ops, bars)
    for ox, oy, kind, s, sz in ops:
        glyphs(d, (z(ox), z(baseline + oy)), s, mfont(kind, sz), color, a, "ls")
    for x0, x1, y, th in bars:
        d.rectangle((z(x0), z(baseline + y - th / 2), z(x1), z(baseline + y + th / 2)), fill=rgba(color, a))
    return w - x


# ---------- the lecturer's pen and pointer ----------
def wobble(pts, seed: int, amp=1.6):
    rng = np.random.default_rng(seed)
    out = []
    for i, (x, y) in enumerate(pts):
        out.append((x + amp * math.sin(i * 0.7 + seed) + rng.normal(0, amp * 0.25),
                    y + amp * math.cos(i * 0.5 + seed) + rng.normal(0, amp * 0.25)))
    return out


def pen(d, pts, t0, dur, t, width=4.2, color=PEN):
    """A stroke written from t0 over dur seconds (it stays afterwards)."""
    u = smooth((t - t0) / dur)
    if u <= 0 or len(pts) < 2:
        return
    n = max(2, int(len(pts) * u))
    part = pts[:n]
    d.line(zp(part), fill=color + (235,), width=z(width), joint="curve")
    for x, y in (part[0], part[-1]):
        r = width / 2
        d.ellipse((z(x - r), z(y - r), z(x + r), z(y + r)), fill=color + (235,))


def underline(x0, x1, y, seed):
    n = 40
    return wobble([(x0 + (x1 - x0) * i / (n - 1), y + 2.5 * math.sin(i / (n - 1) * math.pi * 0.9)) for i in range(n)], seed, 1.0)


def ring(cx, cy, rx, ry, seed, turns=1.12):
    n = 90
    return wobble([(cx + rx * math.cos(-2.2 + turns * 2 * math.pi * i / (n - 1)) * (1 + 0.04 * i / n),
                    cy + ry * math.sin(-2.2 + turns * 2 * math.pi * i / (n - 1))) for i in range(n)], seed, 1.4)


def laser(img: Image.Image, t: float, keys) -> None:
    """keys: [(time, x, y)]: the dot glides between them (eased) and rests on each."""
    if t < keys[0][0] - 0.3 or t > keys[-1][0] + 0.6:
        return
    x, y = keys[0][1], keys[0][2]
    for (t0, x0, y0), (t1, x1, y1) in zip(keys, keys[1:]):
        if t >= t1:
            x, y = x1, y1
            continue
        if t > t0 + 0.35:                       # rest a little, then move
            u = smooth((t - t0 - 0.35) / max(0.2, (t1 - t0 - 0.35) * 0.7))
            x, y = x0 + (x1 - x0) * u, y0 + (y1 - y0) * u
            x += math.sin(t * 9.0) * 0.6       # a hand is never quite still
            y += math.cos(t * 7.3) * 0.6
        else:
            x, y = x0, y0
        break
    fade = min(clamp((t - keys[0][0] + 0.3) / 0.3), clamp((keys[-1][0] + 0.6 - t) / 0.3))
    glow = Image.new("RGBA", img.size, (0, 0, 0, 0))
    g = ImageDraw.Draw(glow)
    g.ellipse((z(x - 15), z(y - 15), z(x + 15), z(y + 15)), fill=(255, 40, 40, int(70 * fade)))
    glow = glow.filter(ImageFilter.GaussianBlur(z(6)))
    g = ImageDraw.Draw(glow)
    g.ellipse((z(x - 5), z(y - 5), z(x + 5), z(y + 5)), fill=(255, 70, 60, int(255 * fade)))
    g.ellipse((z(x - 2), z(y - 2), z(x + 2), z(y + 2)), fill=(255, 220, 210, int(255 * fade)))
    img.paste(glow, (0, 0), glow)


# ---------- the slide ----------
@lru_cache(maxsize=1)
def paper() -> Image.Image:
    g = np.linspace(0, 1, H * S)[:, None, None]
    top, bot = np.array(PAPER_TOP, float), np.array(PAPER_BOTTOM, float)
    arr = (top + (bot - top) * g).repeat(W * S, 1)
    # RGB on purpose: ImageDraw only blends translucent colours onto an RGB image
    return Image.fromarray(arr.astype(np.uint8), "RGB")


def slide(course: str, chapter: str, title: str, accent, page: str, t: float):
    img = paper().copy()
    d = ImageDraw.Draw(img, "RGBA")
    # header: chapter chip, course, the sample mark
    chip = font(15, 600)
    cw = chip.getlength(chapter) / S + 22
    d.rounded_rectangle((z(64), z(30), z(64 + cw), z(56)), radius=z(13), fill=rgba(accent, 0.13))
    text(d, (64 + cw / 2, 43), chapter, 15, accent, weight=600, anchor="mm")
    text(d, (64 + cw + 14, 43), course, 16, SOFT, weight=450, anchor="lm")
    text(d, (W - 64, 43), "示例课程", 14, FAINT, anchor="rm")
    # title, with a short accent rule
    a = ease(t / 0.8)
    text(d, (62, 74 + (1 - a) * 8), title, 38, INK, a, weight=700)
    d.rounded_rectangle((z(64), z(136), z(64 + 64 * ease((t - 0.2) / 0.8)), z(140)), radius=z(2), fill=rgba(accent, 1))
    # footer
    d.line((z(64), z(H - 44), z(W - 64), z(H - 44)), fill=(225, 227, 232, 255), width=z(1))
    text(d, (64, H - 26), "示例课程 · 仅用于界面演示", 13, FAINT, anchor="lm")
    text(d, (W - 64, H - 26), page, 13, FAINT, anchor="rm")
    return img, d


def bullets(d, items, t, x=72, y=200, start=1.0, step=1.4, size=24, gap=50, accent=(66, 133, 244)):
    for i, s in enumerate(items):
        a = ease((t - start - i * step) / 0.6)
        if a <= 0:
            continue
        yy = y + i * gap
        dx = (1 - a) * 14
        d.rounded_rectangle((z(x), z(yy + 11), z(x + 7), z(yy + 18)), radius=z(2), fill=rgba(accent, a))
        text(d, (x + 22 + dx, yy), s, size, INK, a, weight=420)


def turn(page1, page2, t: float) -> Image.Image:
    """Page 1 until TURN, then page 2 (a short dissolve with a slight slide)."""
    if t < TURN - 0.25:
        return page1(t)
    if t > TURN + 0.25:
        return page2(t - TURN)
    u = smooth((t - (TURN - 0.25)) / 0.5)
    a, b = page1(t), page2(max(0.0, t - TURN))
    b = b.transform(b.size, Image.AFFINE, (1, 0, -z(24) * (1 - u), 0, 1, 0), resample=Image.BILINEAR,
                    fillcolor=PAPER_TOP)
    return Image.blend(a, b, u)


# =====================================================================
# 大学物理 2.4 高斯定理的应用
# =====================================================================
GREEN = (36, 150, 92)
RED = (210, 64, 56)
BLUE = (52, 110, 220)

GAUSS_LAW = [("big", "∮"), ("sub", [("i", "S")]), ("sp", 0.1), ("b", "E"), ("r", "·"), ("r", "d"), ("b", "S"),
             ("sp", 0.25), ("r", "="), ("sp", 0.25), ("frac", [("i", "q")], [("i", "ε"), ("sub", [("r", "0")])])]


def gauss_1(t: float) -> Image.Image:
    img, d = slide("大学物理（上）", "第 2 章  静电场", "2.4 高斯定理的应用", GREEN, "11 / 16", t)
    a = ease((t - 0.6) / 0.8)
    formula(d, 80, 238, GAUSS_LAW, 46, INK, a)
    text(d, (80, 290), "通过任一闭合曲面的电通量，只取决于面内的电荷", 19, SOFT, a)
    bullets(d, ["选取与电荷分布对称的闭合曲面", "面上各点 E 大小相等、沿法线方向", "由电通量直接求出场强"],
            t, y=360, start=2.4, step=1.2, accent=GREEN)
    # point charge, radial field, the Gaussian surface
    cx, cy = 925, 410
    grow = ease((t - 0.4) / 1.6)
    for i in range(16):
        ang = i * math.pi / 8 + 0.2
        L = 70 + 175 * grow
        x0, y0 = cx + 24 * math.cos(ang), cy + 24 * math.sin(ang)
        x1, y1 = cx + L * math.cos(ang), cy + L * math.sin(ang)
        d.line(zp([(x0, y0), (x1, y1)]), fill=rgba(RED, 0.55), width=z(1.8))
        m = 0.62
        arrowhead(d, x0, y0, x0 + (x1 - x0) * m, y0 + (y1 - y0) * m, rgba(RED, 0.75), 10)
    glow = 16 + 2 * math.sin(t * 3)
    d.ellipse((z(cx - glow), z(cy - glow), z(cx + glow), z(cy + glow)), fill=rgba(RED, 0.15))
    d.ellipse((z(cx - 11), z(cy - 11), z(cx + 11), z(cy + 11)), fill=RED + (255,))
    d.text((z(cx), z(cy + 1)), "+", font=font(18, 700), fill=(255, 255, 255, 255), anchor="mm")
    formula(d, cx + 14, cy - 18, [("i", "q")], 26, RED)
    rr = 150
    u = ease((t - 1.8) / 1.4)
    if u > 0:
        d.ellipse((z(cx - rr), z(cy - rr), z(cx + rr), z(cy + rr)), fill=rgba(GREEN, 0.06 * u))
        n = 48
        for k in range(int(n * u)):
            a0 = k * 360 / n
            d.arc((z(cx - rr), z(cy - rr), z(cx + rr), z(cy + rr)), a0, a0 + 360 / n * 0.6, fill=GREEN + (255,), width=z(2.6))
        lab = ease((t - 3.0) / 0.6)
        text(d, (cx - 228, cy - 142), "高斯面", 18, GREEN, lab, weight=600)
        formula(d, cx - 170, cy - 124, [("i", "S")], 22, GREEN, lab)
        # dS on the surface
        da = ease((t - 3.6) / 0.6)
        ang = -0.75
        px, py = cx + rr * math.cos(ang), cy + rr * math.sin(ang)
        if da > 0:
            arrow(d, px, py, px + 62 * da * math.cos(ang), py + 62 * da * math.sin(ang), rgba(BLUE, da), 2.6, 12)
            formula(d, px + 50, py - 34, [("r", "d"), ("b", "S")], 22, BLUE, da)
    # the lecturer's notes
    pen(d, underline(80, 365, 270, 3), 3.1, 0.7, t)
    pen(d, ring(cx + 6, cy - 4, 48, 42, 7), 4.6, 0.8, t, width=3.6)
    laser(img, t, [(1.2, 300, 225), (2.6, 330, 375), (3.8, 330, 425), (5.2, cx + 30, cy - 20),
                   (6.6, cx - 150, cy - 120), (7.6, cx - 150, cy - 120)])
    return img


def gauss_2(t: float) -> Image.Image:
    img, d = slide("大学物理（上）", "第 2 章  静电场", "例题：点电荷的场强", GREEN, "12 / 16", t)
    rows = [
        [("big", "∮"), ("sp", 0.1), ("b", "E"), ("r", "·"), ("r", "d"), ("b", "S"), ("sp", 0.25), ("r", "="),
         ("sp", 0.25), ("i", "E"), ("sp", 0.12), ("r", "·"), ("sp", 0.12), ("r", "4π"), ("i", "r"), ("sup", [("r", "2")])],
        [("i", "E"), ("sp", 0.12), ("r", "·"), ("sp", 0.12), ("r", "4π"), ("i", "r"), ("sup", [("r", "2")]),
         ("sp", 0.25), ("r", "="), ("sp", 0.25), ("frac", [("i", "q")], [("i", "ε"), ("sub", [("r", "0")])])],
        [("i", "E"), ("sp", 0.25), ("r", "="), ("sp", 0.25),
         ("frac", [("i", "q")], [("r", "4π"), ("i", "ε"), ("sub", [("r", "0")]), ("i", "r"), ("sup", [("r", "2")])])],
    ]
    ys = [240, 345, 465]
    for i, (row, y) in enumerate(zip(rows, ys)):
        a = ease((t - 0.6 - i * 1.3) / 0.7)
        formula(d, 84 + (1 - a) * 14, y, row, 40, INK, a)
    text(d, (84, 548), "场强与距离的平方成反比", 19, SOFT, ease((t - 4.4) / 0.7))
    pen(d, ring(205, 452, 140, 54, 11, 1.08), 4.2, 0.9, t, width=3.8)
    # E–r graph
    ox, oy, gw, gh = 720, 560, 460, 330
    ga = ease((t - 0.8) / 0.8)
    arrow(d, ox, oy, ox + gw, oy, rgba(INK, ga), 2, 12)
    arrow(d, ox, oy, ox, oy - gh, rgba(INK, ga), 2, 12)
    formula(d, ox + gw - 6, oy + 30, [("i", "r")], 24, INK, ga)
    formula(d, ox - 30, oy - gh + 12, [("i", "E")], 24, INK, ga)
    formula(d, ox - 22, oy + 26, [("i", "O")], 20, SOFT, ga)
    for k in range(1, 5):
        gx = ox + k * gw / 5
        d.line((z(gx), z(oy - gh + 20), z(gx), z(oy)), fill=rgba((220, 223, 230), ga), width=z(1))
    cu = ease((t - 2.0) / 2.2)
    pts = []
    for i in range(160):
        r = 0.32 + i / 159 * 4.3
        x = ox + r * gw / 5
        y = oy - min(gh - 24, 0.32 * gh / (r * r) * 0.62 + 4)
        pts.append((x, y))
    n = max(2, int(len(pts) * cu))
    if cu > 0:
        d.line(zp(pts[:n]), fill=BLUE + (255,), width=z(3.2), joint="curve")
        lx, ly = pts[n - 1]
        d.ellipse((z(lx - 4.5), z(ly - 4.5), z(lx + 4.5), z(ly + 4.5)), fill=BLUE + (255,))
    la = ease((t - 4.2) / 0.6)
    formula(d, ox + 150, oy - 190, [("i", "E"), ("sp", 0.2), ("r", "∝"), ("sp", 0.2),
                                    ("frac", [("r", "1")], [("i", "r"), ("sup", [("r", "2")])])], 28, BLUE, la)
    laser(img, t, [(0.9, 170, 230), (2.2, 250, 335), (3.4, 230, 455), (5.0, ox + 120, oy - 170), (7.0, ox + 300, oy - 40)])
    return img


def gauss(t: float) -> Image.Image:
    return turn(gauss_1, gauss_2, t)


# =====================================================================
# 大学物理 3.2 导体的静电平衡
# =====================================================================
@lru_cache(maxsize=1)
def sphere_lines():
    """Field lines of a conducting sphere (radius R) in a uniform field along x: E = −∇φ with
    φ = −E0 (r − R³/r²) cos θ. Each line starts at the left edge; lines that hit the sphere stop there and
    are mirrored to leave it on the right (the picture is symmetric in x)."""
    cx, cy, R = 905.0, 410.0, 118.0

    def field(x, y):
        dx, dy = (x - cx) / R, (y - cy) / R
        r2 = dx * dx + dy * dy
        r5 = r2 ** 2.5
        ex = 1 + (2 * dx * dx - dy * dy) / r5
        ey = 3 * dx * dy / r5
        return ex, ey

    lines = []
    for k in range(-4, 5):
        y = cy + k * 44.0 + (22.0 if k == 0 else 0.0) * 0
        x = 560.0
        pts = [(x, y)]
        hit = False
        for _ in range(4000):
            ex, ey = field(x, y)
            n = math.hypot(ex, ey) or 1
            x += 2.0 * ex / n
            y += 2.0 * ey / n
            pts.append((x, y))
            if math.hypot(x - cx, y - cy) <= R + 1:
                hit = True
                break
            if x >= 2 * cx - 560:
                break
        if hit:
            mirror = [(2 * cx - px, py) for px, py in reversed(pts)]
            lines.append((pts, True))
            lines.append((mirror, False))
        else:
            lines.append((pts, None))
    return (cx, cy, R), lines


def _along(pts, s):
    """The point at fraction s of a polyline, and the direction there."""
    seg = np.hypot(np.diff([p[0] for p in pts]), np.diff([p[1] for p in pts]))
    cum = np.concatenate([[0], np.cumsum(seg)])
    target = s * cum[-1]
    i = int(np.searchsorted(cum, target)) - 1
    i = max(0, min(i, len(pts) - 2))
    return pts[i], pts[i + 1]


@lru_cache(maxsize=1)
def metal_ball(R: float) -> Image.Image:
    n = z(2 * R)
    yy, xx = np.mgrid[0:n, 0:n] / n * 2 - 1
    r = np.hypot(xx, yy)
    light = np.clip(1 - np.hypot(xx + 0.35, yy + 0.4) * 0.75, 0, 1)
    base = 168 + 70 * light ** 1.6
    arr = np.stack([base - 6, base, base + 12, np.where(r <= 1, 255, 0)], -1).clip(0, 255).astype(np.uint8)
    ball = Image.fromarray(arr, "RGBA")
    edge = Image.new("RGBA", ball.size, (0, 0, 0, 0))
    ImageDraw.Draw(edge).ellipse((1, 1, n - 2, n - 2), outline=(96, 104, 120, 255), width=z(2.2))
    ball.alpha_composite(edge)
    return ball


def conductor_1(t: float) -> Image.Image:
    img, d = slide("大学物理（上）", "第 3 章  导体与电介质", "3.2 导体的静电平衡", BLUE, "7 / 18", t)
    (cx, cy, R), lines = sphere_lines()
    la = ease((t - 0.4) / 1.2)
    for pts, into in lines:
        d.line(zp(pts), fill=rgba((96, 130, 205), 0.55 * la), width=z(1.8), joint="curve")
        for j in range(3):                                       # arrows drift along the lines
            s = ((j + 0.5) / 3 + t * 0.045) % 1.0
            if into is True and s > 0.92 or into is False and s < 0.08:
                continue
            p0, p1 = _along(pts, s)
            arrowhead(d, *p0, *p1, rgba((70, 105, 190), 0.85 * la), 10)
    ball = metal_ball(R)
    img.paste(ball, (z(cx - R), z(cy - R)), ball)
    d = ImageDraw.Draw(img, "RGBA")
    b = ease((t - 2.0) / 1.4)
    for i in range(9):
        ang = math.pi * (0.62 + 0.76 * i / 8)
        x, y = cx + (R - 16) * math.cos(ang), cy - (R - 16) * math.sin(ang)
        glyphs(d, (z(x), z(y)), "−", font(24, 700), BLUE, b, "mm")
        glyphs(d, (z(2 * cx - x), z(y)), "+", font(24, 700), RED, b, "mm")
    c = ease((t - 3.4) / 0.8)
    formula(d, cx - 58, cy + 12, [("i", "E"), ("sub", [("c", "内")]), ("sp", 0.25), ("r", "="), ("sp", 0.25), ("r", "0")], 34, INK, c)
    arrow(d, 600, 200, 690, 200, rgba(INK, la), 2.4, 13)
    formula(d, 700, 210, [("b", "E"), ("sub", [("r", "0")])], 26, INK, la)
    bullets(d, ["导体内部场强处处为零", "导体是等势体，表面是等势面", "净电荷只分布在外表面", "表面附近场强垂直于表面"],
            t, y=200, start=4.2, step=0.9, size=23, accent=BLUE)
    pen(d, ring(cx - 2, cy, 82, 34, 5), 4.6, 0.8, t, width=3.6)
    pen(d, underline(94, 320, 236, 9), 5.8, 0.6, t)
    laser(img, t, [(0.8, 640, 330), (2.2, cx - R - 6, cy - 30), (3.4, cx + 10, cy), (5.0, 200, 222), (7.4, 230, 322)])
    return img


def conductor_2(t: float) -> Image.Image:
    img, d = slide("大学物理（上）", "第 3 章  导体与电介质", "表面电荷与尖端放电", BLUE, "8 / 18", t)
    text(d, (72, 180), "电荷面密度与曲率有关：越尖的地方电荷越密", 22, INK, ease((t - 0.5) / 0.6), weight=450)
    formula(d, 84, 270, [("i", "E"), ("sp", 0.25), ("r", "="), ("sp", 0.25),
                         ("frac", [("i", "σ")], [("i", "ε"), ("sub", [("r", "0")])])], 40, INK, ease((t - 1.2) / 0.7))
    bullets(d, ["尖端附近场强很大", "空气被击穿：尖端放电", "应用：避雷针"], t, y=330, start=2.4, step=1.0, accent=BLUE)
    # a pear-shaped conductor, charges denser at the tip
    cx, cy = 900, 420
    outline = []
    for i in range(240):
        th = 2 * math.pi * i / 240
        r = 120 * (1 - 0.55 * max(0.0, math.cos(th)) ** 3) + 0 * th
        x = cx - 40 + r * math.cos(th) * (1 + 0.9 * max(0.0, math.cos(th)) ** 6)
        y = cy + r * math.sin(th) * 0.92
        outline.append((x, y))
    sa = ease((t - 0.6) / 0.8)
    d.polygon(zp(outline), fill=rgba((214, 220, 232), sa), outline=rgba((96, 104, 120), sa), width=z(2.2))
    ca = ease((t - 1.8) / 1.6)
    k = 0.0
    while k < 1.0:
        p = outline[int(k * 239)]
        th = 2 * math.pi * k
        dens = 1 + 5 * max(0.0, math.cos(th)) ** 4
        nx, ny = cx - 40 - p[0], cy - p[1]
        nn = math.hypot(nx, ny) or 1
        glyphs(d, (z(p[0] + 13 * nx / nn), z(p[1] + 13 * ny / nn)), "+", font(16, 700), RED, ca, "mm")
        k += 0.028 / dens
    tipx = max(x for x, _ in outline)
    ea = ease((t - 3.4) / 0.8)
    for ang in (-0.5, -0.25, 0, 0.25, 0.5):
        arrow(d, tipx + 6, cy, tipx + 6 + 80 * ea * math.cos(ang), cy + 80 * ea * math.sin(ang), rgba(RED, ea), 2, 10)
    pen(d, ring(tipx - 20, cy, 50, 40, 13), 4.4, 0.8, t, width=3.6)
    laser(img, t, [(0.6, 200, 195), (1.8, 150, 262), (3.2, tipx - 20, cy - 10), (6.0, 160, 345)])
    return img


def conductor(t: float) -> Image.Image:
    return turn(conductor_1, conductor_2, t)


# =====================================================================
# 马克思主义基本原理 4.1 实践的本质与基本特征
# =====================================================================
MAROON = (178, 46, 52)


def card(img, box, fill, a, radius=16, shadow=True):
    x0, y0, x1, y1 = box
    if shadow:
        sh = Image.new("RGBA", img.size, (0, 0, 0, 0))
        ImageDraw.Draw(sh).rounded_rectangle((z(x0), z(y0 + 6), z(x1), z(y1 + 6)), radius=z(radius), fill=(30, 30, 40, int(40 * a)))
        sh = sh.filter(ImageFilter.GaussianBlur(z(8)))
        img.paste(sh, (0, 0), sh)
    ImageDraw.Draw(img, "RGBA").rounded_rectangle((z(x0), z(y0), z(x1), z(y1)), radius=z(radius), fill=rgba(fill, a))


def practice_1(t: float) -> Image.Image:
    img, d = slide("马克思主义基本原理", "第 4 章  认识论", "4.1 实践的本质", MAROON, "3 / 12", t)
    text(d, (72, 190), "实践是人能动地改造世界的", 24, INK, ease((t - 0.6) / 0.6), weight=450)
    text(d, (72, 228), "客观物质性活动", 24, INK, ease((t - 0.9) / 0.6), weight=450)
    bullets(d, ["认识从实践中产生", "认识随实践而发展", "实践是检验认识的标准"], t, y=310, start=4.0, step=1.0, accent=MAROON)
    labels = ["实践", "认识", "再实践", "再认识"]
    cx, cy, R = 905, 415, 150
    for i, lab in enumerate(labels):
        a = ease((t - 0.8 - i * 0.7) / 0.6)
        ang = -math.pi / 2 + i * math.pi / 2
        x, y = cx + R * math.cos(ang), cy + R * math.sin(ang)
        card(img, (x - 72, y - 30 + (1 - a) * 10, x + 72, y + 30 + (1 - a) * 10), (255, 255, 255), a)
        d = ImageDraw.Draw(img, "RGBA")
        d.rounded_rectangle((z(x - 72), z(y - 30 + (1 - a) * 10), z(x + 72), z(y + 30 + (1 - a) * 10)),
                            radius=z(16), outline=rgba(MAROON, a * 0.6), width=z(1.6))
        text(d, (x, y + (1 - a) * 10), lab, 22, MAROON, a, weight=650, anchor="mm")
    b = ease((t - 3.4) / 0.8)
    for i in range(4):
        a0 = -math.pi / 2 + i * math.pi / 2 + 0.5
        a1 = a0 + math.pi / 2 - 1.0
        pts = [(cx + R * math.cos(a0 + (a1 - a0) * s / 30), cy + R * math.sin(a0 + (a1 - a0) * s / 30)) for s in range(31)]
        d.line(zp(pts), fill=rgba(MAROON, b * 0.8), width=z(2.4), joint="curve")
        arrowhead(d, *pts[-3], *pts[-1], rgba(MAROON, b), 12)
    spin = -math.pi / 2 + (t - 3.4) * 0.9
    if b > 0:
        dx, dy = cx + R * math.cos(spin), cy + R * math.sin(spin)
        d.ellipse((z(dx - 6), z(dy - 6), z(dx + 6), z(dy + 6)), fill=rgba(MAROON, b))
    text(d, (cx, cy), "循环往复", 18, SOFT, b, anchor="mm")
    pen(d, underline(72, 345, 262, 21), 2.2, 0.7, t)
    laser(img, t, [(0.7, 120, 205), (2.0, cx, cy - R), (3.0, cx + R, cy), (4.3, cx, cy + R), (6.0, 160, 330)])
    return img


def practice_2(t: float) -> Image.Image:
    img, d = slide("马克思主义基本原理", "第 4 章  认识论", "实践的基本特征", MAROON, "4 / 12", t)
    items = [("客观实在性", "实践的要素、过程和结果都是客观的"),
             ("自觉能动性", "实践是有目的、有意识的活动"),
             ("社会历史性", "实践随社会历史条件发展变化")]
    for i, (head, sub) in enumerate(items):
        a = ease((t - 0.6 - i * 1.0) / 0.7)
        x0 = 72 + i * 384
        card(img, (x0, 210 + (1 - a) * 16, x0 + 360, 470 + (1 - a) * 16), (255, 255, 255), a)
        d = ImageDraw.Draw(img, "RGBA")
        y = 210 + (1 - a) * 16
        d.ellipse((z(x0 + 28), z(y + 30), z(x0 + 76), z(y + 78)), fill=rgba(MAROON, 0.12 * a))
        text(d, (x0 + 52, y + 54), str(i + 1), 22, MAROON, a, weight=700, anchor="mm")
        text(d, (x0 + 28, y + 104), head, 28, INK, a, weight=700)
        text(d, (x0 + 28, y + 158), sub[:9], 19, SOFT, a)
        text(d, (x0 + 28, y + 188), sub[9:], 19, SOFT, a)
    text(d, (72, 530), "三者统一于具体的实践活动之中", 22, INK, ease((t - 4.0) / 0.7), weight=450)
    pen(d, underline(100, 240, 352, 31), 4.8, 0.6, t)
    laser(img, t, [(0.8, 160, 330), (2.0, 540, 330), (3.0, 930, 330), (4.6, 250, 545), (6.5, 300, 545)])
    return img


def practice(t: float) -> Image.Image:
    return turn(practice_1, practice_2, t)


LECTURES = {"conductor": conductor, "gauss": gauss, "practice": practice}


def frame(name: str, t: float) -> Image.Image:
    return LECTURES[name](t).convert("RGB").resize((W, H), Image.LANCZOS)


def render(name: str) -> Path:
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"{name}.mp4"
    proc = subprocess.Popen([ffmpeg(), "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                             "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-preset",
                             "medium", "-crf", "20", "-pix_fmt", "yuv420p", "-movflags", "+faststart",
                             str(path)], stdin=subprocess.PIPE)
    for i in range(FPS * SECONDS):
        # each page holds its last state for a moment, so a loop does not jump mid-sentence
        proc.stdin.write(np.asarray(frame(name, min(i / FPS, SECONDS - 1.0))).tobytes())
    proc.stdin.close()
    if proc.wait():
        raise SystemExit(f"ffmpeg failed for {name}")
    return path


def preview(names) -> Path:
    """A sheet of frames for checking: four moments of each lecture."""
    times = [1.2, 4.0, 6.5, 12.0]
    rows = [[frame(n, t).resize((640, 360), Image.LANCZOS) for t in times] for n in names]
    sheet = Image.new("RGB", (640 * len(times), 360 * len(rows)), (0, 0, 0))
    for r, row in enumerate(rows):
        for c, im in enumerate(row):
            sheet.paste(im, (c * 640, r * 360))
    path = OUT / "preview.png"
    OUT.mkdir(parents=True, exist_ok=True)
    sheet.save(path)
    return path


if __name__ == "__main__":
    args = sys.argv[1:]
    if args[:1] == ["preview"]:
        print(preview(args[1:] or list(LECTURES)))
    else:
        for n in (args or LECTURES):
            print(render(n))
