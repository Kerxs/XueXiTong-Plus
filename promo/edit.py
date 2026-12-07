"""Edits the promo videos from the screen recordings (record.py) and the phone screenshots.

  python edit.py demo      [draft|final|sheet]   16:9, ~48 s: the running panel, start to dark theme
  python edit.py tutorial  [draft|final|sheet]   16:9, ~72 s: first start, four steps, then 开始运行
  python edit.py vertical  [draft|final|sheet]   9:16, ~24 s: phone screens, cut on the beat

Picture: the recorded window on a quiet background, a camera that pushes in and pulls back,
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
PHONE = HERE / "shots" / "phone"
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


# =====================================================================
# 1. demo (16:9)
# =====================================================================
DEMO_SEG = [(0.6, 23.0, 1.0), (23.0, 29.6, 2.2), (29.6, 48.1, 1.0)]
DEMO_MAP, DEMO_REC_END = time_map(DEMO_SEG)
DEMO_END = DEMO_REC_END            # end card starts here
DEMO_LEN = DEMO_END + 4.6
o = lambda s: src_to_out(DEMO_SEG, s)

WIDE = (1080, 780, 3000)
DEMO_CAM = [
    (0.0, (1080, 800, 3300)), (2.0, WIDE), (2.9, (1020, 600, 2300)),
    (3.7, (1020, 600, 2300)), (4.7, (1140, 640, 1900)),
    (o(9.6), (1140, 640, 1900)), (o(10.6), (1640, 1060, 1220)),
    (o(16.6), (1640, 1060, 1220)), (o(17.4), (1640, 500, 1260)),
    (o(21.0), (1640, 500, 1260)), (o(21.8), (735, 1090, 1100)),
    (o(31.6), (735, 1090, 1100)), (o(33.2), WIDE),
    (o(37.9), WIDE), (o(38.8), (1500, 470, 1750)),
    (o(41.4), (1500, 470, 1750)), (o(42.6), WIDE),
    (DEMO_END - 1.6, WIDE), (DEMO_END, (1080, 780, 3600)),
]
DEMO_CAPS = [
    (0.5, 2.5, "学习通 PLUS", "超星学习通的自动化客户端"),
    (3.9, 8.6, "点一下“开始运行”", "视频、课件、章节检测，按章节顺序完成"),
    (o(10.9), o(16.4), "每道题填了什么", "答案来自题库还是 AI，都标在旁边"),
    (o(17.6), o(21.2), "一次只看一个视频", "同时播放多个，已看的进度可能被清掉"),
    (o(22.0), o(31.4), "断网了，就等网络恢复", "恢复后接着看，不占重试次数"),
    (o(35.8), o(42.4), "浅色和深色", "跟随系统，也可以固定一种"),
]


def demo_frame(t: float, stage: Stage, ow: int) -> Image.Image:
    k = ow / 1920
    cam = keyed(DEMO_CAM, t)
    if t >= DEMO_END:
        cam = keyed(DEMO_CAM, DEMO_END)
    src = DEMO_MAP(min(t, DEMO_END))
    fade_ui = 1 - clamp((t - (DEMO_END - 0.2)) / 0.8)
    img, dark = stage.render(src, (cam[0], cam[1], cam[2]), show_cursor=fade_ui)
    if fade_ui < 1:
        bg = Image.new("RGBA", img.size, lerp_color(LIGHT_BG, DARK_BG, dark) + (255,))
        img = Image.blend(bg, img, fade_ui)
    for t0, t1, a, b in DEMO_CAPS:
        caption(img, t, t0, t1, a, b, dark, x=96 * k, bottom=92 * k, s1=int(44 * k), s2=int(30 * k))
    end_card(img, t, DEMO_END + 0.3, dark)
    if t < 0.5:
        img = Image.blend(Image.new("RGBA", img.size, (0, 0, 0, 255)), img, out_cubic(t / 0.5))
    if t > DEMO_LEN - 0.6:
        img = Image.blend(img, Image.new("RGBA", img.size, (0, 0, 0, 255)), clamp((t - (DEMO_LEN - 0.6)) / 0.6))
    return img


def demo_audio():
    meta = recording("demo")
    music = load_audio(ASSETS / "music" / "371.mp3")
    drop = find_rise(music, 24.0, 34.0)
    t_filled = o(13.2)
    start = drop - t_filled
    sfx = []
    for e in meta["events"]:
        if e["kind"] == "click":
            sfx.append((o(e["f"] / FPS), "2568", 0.55))
    sfx += [(o(10.97), "3005", 0.45), (o(14.77), "2870", 0.32), (o(30.07), "914", 0.4),
            (o(40.25), "1109", 0.35), (DEMO_END + 0.25, "2574", 0.35)]
    return mix(music, start, DEMO_LEN, sfx, music_db=-19, fade_out=2.8)


# =====================================================================
# 2. tutorial (16:9)
# =====================================================================
TUT_INTRO = 3.2
TUT_SEG = [(1.2, 47.0, 1.0), (49.4, 65.6, 1.0)]
TUT_MAP, TUT_REC_LEN = time_map(TUT_SEG)
TUT_END = TUT_INTRO + TUT_REC_LEN
TUT_LEN = TUT_END + 4.6
p = lambda s: TUT_INTRO + src_to_out(TUT_SEG, s)

CARD = (1080, 690, 1700)
TUT_CAM = [  # WIDE is defined with the demo

    (0.0, (1080, 680, 2600)), (TUT_INTRO, (1080, 680, 2600)), (p(2.6), CARD),
    (p(4.4), CARD), (p(5.2), (1080, 820, 1350)), (p(9.4), (1080, 820, 1350)), (p(10.4), CARD),
    (p(12.0), CARD), (p(12.9), (1100, 560, 1400)), (p(18.2), (1100, 560, 1400)), (p(19.2), CARD),
    (p(27.8), CARD), (p(28.6), (1080, 760, 1450)), (p(41.8), (1080, 760, 1450)), (p(42.8), CARD),
    (p(46.9), CARD), (p(49.4) - 0.01, CARD), (p(49.4), WIDE),
    (p(56.2), WIDE), (p(57.1), (1640, 1060, 1500)), (p(62.5), (1640, 1060, 1500)), (p(63.6), WIDE),
    (TUT_END - 0.8, WIDE), (TUT_END, (1080, 780, 3600)),
]
TUT_STEPS = [
    (p(1.5), p(12.2), "1 / 4", "欢迎与声明", "先读一遍声明，再照着完整写一遍"),
    (p(12.6), p(19.4), "2 / 4", "账号", "学习通的账号和密码，加密保存在本机"),
    (p(20.2), p(36.0), "3 / 4", "答题来源", "选“AI 大模型”和服务商，填上 API Key"),
    (p(36.2), p(43.6), "3 / 4", "答题来源", "模型列表会自动出现：点一个，再测试一下"),
    (p(44.0), p(46.7), "4 / 4", "开始使用", "确认要自动完成的内容"),
    (p(49.6), p(64.8), "完成", "点“开始运行”", "接下来按章节顺序处理，可以随时暂停"),
]


def tut_frame(t: float, stage: Stage, ow: int) -> Image.Image:
    k = ow / 1920
    if t < TUT_INTRO - 0.4:
        img = Image.new("RGBA", (ow, int(ow * 9 / 16)), LIGHT_BG + (255,))
        W, H = img.size
        a = out_cubic((t - 0.3) / 0.6) * (1 - clamp((t - (TUT_INTRO - 0.9)) / 0.5))
        l1 = text_layer("第一次使用学习通 PLUS", int(60 * k), 650, (22, 22, 26, 255))
        l2 = text_layer("四步设置，大约一分钟", int(34 * k), 420, (100, 100, 108, 255))
        put(img, l1, 150 * k, H / 2 - 70 * k, a)
        put(img, l2, 150 * k, H / 2 + 20 * k, a * out_cubic((t - 0.6) / 0.6))
        if t < 0.4:
            img = Image.blend(Image.new("RGBA", img.size, (0, 0, 0, 255)), img, out_cubic(t / 0.4))
        return img
    cam = keyed(TUT_CAM, min(t, TUT_END))
    src = TUT_MAP(clamp(t - TUT_INTRO, 0, TUT_REC_LEN))
    fade_in = out_cubic((t - (TUT_INTRO - 0.4)) / 0.6)
    fade_ui = 1 - clamp((t - (TUT_END - 0.2)) / 0.8)
    img, dark = stage.render(src, cam, show_cursor=fade_ui)
    if fade_in < 1 or fade_ui < 1:
        bg = Image.new("RGBA", img.size, LIGHT_BG + (255,))
        img = Image.blend(bg, img, min(fade_in, fade_ui))
    for t0, t1, step, title, sub in TUT_STEPS:
        if t0 <= t <= t1 + 0.5:
            a = min(out_cubic((t - t0) / 0.4), 1 - clamp((t - t1) / 0.35))
            chip = text_layer(step, int(26 * k), 600, (41, 112, 255, 255), mono=False)
            put(img, chip, 96 * k - 4, img.height - 92 * k - 30 * k * 1.6 - 44 * k * 1.35 - 46 * k, a)
        caption(img, t, t0, t1, title, sub, dark, x=96 * k, bottom=92 * k, s1=int(44 * k), s2=int(30 * k))
    end_card(img, t, TUT_END + 0.3, 0.0, sub="下载：GitHub Releases · 开源免费")
    if t > TUT_LEN - 0.6:
        img = Image.blend(img, Image.new("RGBA", img.size, (0, 0, 0, 255)), clamp((t - (TUT_LEN - 0.6)) / 0.6))
    return img


def tut_audio():
    meta = recording("tutorial")
    music = load_audio(ASSETS / "music" / "766.mp3")
    sfx = [(TUT_INTRO - 0.35, "1491", 0.25)]
    for e in meta["events"]:
        s = e["f"] / FPS
        if not (1.2 <= s <= 47.0 or 49.4 <= s <= 65.6):
            continue
        if e["kind"] == "click":
            sfx.append((p(s), "2568", 0.5))
        elif e["kind"] == "key":
            sfx.append((p(s), "key", 0.33))
    sfx += [(p(41.05), "2870", 0.3), (p(57.4), "3005", 0.35), (p(59.6), "3005", 0.35), (TUT_END + 0.25, "2574", 0.3)]
    return mix(music, 8.0, TUT_LEN, sfx, music_db=-24, fade_in=1.2, fade_out=3.0)


# =====================================================================
# 3. vertical (9:16), cut on the bar
# =====================================================================
V_BPM = 124.0
V_BEAT = 60 / V_BPM
V_BAR = 4 * V_BEAT
V_MUSIC_START = 0.232 + 16 * V_BEAT * 4 / 4      # a phrase start, 16 beats in
V_SCENES = [   # (bars, kind, image, line1, line2)
    (2, "title", None, "学习通 PLUS", "超星学习通，电脑和手机都能用"),
    (1, "phone", "light-tasks", "视频", "1 倍速看到结尾"),
    (1, "phone", "light-quiz", "章节检测", "题库或 AI 找答案"),
    (1, "desk", "quiz", "每道题", "答案从哪来都写着"),
    (1, "phone", "light-log", "断网", "等网络恢复再继续"),
    (1, "phone", "light-auto", "课件 · 直播 · 作业", "按需要打开或关闭"),
    (1, "phone", "dark-quiz", "深色", "跟随系统"),
    (1, "phone", "light-data", "数据", "只在你的手机和电脑上"),
    (1, "desk", "run", "Windows", "同一套任务代码"),
    (2, "end", None, "", ""),
]
V_LEN = sum(s[0] for s in V_SCENES) * V_BAR


@lru_cache(maxsize=16)
def phone_shot(name: str, width: int) -> Image.Image:
    im = Image.open(PHONE / f"{name}.png").convert("RGBA")
    h = int(im.height * width / im.width)
    im = im.resize((width, h), Image.LANCZOS)
    r = int(width * 0.085)
    bez = int(width * 0.03)
    body = Image.new("RGBA", (width + 2 * bez, h + 2 * bez), (0, 0, 0, 0))
    ImageDraw.Draw(body).rounded_rectangle((0, 0, body.width - 1, body.height - 1), radius=r + bez, fill=(18, 18, 20, 255))
    m = Image.new("L", im.size, 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, width - 1, h - 1), radius=r, fill=255)
    body.paste(im, (bez, bez), m)
    return body


@lru_cache(maxsize=4)
def desk_still(kind: str, width: int) -> Image.Image:
    meta = recording("demo")
    sw, sh = meta["size"]
    rd = Reader(REC / "demo.mp4", sw, sh)
    if kind == "quiz":
        fr = Image.fromarray(rd.get(int(15.4 * FPS))).crop((1170, 760, 2110, 1330))
    else:
        fr = Image.fromarray(rd.get(int(17.0 * FPS)))
    h = int(fr.height * width / fr.width)
    im = fr.resize((width, h), Image.LANCZOS).convert("RGBA")
    m = Image.new("L", im.size, 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, width - 1, h - 1), radius=int(width * 0.025), fill=255)
    im.putalpha(m)
    return im


def soft_shadow(size, radius, blur=40, alpha=0.18):
    w, h = size
    m = Image.new("L", (w + 4 * blur, h + 4 * blur), 0)
    ImageDraw.Draw(m).rounded_rectangle((2 * blur, 2 * blur + blur // 3, 2 * blur + w, 2 * blur + h + blur // 3), radius=radius, fill=255)
    m = m.filter(ImageFilter.GaussianBlur(blur))
    s = Image.new("RGBA", m.size, (0, 0, 0, 0))
    s.putalpha(m.point(lambda v: int(v * alpha)))
    return s


def vert_frame(t: float, _stage, ow: int) -> Image.Image:
    W, H = ow, int(ow * 16 / 9)
    k = W / 1080
    start = 0.0
    for bars, kind, name, l1, l2 in V_SCENES:
        dur = bars * V_BAR
        if t < start + dur or (kind == "end"):
            break
        start += dur
    u = t - start
    dark = 1.0 if name and name.startswith("dark") else 0.0
    bg = DARK_BG if dark else (242, 242, 245)
    img = Image.new("RGBA", (W, H), bg + (255,))
    ink = (245, 245, 247, 255) if dark else (22, 22, 26, 255)
    mute = (160, 160, 168, 255) if dark else (96, 96, 104, 255)
    if kind == "title":
        a = out_expo(u / 0.35)
        l = text_layer(l1, int(118 * k), 700, ink)
        put(img, l, 90 * k + (1 - a) * 40 * k, H * 0.40, a)
        a2 = out_expo((u - V_BEAT * 2) / 0.35)
        l = text_layer(l2, int(50 * k), 450, mute)
        put(img, l, 90 * k + (1 - a2) * 40 * k, H * 0.40 + 170 * k, a2)
        ic = Image.open(ICON).convert("RGBA").resize((int(150 * k), int(150 * k)), Image.LANCZOS)
        m = Image.new("L", ic.size, 0)
        ImageDraw.Draw(m).rounded_rectangle((0, 0, ic.width - 1, ic.height - 1), radius=int(34 * k), fill=255)
        ic.putalpha(Image.fromarray(np.minimum(np.array(ic.getchannel("A")), np.array(m))))
        put(img, ic, 96 * k, H * 0.40 - 200 * k, out_expo((u - 0.1) / 0.35))
        ph = phone_shot("light-tasks", int(640 * k))
        rise = out_expo((u - V_BAR) / 0.5)
        if rise > 0:
            sh = soft_shadow(ph.size, int(ph.width * 0.09), blur=int(36 * k), alpha=0.22)
            y = H - (H * 0.36) * rise
            put(img, sh, (W - ph.width) / 2 - 72 * k, y - 72 * k, rise)
            put(img, ph, (W - ph.width) / 2, y, rise)
    elif kind == "end":
        end_card(img, t, start, 0.0)
    else:
        # headline at the top, the screen below with a slow push
        push = 1.0 + 0.035 * (u / (bars * V_BAR))
        if kind == "phone":
            base = phone_shot(name, int(640 * k))
        else:
            base = desk_still(name, int(1000 * k))
        sc = base.resize((int(base.width * push), int(base.height * push)), Image.BICUBIC)
        x = (W - sc.width) / 2
        y = H * 0.30 + (H * 0.70 - sc.height) / 2 * (0.25 if kind == "phone" else 0.6)
        enter = out_expo(u / 0.32)
        y += (1 - enter) * 60 * k
        sh = soft_shadow(sc.size, int(sc.width * 0.09), blur=int(36 * k), alpha=0.22 if not dark else 0.5)
        put(img, sh, x - 72 * k, y - 72 * k, enter)
        put(img, sc, x, y, enter)
        a = out_expo(u / 0.28)
        h1 = text_layer(l1, int(96 * k), 700, ink)
        put(img, h1, 90 * k + (1 - a) * 30 * k, 190 * k, a)
        a2 = out_expo((u - V_BEAT) / 0.28)
        h2 = text_layer(l2, int(46 * k), 450, mute)
        put(img, h2, 90 * k + (1 - a2) * 30 * k, 190 * k + 132 * k, a2)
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
SPECS = {
    "demo": dict(frame=demo_frame, audio=demo_audio, length=lambda: DEMO_LEN, rec="demo", aspect=(16, 9)),
    "tutorial": dict(frame=tut_frame, audio=tut_audio, length=lambda: TUT_LEN, rec="tutorial", aspect=(16, 9)),
    "vertical": dict(frame=vert_frame, audio=vert_audio, length=lambda: V_LEN, rec=None, aspect=(9, 16)),
}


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
    stage = Stage(spec["rec"], ow, oh) if spec["rec"] else None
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
    stage = Stage(spec["rec"], ow, oh) if spec["rec"] else None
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


if __name__ == "__main__":
    name = sys.argv[1]
    mode = sys.argv[2] if len(sys.argv) > 2 else "sheet"
    if mode == "sheet":
        sheet(name)
    elif mode == "frame":
        t = float(sys.argv[3])
        spec = SPECS[name]
        ow, oh = size_for(name, False)
        stage = Stage(spec["rec"], ow, oh) if spec["rec"] else None
        spec["frame"](t, stage, ow).convert("RGB").save(OUT / f"{name}-frame.png")
    else:
        render(name, draft=(mode == "draft"))
