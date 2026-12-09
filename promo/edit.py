"""Edits the promo videos from the screen recordings (record.py) and the phone screenshots.

  python edit.py demo            [draft|final|sheet|web]   16:9, ~62 s: what is new in 1.3.6, then the running panel
  python edit.py tutorial        [draft|final|sheet|web]   16:9, ~86 s: installer, the four guide steps, 识别课程, 开始运行
  python edit.py phone-tutorial  [draft|final|sheet|web]   9:16, ~71 s: the phone guide, 识别课程, 开始运行
  python edit.py vertical        [draft|final|sheet|web]   9:16, ~25 s: 1.3.6 and the phone running, cut on the beat

Recordings: shots/rec/<name>.mp4 + .json from record.py (desktop: demo, tutorial, setup) and
phone_record.py (phone-demo, phone-tutorial); cuts and captions follow the marks the scripts wrote.
web: a small copy and a poster in site/media (after final).

Picture: the recorded window (or phone) on a quiet background, a camera that pushes in and pulls back,
the recorded cursor, small two-line captions at the bottom left. No title cards with blur.
Sound: Mixkit free-licence music and sound effects (promo/assets, not in the repository),
placed on what happens on screen (clicks, key presses, the quiz being submitted, …).

Output: out/<name>-1080p.mp4 (final), out/<name>-draft.mp4 (half size), out/<name>-sheet.png.
"""
from __future__ import annotations

import json
import math
import os
import subprocess
import sys
from functools import lru_cache
from multiprocessing import Pool
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
OUT = HERE / "out"
REC = HERE / "shots" / "rec"
ASSETS = HERE / "assets"
FONT = r"C:\Windows\Fonts\NotoSansSC-VF.ttf"
MONO = r"C:\Windows\Fonts\CascadiaMono.ttf"
ICON = HERE.parent / "assets" / "learning_plus.png"
FPS = 30
SR = 48000


def ffmpeg() -> str:
    tools = HERE / ".tools" / "ffmpeg-env" / "Lib" / "site-packages" / "imageio_ffmpeg" / "binaries"
    return str(next(tools.glob("ffmpeg-*.exe")))


# ---------- easing / keyframes ----------
def clamp(x, a=0.0, b=1.0):
    return a if x < a else b if x > b else x


def smooth(u):                      # ease-in-out (cubic)
    u = clamp(u)
    return 4 * u ** 3 if u < 0.5 else 1 - (-2 * u + 2) ** 3 / 2


def out_cubic(u):
    u = clamp(u)
    return 1 - (1 - u) ** 3


def out_expo(u):
    u = clamp(u)
    return 1.0 if u >= 1 else 1 - 2 ** (-10 * u)


def keyed(keys, t):
    """keys: [(t, value tuple)], eased between neighbours, held outside."""
    if t <= keys[0][0]:
        return keys[0][1]
    for (t0, a), (t1, b) in zip(keys, keys[1:]):
        if t <= t1:
            e = smooth((t - t0) / (t1 - t0)) if t1 > t0 else 1
            return tuple(x + (y - x) * e for x, y in zip(a, b))
    return keys[-1][1]


def lerp_color(a, b, u):
    return tuple(int(round(x + (y - x) * u)) for x, y in zip(a, b))


# ---------- type ----------
@lru_cache(maxsize=64)
def font(size: int, weight: int = 400, mono: bool = False):
    if mono:
        return ImageFont.truetype(MONO, size)
    f = ImageFont.truetype(FONT, size)
    try:
        f.set_variation_by_axes([weight])
    except Exception:  # noqa: BLE001
        pass
    return f


def text_layer(text, size, weight, color, mono=False):
    f = font(size, weight, mono)
    box = f.getbbox(text)
    im = Image.new("RGBA", (box[2] - box[0] + 8, size * 2), (0, 0, 0, 0))
    ImageDraw.Draw(im).text((4 - box[0], int(size * 0.35)), text, font=f, fill=color)
    return im


def put(canvas, im, x, y, alpha=1.0):
    if alpha <= 0:
        return
    if alpha < 1:
        im = im.copy()
        im.putalpha(im.getchannel("A").point(lambda v: int(v * alpha)))
    canvas.alpha_composite(im, (int(round(x)), int(round(y))))


# ---------- recordings ----------
class Reader:
    """Sequential frames from a recording; reopens with a seek when asked to go back or far ahead."""

    def __init__(self, path: Path, w: int, h: int) -> None:
        self.path, self.w, self.h = path, w, h
        self.proc = None
        self.pos = -1
        self.frame = None

    def _open(self, index: int) -> None:
        if self.proc:
            self.proc.kill()
        self.proc = subprocess.Popen([ffmpeg(), "-v", "error", "-ss", f"{index / FPS:.4f}", "-i", str(self.path),
                                      "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], stdout=subprocess.PIPE)
        self.pos = index - 1
        self.frame = None

    def get(self, index: int) -> np.ndarray:
        if self.proc is None or index < self.pos or index > self.pos + 90:
            self._open(index)
        n = self.w * self.h * 3
        while self.pos < index or self.frame is None:
            buf = self.proc.stdout.read(n)
            if len(buf) < n:
                break                     # past the end: keep the last frame
            self.frame = np.frombuffer(buf, np.uint8).reshape(self.h, self.w, 3)
            self.pos += 1
        return self.frame


@lru_cache(maxsize=4)
def recording(name: str) -> dict:
    return json.loads((REC / f"{name}.json").read_text(encoding="utf-8"))


def cursor_sprite(height: int) -> Image.Image:
    """A plain arrow (white, dark outline), drawn large and scaled down."""
    pts = [(0, 0), (0, 17.5), (4.2, 13.6), (7.0, 20.0), (9.6, 18.9), (6.9, 12.7), (12.5, 12.5)]
    s = 16
    im = Image.new("RGBA", (16 * s, 23 * s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    p = [(1.5 * s + x * s, 1.2 * s + y * s) for x, y in pts]
    d.polygon(p, fill=(20, 20, 22, 255))
    inner = [(1.5 * s + x * s, 1.2 * s + y * s) for x, y in
             [(1.2, 2.9), (1.2, 14.7), (4.6, 11.6), (7.5, 18.3), (8.2, 18.0), (5.3, 11.4), (9.7, 11.4)]]
    d.polygon(inner, fill=(255, 255, 255, 255))
    shadow = im.getchannel("A").filter(ImageFilter.GaussianBlur(s * 0.9))
    sh = Image.new("RGBA", im.size, (0, 0, 0, 0))
    sh.putalpha(shadow.point(lambda v: v * 0.35))
    base = Image.new("RGBA", im.size, (0, 0, 0, 0))
    base.alpha_composite(sh, (0, int(s * 0.6)))
    base.alpha_composite(im)
    w = max(4, int(base.width * height / base.height))
    return base.resize((w, height), Image.LANCZOS)


@lru_cache(maxsize=64)
def cursor_at(height: int) -> Image.Image:
    return cursor_sprite(height)


# ---------- the stage: a recorded window on a background ----------
LIGHT_BG = (236, 237, 240)
DARK_BG = (18, 18, 20)


def shadow_for(w: int, h: int, radius: int) -> Image.Image:
    pad = 80
    m = Image.new("L", (w // 4 + pad, h // 4 + pad), 0)
    ImageDraw.Draw(m).rounded_rectangle((pad // 2, pad // 2 + 6, pad // 2 + w // 4, pad // 2 + h // 4 + 6),
                                        radius=max(2, radius // 4), fill=255)
    return m.filter(ImageFilter.GaussianBlur(14))


class Stage:
    def __init__(self, rec: str, ow: int, oh: int) -> None:
        self.meta = recording(rec)
        self.sw, self.sh = self.meta["size"]
        self.reader = Reader(REC / f"{rec}.mp4", self.sw, self.sh)
        self.ow, self.oh = ow, oh
        self.shadow = shadow_for(self.sw, self.sh, 30)
        self.clicks = [e for e in self.meta["events"] if e["kind"] == "click"]

    def darkness(self, frame: np.ndarray) -> float:
        px = frame[self.sh // 2, 12].astype(float)          # left edge of the window (sidebar background)
        lum = (0.3 * px[0] + 0.59 * px[1] + 0.11 * px[2]) / 255
        return clamp((0.85 - lum) / 0.7)

    def render(self, src_t: float, cam, show_cursor: float = 1.0) -> tuple[Image.Image, float]:
        cx, cy, vw = cam
        idx = max(0, min(int(round(src_t * FPS)), len(self.meta["frames"]) - 1))
        frame = self.reader.get(idx)
        dark = self.darkness(frame)
        bg = lerp_color(LIGHT_BG, DARK_BG, dark)
        k = self.ow / vw
        wx, wy = self.ow / 2 - cx * k, self.oh / 2 - cy * k
        ww, wh = self.sw * k, self.sh * k
        canvas = Image.new("RGBA", (self.ow, self.oh), bg + (255,))
        covers = wx <= 0 and wy <= 0 and wx + ww >= self.ow and wy + wh >= self.oh
        if not covers:
            sh = self.shadow.resize((int(self.shadow.width * 4 * k), int(self.shadow.height * 4 * k)), Image.BILINEAR)
            a = 0.22 + 0.3 * dark
            layer = Image.new("RGBA", sh.size, (0, 0, 0, 0))
            layer.putalpha(sh.point(lambda v: int(v * a)))
            canvas.alpha_composite(layer, (int(wx - 160 * k), int(wy - 160 * k)))
        # visible part of the window
        x0, y0 = max(0, wx), max(0, wy)
        x1, y1 = min(self.ow, wx + ww), min(self.oh, wy + wh)
        if x1 > x0 and y1 > y0:
            sx0, sy0 = (x0 - wx) / k, (y0 - wy) / k
            sx1, sy1 = (x1 - wx) / k, (y1 - wy) / k
            src = Image.fromarray(frame)
            part = src.resize((int(round(x1 - x0)), int(round(y1 - y0))), Image.BICUBIC,
                              box=(sx0, sy0, sx1, sy1), reducing_gap=2.0 if k < 0.7 else None)
            mask = Image.new("L", part.size, 0)
            r = int(18 * k)
            ImageDraw.Draw(mask).rounded_rectangle((wx - x0, wy - y0, wx - x0 + ww - 1, wy - y0 + wh - 1),
                                                   radius=r, fill=255)
            canvas.paste(part.convert("RGBA"), (int(round(x0)), int(round(y0))), mask)
        # cursor and clicks
        if show_cursor > 0:
            fx, fy, pressed = self.meta["frames"][idx]
            for c in self.clicks:
                age = (idx - c["f"]) / FPS
                if 0 <= age < 0.45:
                    rr = (10 + 34 * out_cubic(age / 0.45)) * k
                    al = int(90 * (1 - age / 0.45) * show_cursor)
                    px_, py_ = wx + c["x"] * k, wy + c["y"] * k
                    ring = Image.new("RGBA", (self.ow, self.oh), (0, 0, 0, 0))
                    col = (255, 255, 255, al) if dark > 0.5 else (41, 112, 255, al)
                    ImageDraw.Draw(ring).ellipse((px_ - rr, py_ - rr, px_ + rr, py_ + rr), outline=col, width=max(2, int(3 * k)))
                    canvas.alpha_composite(ring)
            hgt = int(34 * k * (0.9 if pressed else 1.0))
            cur = cursor_at(max(8, hgt))
            put(canvas, cur, wx + fx * k - cur.width * 0.09, wy + fy * k - cur.height * 0.05, show_cursor)
        return canvas, dark


# ---------- captions ----------
def caption(canvas, t, t0, t1, strong, soft="", dark=0.0, x=96, bottom=92, s1=44, s2=30, scrim=True):
    if not (t0 - 0.01 <= t <= t1 + 0.5):
        return
    a = min(out_cubic((t - t0) / 0.45), 1 - clamp((t - t1) / 0.35))
    if a <= 0:
        return
    rise = (1 - out_cubic((t - t0) / 0.55)) * 14
    ink = (245, 245, 247, 255) if dark > 0.5 else (22, 22, 26, 255)
    mute = (170, 170, 178, 255) if dark > 0.5 else (92, 92, 100, 255)
    W, H = canvas.size
    if scrim:
        h = 300
        g = np.linspace(0, 1, h) ** 1.6
        base = (0, 0, 0) if dark > 0.5 else (255, 255, 255)
        alpha = (g * (0.78 if dark > 0.5 else 0.86) * a * 255).astype(np.uint8)
        sc = Image.new("RGBA", (W, h), base + (0,))
        sc.putalpha(Image.fromarray(np.repeat(alpha[:, None], W, 1)))
        canvas.alpha_composite(sc, (0, H - h))
    l1 = text_layer(strong, s1, 650, ink)
    y = H - bottom - (s2 * 1.6 if soft else 0) - s1 * 1.35 + rise
    put(canvas, l1, x - 4, y - s1 * 0.35, a)
    if soft:
        l2 = text_layer(soft, s2, 420, mute)
        put(canvas, l2, x - 4, y + s1 * 1.32 - s2 * 0.35, a)


def end_card(canvas, t, t0, dark=0.0, sub="Windows · Android · 开源免费"):
    if t < t0:
        return
    W, H = canvas.size
    u = t - t0
    ink = (245, 245, 247, 255) if dark > 0.5 else (22, 22, 26, 255)
    mute = (150, 150, 158, 255) if dark > 0.5 else (100, 100, 108, 255)
    sz = int(min(W, H) * 0.12)
    ic = Image.open(ICON).convert("RGBA").resize((sz, sz), Image.LANCZOS)
    m = Image.new("L", (sz, sz), 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, sz - 1, sz - 1), radius=int(sz * 0.22), fill=255)
    ic.putalpha(Image.fromarray(np.minimum(np.array(ic.getchannel("A")), np.array(m))))
    s1 = int(sz * 0.46)
    title = text_layer("学习通 PLUS", s1, 650, ink)
    line = text_layer(sub, int(s1 * 0.5), 420, mute)
    url = text_layer("kerxs.github.io/XueXiTong-Plus", int(s1 * 0.42), 400, mute, mono=True)
    cy = H * 0.44
    a1 = out_cubic(u / 0.5)
    put(canvas, ic, (W - sz) / 2, cy - sz - 10 + (1 - a1) * 10, a1)
    a2 = out_cubic((u - 0.25) / 0.5)
    put(canvas, title, (W - title.width) / 2, cy + 18 + (1 - a2) * 10, a2)
    a3 = out_cubic((u - 0.5) / 0.5)
    put(canvas, line, (W - line.width) / 2, cy + 18 + s1 * 1.45, a3)
    put(canvas, url, (W - url.width) / 2, cy + 18 + s1 * 2.15, a3)


# ---------- time maps ----------
def time_map(segments):
    """segments: [(src_start, src_end, speed)] played back to back from t=0."""
    out, t = [], 0.0
    for a, b, sp in segments:
        d = (b - a) / sp
        out.append((t, t + d, a, sp))
        t += d

    def f(x):
        for t0, t1, a, sp in out:
            if x < t1:
                return a + (x - t0) * sp
        t0, t1, a, sp = out[-1]
        return a + (t1 - t0) * sp
    return f, t


def src_to_out(segments, s):
    t = 0.0
    for a, b, sp in segments:
        if s <= b:
            return t + max(0.0, s - a) / sp
        t += (b - a) / sp
    return t


# ---------- marks ----------
@lru_cache(maxsize=16)
def _marks(rec: str) -> dict:
    out = {}
    for e in recording(rec)["events"]:
        if e["kind"] == "mark":
            out.setdefault(e["name"], []).append(e["f"] / FPS)
    return out


def mk(rec: str, name: str, i: int = -1) -> float:
    """When record.py / phone_record.py marked <name> (the last one by default)."""
    return _marks(rec)[name][i]


# ---------- 1.3.6: what is new (only measured facts) ----------
SIZES = [  # (package, 1.3.5 MB, 1.3.6 MB): release files, MB = 2^20 bytes like the download page
    ("Windows 安装程序", 73.0, 12.3),
    ("Windows 免安装 zip", 85.5, 13.4),
    ("Android APK", 47.9, 14.6),
]
BLUE = (41, 112, 255, 255)


def rounded_icon(sz: int) -> Image.Image:
    ic = Image.open(ICON).convert("RGBA").resize((sz, sz), Image.LANCZOS)
    m = Image.new("L", (sz, sz), 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, sz - 1, sz - 1), radius=int(sz * 0.22), fill=255)
    ic.putalpha(Image.fromarray(np.minimum(np.array(ic.getchannel("A")), np.array(m))))
    return ic


def size_bars(img, u, x, y, w, k, row=150, label=40, dark=0.0):
    """The three packages: the 1.3.5 bar shrinks to the 1.3.6 one, the number counts down."""
    ink = (245, 245, 247, 255) if dark > 0.5 else (22, 22, 26, 255)
    mute = (160, 160, 168, 255) if dark > 0.5 else (100, 100, 108, 255)
    track = (60, 60, 66, 255) if dark > 0.5 else (214, 216, 222, 255)
    top = max(s[1] for s in SIZES)
    d = ImageDraw.Draw(img)
    for i, (name, old, new) in enumerate(SIZES):
        a = out_cubic((u - 0.15 * i) / 0.4)
        if a <= 0:
            continue
        yy = y + i * row * k
        put(img, text_layer(name, int(label * k), 520, ink), x - 4, yy - label * k * 0.35, a)
        e = smooth((u - 0.6 - 0.15 * i) / 1.1)
        val = old + (new - old) * e
        bw = w * val / top
        by = yy + label * 1.45 * k
        bh = int(26 * k)
        d.rounded_rectangle((x, by, x + w * old / top, by + bh), radius=bh // 2, fill=track[:3] + (int(255 * a),))
        col = lerp_color((150, 150, 158), BLUE[:3], e)
        d.rounded_rectangle((x, by, x + max(bh, bw), by + bh), radius=bh // 2, fill=col + (int(255 * a),))
        num = text_layer(f"{val:.1f} MB", int(label * 0.9 * k), 650, ink)
        put(img, num, x + max(bh, bw) + 18 * k, by + bh / 2 - label * 0.9 * k * 0.85, a)
        if e > 0.98:
            was = text_layer(f"1.3.5：{old:.1f} MB", int(label * 0.62 * k), 420, mute)
            put(img, was, x + w * old / top - was.width + 4, yy - label * k * 0.2, clamp((e - 0.98) / 0.02))


def opener(img, t, dark=0.0):
    """16:9, OPEN seconds: 1.3.6 / Rust; sizes; the phone version."""
    W, H = img.size
    k = W / 1920
    ink = (245, 245, 247, 255) if dark > 0.5 else (22, 22, 26, 255)
    mute = (150, 150, 158, 255) if dark > 0.5 else (100, 100, 108, 255)

    def fade(t0, t1):
        return min(out_cubic((t - t0) / 0.45), 1 - clamp((t - (t1 - 0.4)) / 0.4))

    a = fade(0.2, 2.6)
    if a > 0:
        ic = rounded_icon(int(150 * k))
        put(img, ic, 150 * k, H * 0.30 + (1 - a) * 12 * k, a)
        put(img, text_layer("学习通 PLUS 1.3.6", int(84 * k), 700, ink), 146 * k, H * 0.30 + 180 * k, a)
        a2 = fade(0.7, 2.6)
        put(img, text_layer("整个应用用 Rust 重写", int(44 * k), 450, mute), 150 * k, H * 0.30 + 300 * k, a2)
    a = fade(2.6, 6.4)
    if a > 0:
        put(img, text_layer("下载体积大幅缩小", int(64 * k), 700, ink), 146 * k, 170 * k, a)
        put(img, text_layer("功能一样不少", int(36 * k), 450, mute), 150 * k, 270 * k, a)
        layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
        size_bars(layer, t - 2.9, 150 * k, 430 * k, 1300 * k, k, row=165, label=38, dark=dark)
        put(img, layer, 0, 0, a)
    a = fade(6.4, OPEN + 0.4)
    if a > 0:
        put(img, text_layer("手机版正式发布", int(72 * k), 700, ink), 146 * k, H * 0.36, a)
        put(img, text_layer("Windows 和 Android 用同一套任务核心", int(40 * k), 450, mute),
            150 * k, H * 0.36 + 120 * k, fade(6.7, OPEN + 0.4))


OPEN = 8.6


def touch(img, meta, idx, ox, oy, k, dark=0.0):
    """Phone recordings: a finger mark where the script tapped (no cursor)."""
    for c in meta["events"]:
        if c["kind"] != "click":
            continue
        age = (idx - c["f"]) / FPS
        if -0.12 <= age < 0.55:
            px, py = ox + c["x"] * k, oy + c["y"] * k
            col = (255, 255, 255) if dark > 0.5 else (30, 30, 34)
            d = ImageDraw.Draw(img)
            if age < 0.18:
                r = 34 * k * 2.2 * (1 - 0.15 * out_cubic((age + 0.12) / 0.3))
                d.ellipse((px - r, py - r, px + r, py + r), fill=col + (70,))
            if age >= 0:
                rr = (30 + 70 * out_cubic(age / 0.55)) * k * 2.2
                al = int(120 * (1 - age / 0.55))
                d.ellipse((px - rr, py - rr, px + rr, py + rr), outline=col + (al,), width=max(2, int(4 * k * 2.2)))


class Phone:
    """A phone recording inside a phone body."""

    def __init__(self, rec: str) -> None:
        self.rec = rec
        self.meta = recording(rec)
        self.sw, self.sh = self.meta["size"]
        self.reader = Reader(REC / f"{rec}.mp4", self.sw, self.sh)

    def frame(self, src_t: float) -> tuple[np.ndarray, int]:
        idx = max(0, min(int(round(src_t * FPS)), len(self.meta["frames"]) - 1))
        return self.reader.get(idx), idx

    def dark(self, fr: np.ndarray) -> float:
        px = fr[self.sh // 2, 6].astype(float)
        return clamp((0.85 - (0.3 * px[0] + 0.59 * px[1] + 0.11 * px[2]) / 255) / 0.7)

    def body(self, src_t: float, width: int, touches=True) -> tuple[Image.Image, float]:
        fr, idx = self.frame(src_t)
        dark = self.dark(fr)
        h = int(self.sh * width / self.sw)
        scr = Image.fromarray(fr).resize((width, h), Image.LANCZOS).convert("RGBA")
        if touches:
            ov = Image.new("RGBA", scr.size, (0, 0, 0, 0))
            touch(ov, self.meta, idx, 0, 0, width / self.sw, dark)
            scr.alpha_composite(ov)
        return bezel(scr), dark


@lru_cache(maxsize=8)
def _bezel_masks(w: int, h: int):
    r = int(w * 0.085)
    bez = int(w * 0.03)
    body = Image.new("RGBA", (w + 2 * bez, h + 2 * bez), (0, 0, 0, 0))
    ImageDraw.Draw(body).rounded_rectangle((0, 0, body.width - 1, body.height - 1), radius=r + bez, fill=(18, 18, 20, 255))
    m = Image.new("L", (w, h), 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, w - 1, h - 1), radius=r, fill=255)
    return body, m, bez


def bezel(scr: Image.Image) -> Image.Image:
    body, m, bez = _bezel_masks(scr.width, scr.height)
    out = body.copy()
    out.paste(scr, (bez, bez), m)
    return out


def soft_shadow(size, radius, blur=40, alpha=0.18):
    w, h = size
    m = Image.new("L", (w + 4 * blur, h + 4 * blur), 0)
    ImageDraw.Draw(m).rounded_rectangle((2 * blur, 2 * blur + blur // 3, 2 * blur + w, 2 * blur + h + blur // 3), radius=radius, fill=255)
    m = m.filter(ImageFilter.GaussianBlur(blur))
    s = Image.new("RGBA", m.size, (0, 0, 0, 0))
    s.putalpha(m.point(lambda v: int(v * alpha)))
    return s


def fade_black(img, t, length, head=0.5, tail=0.6):
    if t < head:
        img = Image.blend(Image.new("RGBA", img.size, (0, 0, 0, 255)), img, out_cubic(t / head))
    if t > length - tail:
        img = Image.blend(img, Image.new("RGBA", img.size, (0, 0, 0, 255)), clamp((t - (length - tail)) / tail))
    return img


def step_caption(img, t, t0, t1, step, title, sub, dark, k, x=96, bottom=92):
    if t0 <= t <= t1 + 0.5 and step:
        a = min(out_cubic((t - t0) / 0.4), 1 - clamp((t - t1) / 0.35))
        chip = text_layer(step, int(26 * k), 600, BLUE)
        put(img, chip, x * k - 4, img.height - bottom * k - 30 * k * 1.6 - 44 * k * 1.35 - 46 * k, a)
    caption(img, t, t0, t1, title, sub, dark, x=x * k, bottom=bottom * k, s1=int(44 * k), s2=int(30 * k))


# =====================================================================
# 1. demo (16:9): 1.3.6, then the running panel
# =====================================================================
D = "demo"
DEMO_SEG = [(1.6, 22.6, 1.0), (22.6, 27.2, 1.8), (27.2, mk(D, "end") - 0.2, 1.0)]
DEMO_MAP, DEMO_REC_LEN = time_map(DEMO_SEG)
DEMO_END = OPEN + DEMO_REC_LEN       # end card starts here
DEMO_LEN = DEMO_END + 4.6


def o(s):
    return OPEN + src_to_out(DEMO_SEG, s)


WIDE = (1080, 690, 2650)            # the whole 2160x1350 window with a margin
VIDEO = (1555, 715, 1300)
QUIZ = (1590, 610, 1800)
LOG = (520, 1080, 1180)
SETTINGS = (1250, 330, 1900)
DEMO_CAM = [
    (0.0, (1080, 690, 3000)), (OPEN, WIDE), (o(3.4), WIDE), (o(4.4), VIDEO),
    (o(mk(D, "panel-work") - 0.3), VIDEO), (o(mk(D, "panel-work") + 0.5), QUIZ),
    (o(mk(D, "panel-video") - 0.3), QUIZ), (o(mk(D, "panel-video") + 0.5), VIDEO),
    (o(27.4), VIDEO), (o(28.3), LOG),
    (o(mk(D, "nav-settings") - 0.9), LOG), (o(mk(D, "nav-settings") - 0.1), WIDE),
    (o(mk(D, "look") + 0.2), WIDE), (o(mk(D, "look") + 1.1), SETTINGS),
    (o(mk(D, "nav-run") - 0.4), SETTINGS), (o(mk(D, "nav-run") + 0.5), WIDE),
    (DEMO_END - 1.6, WIDE), (DEMO_END, (1080, 690, 3400)),
]
DEMO_CAPS = [
    (o(2.0), o(mk(D, "panel-work") - 0.6), "点一下“开始运行”", "视频、课件、章节检测，按章节顺序完成"),
    (o(mk(D, "panel-work") + 0.6), o(mk(D, "panel-video") - 0.5), "每道题填了什么", "答案来自题库还是 AI，都标在旁边"),
    (o(mk(D, "panel-video") + 0.6), o(27.0), "一次只看一个视频", "同时播放多个，已看的进度可能被清掉"),
    (o(28.6), o(mk(D, "nav-settings") - 1.0), "断网了，就等网络恢复", "恢复后接着看，不占重试次数"),
    (o(mk(D, "look") + 1.2), o(mk(D, "nav-run") - 0.4), "浅色和深色", "跟随系统，也可以固定一种"),
]


def demo_frame(t: float, stages: dict, ow: int) -> Image.Image:
    stage = stages[D]
    k = ow / 1920
    if t < OPEN - 0.5:
        img = Image.new("RGBA", (ow, int(ow * 9 / 16)), LIGHT_BG + (255,))
        opener(img, t)
        return fade_black(img, t, DEMO_LEN)
    cam = keyed(DEMO_CAM, min(t, DEMO_END))
    src = DEMO_MAP(clamp(t - OPEN, 0, DEMO_REC_LEN))
    fade_in = out_cubic((t - (OPEN - 0.5)) / 0.7)
    fade_ui = 1 - clamp((t - (DEMO_END - 0.2)) / 0.8)
    img, dark = stage.render(src, cam, show_cursor=fade_ui)
    if fade_in < 1 or fade_ui < 1:
        bg = Image.new("RGBA", img.size, lerp_color(LIGHT_BG, DARK_BG, dark) + (255,))
        if fade_in < 1:
            opener(bg, t)
        img = Image.blend(bg, img, min(fade_in, fade_ui))
    for t0, t1, a, b in DEMO_CAPS:
        caption(img, t, t0, t1, a, b, dark, x=96 * k, bottom=92 * k, s1=int(44 * k), s2=int(30 * k))
    end_card(img, t, DEMO_END + 0.3, dark)
    return fade_black(img, t, DEMO_LEN)


def demo_audio():
    meta = recording(D)
    music = load_audio(ASSETS / "music" / "371.mp3")
    drop = find_rise(music, 24.0, 34.0)
    start = drop - o(mk(D, "panel-work") + 3.6)        # the quiz is filled in on the drop
    sfx = [(0.25, "1491", 0.22), (3.0, "3005", 0.3), (6.5, "3005", 0.3)]
    for e in meta["events"]:
        if e["kind"] == "click":
            sfx.append((o(e["f"] / FPS), "2568", 0.55))
    sfx += [(o(mk(D, "panel-work") + 5.3), "2870", 0.32), (o(28.4), "914", 0.4),
            (o(mk(D, "dark") + 0.1), "1109", 0.35), (DEMO_END + 0.25, "2574", 0.35)]
    return mix(music, start, DEMO_LEN, sfx, music_db=-19, fade_out=2.8)


# =====================================================================
# 2. tutorial (16:9): installer, guide, 识别课程, 开始运行
# =====================================================================
T, SET = "tutorial", "setup"
TUT_INTRO = 3.0
SET_SEG = (1.0, mk(SET, "end") - 0.6)
SET_LEN = SET_SEG[1] - SET_SEG[0]
TUT_SEG = [(1.2, 66.0, 1.0)]
TUT_MAP, TUT_REC_LEN = time_map(TUT_SEG)
TUT_START = TUT_INTRO + SET_LEN       # the guide starts here
TUT_END = TUT_START + TUT_REC_LEN
TUT_LEN = TUT_END + 4.6


def p(s):
    return TUT_START + src_to_out(TUT_SEG, s)


def ps(s):
    return TUT_INTRO + (s - SET_SEG[0])


SET_WIDE = (615, 420, 1500)
CARD = (1080, 760, 2000)
DETECT = (760, 480, 1500)
DIALOG = (1080, 680, 1400)
SET_CAM = [(0.0, (615, 420, 1700)), (ps(2.2), SET_WIDE), (ps(mk(SET, "agree") - 0.8), SET_WIDE),
           (ps(mk(SET, "agree") - 0.1), (615, 600, 1050)), (ps(mk(SET, "agree") + 1.0), (615, 600, 1050)),
           (ps(mk(SET, "next-2") - 0.2), SET_WIDE)]
TUT_CAM = [
    (TUT_START, (1080, 700, 2400)), (p(2.4), CARD),
    (p(mk(T, "disclaimer-input") - 0.3), CARD), (p(mk(T, "disclaimer-input") + 0.5), (1080, 900, 1500)),
    (p(mk(T, "next-1") - 0.6), (1080, 900, 1500)), (p(mk(T, "next-1") + 0.2), CARD),
    (p(mk(T, "account-user") - 0.6), CARD), (p(mk(T, "account-user") + 0.1), (1080, 470, 1500)),
    (p(mk(T, "next-2") - 0.7), (1080, 470, 1500)), (p(mk(T, "next-2") + 0.2), CARD),
    (p(mk(T, "answer-ai") - 0.4), CARD), (p(mk(T, "answer-ai") + 0.4), (1080, 660, 1500)),
    (p(mk(T, "next-3") - 0.6), (1080, 660, 1500)), (p(mk(T, "next-3") + 0.2), CARD),
    (p(mk(T, "finish") - 0.1), CARD), (p(mk(T, "finish") + 0.8), WIDE),
    (p(mk(T, "detect") - 0.9), WIDE), (p(mk(T, "detect") - 0.1), DETECT),
    (p(mk(T, "courses") - 0.3), DETECT), (p(mk(T, "courses") + 0.4), DIALOG),
    (p(mk(T, "courses-ok") + 0.3), DIALOG), (p(mk(T, "courses-ok") + 1.0), DETECT),
    (p(mk(T, "start") - 0.6), DETECT), (p(mk(T, "start") + 0.4), WIDE),
    (p(mk(T, "start") + 2.0), WIDE), (p(mk(T, "start") + 2.9), VIDEO),
    (TUT_END - 1.6, VIDEO), (TUT_END - 0.4, WIDE), (TUT_END, (1080, 690, 3400)),
]
DETECT_LINE = "点识别课程，勾选要刷的课；不选就全部运行"
SET_STEPS = [
    (ps(1.3), ps(mk(SET, "next-2") - 0.2), "安装", "安装：一路“下一步”", "装在当前用户的文件夹里，不需要管理员权限"),
    (ps(mk(SET, "next-2") + 0.2), ps(SET_SEG[1]) - 0.2, "升级", "已经装了 1.3.5？", "直接装新版，账号和设置都会保留"),
]
TUT_STEPS = [
    (p(1.6), p(mk(T, "next-1") - 0.2), "1 / 4", "欢迎与声明", "先读一遍声明，再照着完整写一遍"),
    (p(mk(T, "account-user") - 0.4), p(mk(T, "next-2") - 0.1), "2 / 4", "账号", "学习通的账号和密码，加密保存在本机"),
    (p(mk(T, "answer-ai") - 0.2), p(mk(T, "model") - 0.2), "3 / 4", "答题来源", "选“AI 大模型”和服务商，填上 API Key"),
    (p(mk(T, "model") - 0.1), p(mk(T, "next-3") - 0.1), "3 / 4", "答题来源", "模型列表会自动出现：点一个，再测试一下"),
    (p(mk(T, "next-3") + 0.4), p(mk(T, "finish") - 0.1), "4 / 4", "开始使用", "确认要自动完成的内容"),
    (p(mk(T, "detect") - 0.6), p(mk(T, "course-ids") + 0.6), "选课", "识别课程", DETECT_LINE),
    (p(mk(T, "start") + 0.2), TUT_END - 0.5, "完成", "点“开始运行”", "接下来按章节顺序处理，可以随时暂停"),
]


def tut_frame(t: float, stages: dict, ow: int) -> Image.Image:
    k = ow / 1920
    H = int(ow * 9 / 16)
    if t < TUT_INTRO - 0.4:
        img = Image.new("RGBA", (ow, H), LIGHT_BG + (255,))
        a = out_cubic((t - 0.3) / 0.6) * (1 - clamp((t - (TUT_INTRO - 0.9)) / 0.5))
        put(img, text_layer("第一次使用学习通 PLUS", int(60 * k), 650, (22, 22, 26, 255)), 150 * k, H / 2 - 70 * k, a)
        put(img, text_layer("安装、四步设置、识别课程，然后开始运行", int(34 * k), 420, (100, 100, 108, 255)),
            150 * k, H / 2 + 20 * k, a * out_cubic((t - 0.6) / 0.6))
        return fade_black(img, t, TUT_LEN, head=0.4)
    if t < TUT_START:
        stage = stages[SET]
        cam = keyed(SET_CAM, t)
        img, dark = stage.render(SET_SEG[0] + (t - TUT_INTRO), cam)
        fade = min(out_cubic((t - (TUT_INTRO - 0.4)) / 0.6), 1 - clamp((t - (TUT_START - 0.45)) / 0.45))
        steps = SET_STEPS
    else:
        stage = stages[T]
        cam = keyed(TUT_CAM, min(t, TUT_END))
        img, dark = stage.render(TUT_MAP(clamp(t - TUT_START, 0, TUT_REC_LEN)), cam,
                                 show_cursor=1 - clamp((t - (TUT_END - 0.2)) / 0.8))
        fade = min(out_cubic((t - TUT_START) / 0.5), 1 - clamp((t - (TUT_END - 0.2)) / 0.8))
        steps = TUT_STEPS
    if fade < 1:
        img = Image.blend(Image.new("RGBA", img.size, LIGHT_BG + (255,)), img, fade)
    for t0, t1, step, title, sub in steps:
        step_caption(img, t, t0, t1, step, title, sub, dark, k)
    end_card(img, t, TUT_END + 0.3, 0.0, sub="下载：GitHub Releases · 开源免费")
    return fade_black(img, t, TUT_LEN, head=0.0)


def tut_audio():
    music = load_audio(ASSETS / "music" / "766.mp3")
    sfx = [(TUT_INTRO - 0.35, "1491", 0.25)]
    for e in recording(SET)["events"]:
        s = e["f"] / FPS
        if e["kind"] == "click" and SET_SEG[0] <= s <= SET_SEG[1]:
            sfx.append((ps(s), "2568", 0.5))
    sfx.append((ps(mk(SET, "done")), "2870", 0.3))
    for e in recording(T)["events"]:
        s = e["f"] / FPS
        if not (TUT_SEG[0][0] <= s <= TUT_SEG[-1][1]):
            continue
        if e["kind"] == "click":
            sfx.append((p(s), "2568", 0.5))
        elif e["kind"] == "key":
            sfx.append((p(s), "key", 0.33))
    sfx += [(p(mk(T, "test") + 1.2), "2870", 0.3), (p(mk(T, "courses")), "3005", 0.3),
            (p(mk(T, "course-ids")), "2870", 0.28), (TUT_END + 0.25, "2574", 0.3)]
    return mix(music, 8.0, TUT_LEN, sfx, music_db=-24, fade_in=1.2, fade_out=3.0)


# =====================================================================
# 3. phone tutorial (9:16): the phone guide, 识别课程, 开始运行
# =====================================================================
PT = "phone-tutorial"
PT_INTRO = 2.6
PT_SEG = [(mk(PT, "launch") + 0.1, 66.5, 1.0)]
PT_MAP, PT_REC_LEN = time_map(PT_SEG)
PT_END = PT_INTRO + PT_REC_LEN
PT_LEN = PT_END + 4.4


def pp(s):
    return PT_INTRO + src_to_out(PT_SEG, s)


PT_STEPS = [
    (pp(mk(PT, "welcome") + 0.2), pp(mk(PT, "next-1") - 0.2), "1 / 4", "欢迎与声明", "先读一遍声明，再照着完整写一遍"),
    (pp(mk(PT, "account-user") - 0.2), pp(mk(PT, "next-2") - 0.1), "2 / 4", "账号", "学习通的账号和密码，加密保存在手机里"),
    (pp(mk(PT, "answer-ai") - 0.2), pp(mk(PT, "model") - 0.2), "3 / 4", "答题来源", "选“AI 大模型”和服务商，填上 API Key"),
    (pp(mk(PT, "model") - 0.1), pp(mk(PT, "next-3") - 0.1), "3 / 4", "答题来源", "点一个模型，再测试一下"),
    (pp(mk(PT, "next-3") + 0.3), pp(mk(PT, "finish") - 0.1), "4 / 4", "权限设置", "通知、电池优化、自启动：锁屏后也能接着运行"),
    (pp(mk(PT, "detect") - 0.6), pp(mk(PT, "course-ids") + 0.4), "选课", "识别课程", DETECT_LINE),
    (pp(mk(PT, "start") + 0.2), PT_END - 0.5, "完成", "点“开始运行”", "在后台运行，通知栏里也能暂停和停止"),
]
PHONE_BG = (238, 239, 243)


def top_caption(img, t, t0, t1, step, title, sub, k, dark=0.0, y=110):
    if not (t0 - 0.01 <= t <= t1 + 0.5):
        return
    a = min(out_cubic((t - t0) / 0.4), 1 - clamp((t - t1) / 0.35))
    if a <= 0:
        return
    rise = (1 - out_cubic((t - t0) / 0.5)) * 12 * k
    ink = (245, 245, 247, 255) if dark > 0.5 else (22, 22, 26, 255)
    mute = (160, 160, 168, 255) if dark > 0.5 else (92, 92, 100, 255)
    if step:
        put(img, text_layer(step, int(32 * k), 600, BLUE), 90 * k - 4, y * k + rise, a)
    put(img, text_layer(title, int(64 * k), 700, ink), 90 * k - 4, (y + 52) * k + rise, a)
    if sub:
        put(img, text_layer(sub, int(36 * k), 430, mute), 90 * k - 4, (y + 150) * k + rise, a)


def pt_frame(t: float, stages: dict, ow: int) -> Image.Image:
    W, H = ow, int(ow * 16 / 9)
    k = W / 1080
    img = Image.new("RGBA", (W, H), PHONE_BG + (255,))
    if t < PT_INTRO - 0.3:
        a = out_cubic((t - 0.2) / 0.5) * (1 - clamp((t - (PT_INTRO - 0.8)) / 0.5))
        put(img, rounded_icon(int(140 * k)), 90 * k, H * 0.34, a)
        put(img, text_layer("手机版第一次使用", int(80 * k), 700, (22, 22, 26, 255)), 86 * k, H * 0.34 + 180 * k, a)
        put(img, text_layer("四步设置，再识别课程", int(42 * k), 430, (100, 100, 108, 255)),
            90 * k, H * 0.34 + 300 * k, a * out_cubic((t - 0.5) / 0.5))
        return fade_black(img, t, PT_LEN, head=0.4)
    phone = stages[PT]
    src = PT_MAP(clamp(t - PT_INTRO, 0, PT_REC_LEN))
    body, dark = phone.body(src, int(700 * k), touches=t < PT_END)
    enter = out_cubic((t - (PT_INTRO - 0.3)) / 0.7)
    leave = clamp((t - (PT_END - 0.3)) / 0.7)
    a = min(enter, 1 - leave)
    x = (W - body.width) / 2
    y = 420 * k + (1 - enter) * 80 * k
    sh = soft_shadow(body.size, int(body.width * 0.09), blur=int(36 * k), alpha=0.22)
    put(img, sh, x - 72 * k, y - 72 * k, a)
    put(img, body, x, y, a)
    for t0, t1, step, title, sub in PT_STEPS:
        top_caption(img, t, t0, t1, step, title, sub, k)
    if t >= PT_END:
        end_card(img, t, PT_END + 0.2, 0.0, sub="下载：GitHub Releases · 开源免费")
    return fade_black(img, t, PT_LEN, head=0.0)


def pt_audio():
    music = load_audio(ASSETS / "music" / "766.mp3")
    sfx = [(PT_INTRO - 0.3, "1491", 0.25)]
    for e in recording(PT)["events"]:
        s = e["f"] / FPS
        if e["kind"] == "click" and PT_SEG[0][0] <= s <= PT_SEG[-1][1]:
            sfx.append((pp(s), "2568", 0.45))
    sfx += [(pp(mk(PT, "test") + 1.2), "2870", 0.3), (pp(mk(PT, "courses")), "3005", 0.3),
            (pp(mk(PT, "course-ids")), "2870", 0.28), (PT_END + 0.2, "2574", 0.3)]
    return mix(music, 40.0, PT_LEN, sfx, music_db=-24, fade_in=1.0, fade_out=3.0)


# =====================================================================
# 4. vertical (9:16): 1.3.6 and the phone running, cut on the bar
# =====================================================================
PD = "phone-demo"
V_BPM = 124.0
V_BEAT = 60 / V_BPM
V_BAR = 4 * V_BEAT
V_MUSIC_START = 0.232 + 16 * V_BEAT      # a phrase start, 16 beats in
V_SCENES = [   # (bars, kind, phone-demo time, line1, line2)
    (2, "title", None, "学习通 PLUS 1.3.6", "整个应用用 Rust 重写"),
    (2, "sizes", None, "更小了", "功能一样不少"),
    (1, "clip", mk(PD, "tab-video") + 6.0, "手机版正式发布", "和电脑版同一套任务核心"),
    (1, "clip", mk(PD, "tab-work") + 2.0, "章节检测", "题库或 AI 找答案"),
    (1, "clip", mk(PD, "tab-work") + 6.0, "每道题", "答案从哪来都写着"),
    (1, "clip", mk(PD, "tab-log") + 4.0, "断网", "等网络恢复再继续"),
    (1, "clip", mk(PD, "dark") - 0.6, "深色", "跟随系统"),
    (1, "desk", None, "Windows", "电脑版同样是 1.3.6"),
    (2, "end", None, "", ""),
]
V_LEN = sum(s[0] for s in V_SCENES) * V_BAR


@lru_cache(maxsize=2)
def desk_still(width: int) -> Image.Image:
    meta = recording(D)
    rd = Reader(REC / f"{D}.mp4", *meta["size"])
    fr = Image.fromarray(rd.get(int((mk(D, "panel-work") + 5.5) * FPS))).crop((980, 80, 2150, 1150))
    h = int(fr.height * width / fr.width)
    im = fr.resize((width, h), Image.LANCZOS).convert("RGBA")
    m = Image.new("L", im.size, 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, width - 1, h - 1), radius=int(width * 0.025), fill=255)
    im.putalpha(m)
    return im


def vert_frame(t: float, stages: dict, ow: int) -> Image.Image:
    W, H = ow, int(ow * 16 / 9)
    k = W / 1080
    phone = stages[PD]
    start = 0.0
    for bars, kind, at, l1, l2 in V_SCENES:
        dur = bars * V_BAR
        if t < start + dur or kind == "end":
            break
        start += dur
    u = t - start
    body, dark = (None, 0.0)
    if kind == "clip":
        body, dark = phone.body(at + u, int(640 * k * (1.0 + 0.035 * u / (bars * V_BAR))))
    bg = DARK_BG if dark > 0.5 else (242, 242, 245)
    img = Image.new("RGBA", (W, H), bg + (255,))
    ink = (245, 245, 247, 255) if dark > 0.5 else (22, 22, 26, 255)
    mute = (160, 160, 168, 255) if dark > 0.5 else (96, 96, 104, 255)
    if kind == "title":
        a = out_expo(u / 0.35)
        put(img, rounded_icon(int(150 * k)), 96 * k, H * 0.30 - 200 * k, out_expo((u - 0.1) / 0.35))
        put(img, text_layer(l1, int(100 * k), 700, ink), 90 * k + (1 - a) * 40 * k, H * 0.30, a)
        a2 = out_expo((u - V_BEAT * 2) / 0.35)
        put(img, text_layer(l2, int(50 * k), 450, mute), 90 * k + (1 - a2) * 40 * k, H * 0.30 + 150 * k, a2)
        rise = out_expo((u - V_BAR) / 0.5)
        if rise > 0:
            ph, _ = phone.body(mk(PD, "tab-video") + 4.0, int(640 * k), touches=False)
            sh = soft_shadow(ph.size, int(ph.width * 0.09), blur=int(36 * k), alpha=0.22)
            y = H - (H * 0.40) * rise
            put(img, sh, (W - ph.width) / 2 - 72 * k, y - 72 * k, rise)
            put(img, ph, (W - ph.width) / 2, y, rise)
    elif kind == "sizes":
        a = out_expo(u / 0.3)
        put(img, text_layer(l1, int(96 * k), 700, ink), 90 * k + (1 - a) * 30 * k, 190 * k, a)
        a2 = out_expo((u - V_BEAT) / 0.3)
        put(img, text_layer(l2, int(46 * k), 450, mute), 90 * k + (1 - a2) * 30 * k, 322 * k, a2)
        layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
        size_bars(layer, (u - V_BEAT) * 1.25, 96 * k, 640 * k, 620 * k, k, row=240, label=44)
        img.alpha_composite(layer)
    elif kind == "end":
        end_card(img, t, start, 0.0)
    else:
        base = body if kind == "clip" else desk_still(int(1000 * k * (1.0 + 0.035 * u / (bars * V_BAR))))
        x = (W - base.width) / 2
        y = H * 0.30 + ((H * 0.70 - base.height) / 2 * (0.25 if kind == "clip" else 0.6))
        enter = out_expo(u / 0.32)
        y += (1 - enter) * 60 * k
        sh = soft_shadow(base.size, int(base.width * 0.09), blur=int(36 * k), alpha=0.22 if dark < 0.5 else 0.5)
        put(img, sh, x - 72 * k, y - 72 * k, enter)
        put(img, base, x, y, enter)
        a = out_expo(u / 0.28)
        put(img, text_layer(l1, int(96 * k), 700, ink), 90 * k + (1 - a) * 30 * k, 190 * k, a)
        a2 = out_expo((u - V_BEAT) / 0.28)
        put(img, text_layer(l2, int(46 * k), 450, mute), 90 * k + (1 - a2) * 30 * k, 322 * k, a2)
    if t > V_LEN - 0.5:
        img = Image.blend(img, Image.new("RGBA", img.size, (0, 0, 0, 255)), clamp((t - (V_LEN - 0.5)) / 0.5))
    return img


def vert_audio():
    music = load_audio(ASSETS / "music" / "124.mp3")
    sfx = []
    t = 0.0
    for bars, kind, *_ in V_SCENES:
        if kind not in ("title", "end"):
            sfx.append((t + V_BEAT, "3005", 0.25))
        t += bars * V_BAR
    sfx.append((V_LEN - 2 * V_BAR + 0.05, "2574", 0.3))
    return mix(music, V_MUSIC_START, V_LEN, sfx, music_db=-16, fade_in=0.02, fade_out=1.4)


# ---------- audio ----------
@lru_cache(maxsize=16)
def load_audio(path: Path) -> np.ndarray:
    raw = subprocess.run([ffmpeg(), "-v", "error", "-i", str(path), "-ac", "2", "-ar", str(SR), "-f", "f32le", "-"],
                         capture_output=True, check=True).stdout
    return np.frombuffer(raw, np.float32).reshape(-1, 2).copy()


def find_rise(x: np.ndarray, a: float, b: float) -> float:
    """Where the music gets loud (the drop) between a and b seconds."""
    win = int(0.05 * SR)
    seg = x[int(a * SR):int(b * SR), 0]
    n = len(seg) // win
    rms = np.sqrt((seg[:n * win].reshape(n, win) ** 2).mean(1) + 1e-12)
    db = 20 * np.log10(rms)
    sm = np.convolve(db, np.ones(10) / 10, "same")
    jump = sm[10:] - sm[:-10]
    i = int(np.argmax(jump)) + 10
    return a + i * 0.05


def key_sounds() -> list:
    """Short single key strikes cut out of the keyboard recording."""
    x = load_audio(ASSETS / "sfx" / "2531.mp3")
    mono = np.abs(x[:, 0])
    env = np.convolve(mono, np.ones(240) / 240, "same")
    thr = env.max() * 0.35
    hits, last = [], -SR
    for i in range(1, len(env)):
        if env[i] > thr >= env[i - 1] and i - last > int(0.09 * SR):
            hits.append(i)
            last = i
    clips = []
    for h in hits[:40]:
        s = max(0, h - int(0.004 * SR))
        c = x[s:s + int(0.085 * SR)].copy()
        c *= np.linspace(1, 0, len(c))[:, None] ** 1.5
        clips.append(c)
    return clips


def mix(music, start, length, sfx, music_db=-18, fade_in=0.4, fade_out=2.5):
    n = int(length * SR)
    out = np.zeros((n, 2), np.float32)
    s0 = int(start * SR)
    seg = music[max(0, s0):max(0, s0) + n]
    if s0 < 0:
        seg = np.vstack([np.zeros((-s0, 2), np.float32), seg])[:n]
    seg = seg.copy()
    rms = np.sqrt((seg ** 2).mean() + 1e-12)
    seg *= 10 ** (music_db / 20) / rms
    env = np.ones(len(seg), np.float32)
    fi, fo = int(fade_in * SR), int(fade_out * SR)
    env[:fi] = np.linspace(0, 1, fi) if fi else 1
    env[-fo:] = np.minimum(env[-fo:], np.linspace(1, 0, fo) ** 1.4)
    out[:len(seg)] += seg * env[:, None]
    keys = key_sounds()
    rng = np.random.default_rng(7)
    for t, name, gain in sfx:
        clip = keys[int(rng.integers(len(keys)))] if name == "key" else load_audio(ASSETS / "sfx" / f"{name}.mp3")
        peak = np.abs(clip).max() + 1e-9
        clip = clip / peak * gain * (0.8 + 0.4 * rng.random() if name == "key" else 1.0)
        i = int(t * SR)
        if i >= n or i < 0:
            continue
        m = min(len(clip), n - i)
        out[i:i + m] += clip[:m]
    peak = np.abs(out).max()
    if peak > 0.89:
        out *= 0.89 / peak
    return out


def write_wav(path: Path, x: np.ndarray) -> None:
    import wave
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((np.clip(x, -1, 1) * 32767).astype("<i2").tobytes())


# ---------- rendering ----------
SPECS = {   # recs: the recordings a frame needs (Stage for desktop windows, Phone for phone screens)
    "demo": dict(frame=demo_frame, audio=demo_audio, length=lambda: DEMO_LEN, recs=[D], aspect=(16, 9),
                 web="intro.mp4", poster=("poster.jpg", lambda: 5.8)),
    "tutorial": dict(frame=tut_frame, audio=tut_audio, length=lambda: TUT_LEN, recs=[SET, T], aspect=(16, 9),
                     web="tutorial.mp4", poster=("poster-tutorial.jpg", lambda: p(mk(T, "courses") + 2.0))),
    "vertical": dict(frame=vert_frame, audio=vert_audio, length=lambda: V_LEN, recs=[PD], aspect=(9, 16),
                     web="intro-phone.mp4", poster=("poster-phone.jpg", lambda: 4 * V_BAR + 1.2)),
    "phone-tutorial": dict(frame=pt_frame, audio=pt_audio, length=lambda: PT_LEN, recs=[PT], aspect=(9, 16),
                           web="tutorial-phone.mp4",
                           poster=("poster-tutorial-phone.jpg", lambda: pp(mk(PT, "courses") + 1.5))),
}


def stages_for(name: str, ow: int, oh: int) -> dict:
    return {r: (Phone(r) if r.startswith("phone") else Stage(r, ow, oh)) for r in SPECS[name]["recs"]}


def size_for(name: str, draft: bool) -> tuple[int, int]:
    a, b = SPECS[name]["aspect"]
    w = 1920 if a > b else 1080
    if draft:
        w //= 2
    return w, int(w * b / a) // 2 * 2


def chunk(args) -> str:
    name, draft, i0, i1, path = args
    spec = SPECS[name]
    ow, oh = size_for(name, draft)
    stage = stages_for(name, ow, oh)
    proc = subprocess.Popen([ffmpeg(), "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{ow}x{oh}",
                             "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-preset", "medium",
                             "-crf", "16" if not draft else "22", "-pix_fmt", "yuv420p", path], stdin=subprocess.PIPE)
    for i in range(i0, i1):
        im = spec["frame"](i / FPS, stage, ow).convert("RGB")
        if im.size != (ow, oh):
            im = im.resize((ow, oh))
        proc.stdin.write(im.tobytes())
    proc.stdin.close()
    proc.wait()
    return path


def render(name: str, draft: bool) -> Path:
    OUT.mkdir(exist_ok=True)
    n = int(SPECS[name]["length"]() * FPS)
    workers = max(2, (os.cpu_count() or 4) - 2)
    per = math.ceil(n / workers)
    tmp = OUT / f"tmp-{name}"
    tmp.mkdir(exist_ok=True)
    jobs = [(name, draft, i, min(n, i + per), str(tmp / f"c{k:03d}.mp4")) for k, i in enumerate(range(0, n, per))]
    with Pool(len(jobs)) as pool:
        parts = pool.map(chunk, jobs)
    listing = tmp / "list.txt"
    listing.write_text("".join(f"file '{Path(p).as_posix()}'\n" for p in parts), encoding="utf-8")
    wav = tmp / "audio.wav"
    write_wav(wav, SPECS[name]["audio"]())
    out = OUT / (f"{name}-draft.mp4" if draft else f"{name}-1080p.mp4")
    subprocess.run([ffmpeg(), "-y", "-v", "error", "-f", "concat", "-safe", "0", "-i", str(listing), "-i", str(wav),
                    "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-shortest", "-movflags", "+faststart", str(out)],
                   check=True)
    for f in tmp.iterdir():
        f.unlink()
    tmp.rmdir()
    print("wrote", out.name, f"{out.stat().st_size / 1e6:.1f} MB", f"{n / FPS:.1f} s", flush=True)
    return out


def sheet(name: str) -> Path:
    spec = SPECS[name]
    ow, oh = size_for(name, True)
    stage = stages_for(name, ow, oh)
    L = spec["length"]()
    times = [L * (i + 0.5) / 20 for i in range(20)]
    cols = 5 if ow > oh else 10
    thumbs = [spec["frame"](t, stage, ow).convert("RGB").resize((ow // 2, oh // 2)) for t in times]
    rows = math.ceil(len(thumbs) / cols)
    sh = Image.new("RGB", (cols * ow // 2, rows * oh // 2), (0, 0, 0))
    for i, th in enumerate(thumbs):
        ImageDraw.Draw(th).text((6, 4), f"{times[i]:.1f}s", fill=(255, 0, 0))
        sh.paste(th, ((i % cols) * ow // 2, (i // cols) * oh // 2))
    OUT.mkdir(exist_ok=True)
    path = OUT / f"{name}-sheet.png"
    sh.save(path)
    print("wrote", path.name, flush=True)
    return path


SITE = HERE.parent / "site" / "media"


def web(name: str) -> None:
    """A small copy of out/<name>-1080p.mp4 for the website, and its poster."""
    spec = SPECS[name]
    src = OUT / f"{name}-1080p.mp4"
    dst = SITE / spec["web"]
    subprocess.run([ffmpeg(), "-y", "-v", "error", "-i", str(src), "-c:v", "libx264", "-preset", "slow",
                    "-crf", "26", "-maxrate", "2M", "-bufsize", "4M", "-pix_fmt", "yuv420p", "-c:a", "aac",
                    "-b:a", "128k", "-movflags", "+faststart", str(dst)], check=True)
    poster, at = spec["poster"]
    ow, oh = size_for(name, False)
    spec["frame"](at(), stages_for(name, ow, oh), ow).convert("RGB").save(SITE / poster, quality=86)
    if name == "demo":
        spec["frame"](at(), stages_for(name, ow, oh), ow).convert("RGB").save(OUT / "poster.png")
    print("site", dst.name, f"{dst.stat().st_size / 1e6:.1f} MB", poster, flush=True)


if __name__ == "__main__":
    name = sys.argv[1]
    mode = sys.argv[2] if len(sys.argv) > 2 else "sheet"
    if mode == "sheet":
        sheet(name)
    elif mode == "frame":
        t = float(sys.argv[3])
        spec = SPECS[name]
        ow, oh = size_for(name, False)
        spec["frame"](t, stages_for(name, ow, oh), ow).convert("RGB").save(OUT / f"{name}-frame.png")
    elif mode == "web":
        web(name)
    else:
        render(name, draft=(mode == "draft"))
