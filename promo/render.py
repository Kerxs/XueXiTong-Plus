"""Renders the promo video frame by frame (Pillow + numpy) and encodes it with ffmpeg.

  python render.py sheet            key frames of every scene -> out/sheet.png
  python render.py draft            960x540, 30 fps          -> out/draft.mp4
  python render.py final            1920x1080, 60 fps        -> out/XueXiTong-Plus-intro-1080p.mp4 + poster.png
  python render.py web              compressed copy of final -> ../site/media/intro.mp4 + poster.jpg

Timing comes from timeline.py, the sound from audio.py (out/music.wav).
Screenshots: shots/ (capture.py) and shots/phone/ (emulator). The lecture in the
“one video at a time” shot is lecture.py's made-up course.
"""
from __future__ import annotations

import math
import os
import subprocess
import sys
from functools import lru_cache
from multiprocessing import Pool
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

import timeline as tl

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
OUT = HERE / "out"
SHOTS = HERE / "shots"
FONT = r"C:\Windows\Fonts\NotoSansSC-VF.ttf"
MONO = r"C:\Windows\Fonts\CascadiaMono.ttf" if Path(r"C:\Windows\Fonts\CascadiaMono.ttf").exists() else r"C:\Windows\Fonts\consola.ttf"
W, H = tl.W, tl.H

# palette
INK = (29, 29, 31)
PAPER = (245, 245, 247)
WHITE = (255, 255, 255)
GREY = (110, 110, 115)
GREY_D = (161, 161, 166)
BLUE = (41, 112, 255)
GREEN = (52, 199, 89)


# ---------- easing ----------
def clamp(x: float, a: float = 0.0, b: float = 1.0) -> float:
    return a if x < a else b if x > b else x


def bezier(p1x, p1y, p2x, p2y):
    """CSS cubic-bezier as a function of x in [0, 1]."""
    def f(x: float) -> float:
        x = clamp(x)
        lo, hi = 0.0, 1.0
        for _ in range(24):
            t = (lo + hi) / 2
            bx = 3 * (1 - t) ** 2 * t * p1x + 3 * (1 - t) * t ** 2 * p2x + t ** 3
            if bx < x:
                lo = t
            else:
                hi = t
        t = (lo + hi) / 2
        return 3 * (1 - t) ** 2 * t * p1y + 3 * (1 - t) * t ** 2 * p2y + t ** 3
    return f


ease = bezier(0.25, 0.1, 0.25, 1.0)
ease_out = bezier(0.16, 1.0, 0.3, 1.0)
ease_in_out = bezier(0.65, 0.0, 0.35, 1.0)


def prog(t: float, start: float, dur: float, fn=ease_out) -> float:
    return fn(clamp((t - start) / dur))


def fade_window(t: float, start: float, end: float, fin: float = 0.6, fout: float = 0.4) -> float:
    """1 between start and end, ramping in over fin and out over fout."""
    if t < start or t > end:
        return 0.0
    return min(ease_out(clamp((t - start) / fin)), ease(clamp((end - t) / fout)))


# ---------- assets ----------
@lru_cache(maxsize=None)
def font(size: int, weight: int = 400, mono: bool = False) -> ImageFont.FreeTypeFont:
    if mono:
        return ImageFont.truetype(MONO, size)
    f = ImageFont.truetype(FONT, size)
    try:
        f.set_variation_by_axes([weight])
    except Exception:  # noqa: BLE001
        pass
    return f


@lru_cache(maxsize=None)
def text_img(text: str, size: int, weight: int, color: tuple, mono: bool = False, pad: int = 24) -> Image.Image:
    f = font(size, weight, mono)
    box = f.getbbox(text)
    w, h = box[2] - box[0] + pad * 2, box[3] - box[1] + pad * 2
    im = Image.new("RGBA", (w, h), color + (0,))
    ImageDraw.Draw(im).text((pad - box[0], pad - box[1]), text, font=f, fill=color + (255,))
    return im


def put(canvas: Image.Image, im: Image.Image, cx: float, cy: float, alpha: float = 1.0, blur: float = 0.0,
        scale: float = 1.0, anchor: str = "mm") -> None:
    if alpha <= 0.003:
        return
    if scale != 1.0:
        im = im.resize((max(1, int(im.width * scale)), max(1, int(im.height * scale))), Image.LANCZOS)
    if blur > 0.3:
        im = im.filter(ImageFilter.GaussianBlur(blur))
    if alpha < 0.999:
        a = im.getchannel("A").point(lambda v: int(v * alpha))
        im = im.copy()
        im.putalpha(a)
    x = cx - im.width / 2 if anchor[0] == "m" else cx if anchor[0] == "l" else cx - im.width
    y = cy - im.height / 2 if anchor[1] == "m" else cy if anchor[1] == "t" else cy - im.height
    canvas.alpha_composite(im, (int(round(x)), int(round(y))))


def reveal(canvas, text, size, weight, color, cx, cy, t, start, dur=0.9, rise=26, end=None, out_dur=0.45,
           anchor="mm", mono=False):
    """Apple-style text entrance: blurred and lower -> sharp and in place; optional exit."""
    if t < start:
        return
    p = prog(t, start, dur)
    a = p
    if end is not None and t > end:
        q = ease(clamp((t - end) / out_dur))
        a *= 1 - q
        p = 1 + q * 0.4
    put(canvas, text_img(text, size, weight, color, mono), cx, cy + (1 - p) * rise, alpha=a,
        blur=max(0.0, (1 - min(p, 1)) * 14), anchor=anchor)


def words(canvas, parts, size, weight, color, cx, cy, t, start, stagger=0.16, end=None, gap=0):
    """Several pieces on one line, each with its own staggered entrance."""
    imgs = [text_img(p, size, weight, color) for p in parts]
    pad = 24
    total = sum(i.width - 2 * pad for i in imgs) + gap * (len(imgs) - 1)
    x = cx - total / 2
    for i, (p, im) in enumerate(zip(parts, imgs)):
        reveal(canvas, p, size, weight, color, x - pad, cy, t, start + i * stagger, end=end, anchor="lm")
        x += im.width - 2 * pad + gap


@lru_cache(maxsize=None)
def load(name: str) -> Image.Image:
    return Image.open(SHOTS / name).convert("RGBA")


@lru_cache(maxsize=None)
def icon(size: int) -> Image.Image:
    return Image.open(ROOT / "assets" / "learning_plus.png").convert("RGBA").resize((size, size), Image.LANCZOS)


def rounded(im: Image.Image, radius: int) -> Image.Image:
    mask = Image.new("L", im.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, im.width - 1, im.height - 1), radius, fill=255)
    out = im.copy()
    out.putalpha(ImageChops.multiply(out.getchannel("A"), mask))
    return out


@lru_cache(maxsize=None)
def card(name: str, width: int, radius: int, crop: tuple | None = None) -> Image.Image:
    im = load(name)
    if crop:
        im = im.crop(crop)
    h = int(im.height * width / im.width)
    return rounded(im.resize((width, h), Image.LANCZOS), radius)


@lru_cache(maxsize=None)
def shadow(w: int, h: int, radius: int, blur: int = 40, opacity: int = 90) -> Image.Image:
    pad = blur * 3
    im = Image.new("RGBA", (w + pad * 2, h + pad * 2), (0, 0, 0, 0))
    ImageDraw.Draw(im).rounded_rectangle((pad, pad + blur // 2, pad + w, pad + h + blur // 2), radius,
                                         fill=(0, 0, 0, opacity))
    return im.filter(ImageFilter.GaussianBlur(blur))


def perspective_coeffs(src, dst):
    """Coefficients for Image.transform(PERSPECTIVE) mapping dst quad -> src quad."""
    a = []
    b = []
    for (x, y), (u, v) in zip(dst, src):
        a.append([x, y, 1, 0, 0, 0, -u * x, -u * y])
        a.append([0, 0, 0, x, y, 1, -v * x, -v * y])
        b += [u, v]
    return np.linalg.solve(np.array(a, float), np.array(b, float)).tolist()


def tilted(im: Image.Image, tilt: float) -> tuple[Image.Image, int, int]:
    """Lean the top edge back (tilt 0..1): the top gets narrower, like a screen seen from below."""
    w, h = im.size
    inset = w * 0.09 * tilt
    lift = h * 0.10 * tilt
    dst = [(inset, lift), (w - inset, lift), (w, h), (0, h)]
    coeffs = perspective_coeffs([(0, 0), (w, 0), (w, h), (0, h)], dst)
    out = im.transform((w, h), Image.PERSPECTIVE, coeffs, Image.BICUBIC)
    return out, 0, 0


def place_card(canvas, im: Image.Image, cx, top, scale=1.0, alpha=1.0, tilt=0.0, shadow_k=1.0, radius=28):
    if alpha <= 0.003:
        return
    if scale != 1.0:
        im = im.resize((int(im.width * scale), int(im.height * scale)), Image.BICUBIC)
    if tilt > 0.002:
        im, _, _ = tilted(im, tilt)
    if shadow_k > 0.01:
        sh = shadow(im.width, im.height, radius)
        pad = (sh.width - im.width) // 2
        put(canvas, sh, cx, top - pad + sh.height / 2, alpha=alpha * shadow_k * (1 - tilt))
    put(canvas, im, cx, top + im.height / 2, alpha=alpha)


def bg(color) -> Image.Image:
    return Image.new("RGBA", (W, H), color + (255,))


def glow(canvas, cx, cy, radius, color, alpha):
    if alpha <= 0.01:
        return
    size = int(radius * 2)
    g = _glow(size, color)
    put(canvas, g, cx, cy, alpha=alpha)


@lru_cache(maxsize=None)
def _glow(size: int, color: tuple) -> Image.Image:
    y, x = np.mgrid[0:size, 0:size]
    r = np.hypot(x - size / 2, y - size / 2) / (size / 2)
    a = np.clip(1 - r, 0, 1) ** 2.2 * 255
    im = np.zeros((size, size, 4), np.uint8)
    im[..., 0], im[..., 1], im[..., 2] = color
    im[..., 3] = a.astype(np.uint8)
    return Image.fromarray(im, "RGBA")


# ---------- scenes ----------
def s_intro(t, d):
    c = bg((0, 0, 0))
    words(c, ["网课，", "很多。"], 96, 700, WHITE, W / 2, H / 2 - 70, t, 0.45, stagger=0.42, end=d - 0.55)
    words(c, ["时间，", "很少。"], 96, 700, GREY_D, W / 2, H / 2 + 70, t, 2.15, stagger=0.42, end=d - 0.55)
    return c


TITLE = list("学习通") + [" "] + list("PLUS")


def s_brand(t, d):
    c = bg((0, 0, 0))
    out = prog(t, d - 0.5, 0.5, ease)
    a_icon = prog(t, 0.25, 1.1) * (1 - out)
    s = 0.82 + 0.18 * prog(t, 0.25, 1.6)
    glow(c, W / 2, H / 2 - 80, 420, (90, 140, 255), 0.55 * a_icon * (0.85 + 0.15 * math.sin(t * 2)))
    put(c, icon(220), W / 2, H / 2 - 80 - out * 30, alpha=a_icon, scale=s, blur=(1 - prog(t, 0.25, 0.9)) * 10)
    # the title, letter by letter (like the app's launch animation)
    f_imgs = [text_img(ch, 92, 800, WHITE) for ch in TITLE]
    pad = 24
    widths = [im.width - 2 * pad if ch != " " else 28 for ch, im in zip(TITLE, f_imgs)]
    x = W / 2 - sum(widths) / 2
    for i, (ch, im, w) in enumerate(zip(TITLE, f_imgs, widths)):
        if ch != " ":
            p = prog(t, 1.1 + i * 0.06, 0.9)
            put(c, im, x - pad + im.width / 2, H / 2 + 120 + (1 - p) * 40 - out * 30, alpha=p * (1 - out),
                blur=(1 - p) * 12)
        x += w
    reveal(c, "Windows · Android", 34, 500, GREY_D, W / 2, H / 2 + 215, t, 2.2, end=d - 0.5)
    return c


def s_auto(t, d):
    c = bg(PAPER)
    # headline: the items appear one per beat, with a tick (timeline.AUTO_ITEM_T)
    x_parts = [f"{w}{'、' if i < 4 else '。'}" for i, w in enumerate(tl.AUTO_ITEMS)]
    imgs = [text_img(p, 66, 800, INK) for p in x_parts]
    pad = 24
    total = sum(i.width - 2 * pad for i in imgs)
    x = W / 2 - total / 2
    start = tl.SCENES[2][1]
    for p, im, ti in zip(x_parts, imgs, tl.AUTO_ITEM_T):
        reveal(c, p, 66, 800, INK, x - pad, 120, t, ti - start - 0.05, dur=0.6, anchor="lm", end=d - 0.45)
        x += im.width - 2 * pad
    reveal(c, "自动完成。", 66, 800, BLUE, W / 2, 205, t, 4.3, dur=0.8, end=d - 0.45)
    # the run panel: rises in leaning back, settles, then a slow push in
    shot = card("desktop-light-run.png", 1640, 28)
    p = prog(t, 0.0, 2.2, ease_out)
    tilt = 1 - p
    push = 1 + 0.07 * prog(t, 2.2, d - 2.2, ease_in_out)
    top = 270 + (1 - p) * 420 - (push - 1) * 300
    a = prog(t, 0.0, 0.8) * (1 - prog(t, d - 0.4, 0.4, ease))
    place_card(c, shot, W / 2, top, scale=push, alpha=a, tilt=tilt * 0.9)
    return c


def s_visible(t, d):
    c = bg((0, 0, 0))
    # the right half of the dark run panel: video preview + the quiz
    panel = card("desktop-dark-run.png", 900, 30, crop=(1150, 84, 2132, 1480))
    p = prog(t, 0.0, 1.6)
    push = 1 + 0.05 * prog(t, 1.4, d - 1.4, ease_in_out)
    a = (1 - prog(t, d - 0.4, 0.4, ease))
    place_card(c, panel, 1290 + (1 - p) * 260, 95 - (push - 1) * 260, scale=push * (0.97 + 0.03 * p),
               alpha=p * a, shadow_k=0.0, radius=30)
    reveal(c, "看得见", 92, 800, WHITE, 140, 430, t, 0.5, anchor="lm", end=d - 0.45)
    reveal(c, "每一步。", 92, 800, WHITE, 140, 545, t, 0.8, anchor="lm", end=d - 0.45)
    reveal(c, "题库 · AI · 题目里的图片也能认", 36, 500, GREY_D, 144, 655, t, 1.8, anchor="lm", end=d - 0.45)
    reveal(c, "视频画面和每道题的答案、来源，实时显示", 28, 400, GREY, 144, 712, t, 2.4, anchor="lm",
           end=d - 0.45)
    return c


LOG = [
    (0.6, "09:41:02", "INFO", "视频进度已同步：3.2 导体的静电平衡.mp4", INK),
    (1.2, "09:41:18", "INFO", "开始任务: 3.2 章节检测", INK),
    (2.2, "09:41:30", "WARNING", "网络连接中断，等待网络恢复后继续…", (214, 120, 0)),
    (3.4, "09:43:05", "WARNING", "仍在等待网络恢复（已等待约 2 分钟）", (214, 120, 0)),
    (4.6, "09:44:12", "INFO", "网络已恢复（中断约 162 秒），继续任务", (30, 150, 70)),
    (5.4, "09:44:13", "OK", "任务完成: 3.2 章节检测", (30, 150, 70)),
]


def s_steady(t, d):
    c = bg(PAPER)
    end = d - 0.45
    reveal(c, "不容易卡住。", 92, 800, INK, W / 2, 150, t, 0.2, end=end)
    reveal(c, "断网等待 · 出错重试 · 意外退出自动重新开始", 36, 500, GREY, W / 2, 245, t, 0.8, end=end)
    # a log card in the app's style
    a = prog(t, 0.3, 0.8) * (1 - prog(t, end, 0.45, ease))
    cw, ch = 1320, 520
    box = Image.new("RGBA", (cw, ch), (0, 0, 0, 0))
    bd = ImageDraw.Draw(box)
    bd.rounded_rectangle((0, 0, cw - 1, ch - 1), 28, fill=WHITE + (255,))
    bd.text((48, 36), "运行日志", font=font(34, 700), fill=INK)
    y = 120
    for start, clock, level, msg, color in LOG:
        q = prog(t, start, 0.5)
        if q <= 0:
            continue
        line = Image.new("RGBA", (cw - 80, 54), (0, 0, 0, 0))
        ld = ImageDraw.Draw(line)
        if level == "WARNING" and t < 4.6:
            ld.rounded_rectangle((0, 2, cw - 81, 52), 12, fill=(255, 244, 222, 255))
        ld.text((16, 10), clock, font=font(26, mono=True), fill=GREY)
        ld.text((170, 10), level, font=font(26, mono=True), fill=color)
        ld.text((330, 6), msg, font=font(28, 500), fill=color if level != "INFO" else INK)
        lim = line.copy()
        lim.putalpha(lim.getchannel("A").point(lambda v, q=q: int(v * q)))
        box.alpha_composite(lim, (40, int(y + (1 - q) * 18)))
        y += 62
    sh = shadow(cw, ch, 28, 36, 60)
    put(c, sh, W / 2, 330 + ch / 2 + 12, alpha=a)
    put(c, box, W / 2, 330 + ch / 2, alpha=a)
    # status pill: offline -> online
    online = t >= 4.6
    pill = "正在等待网络" if 2.2 <= t < 4.6 else "正在运行"
    col = (214, 120, 0) if not online and t >= 2.2 else (30, 150, 70)
    pi = text_img("● " + pill, 30, 700, col)
    put(c, pi, W / 2 + cw / 2 - 40, 330 + 58, alpha=a * prog(t, 0.6, 0.5), anchor="rm")
    return c


def s_one(t, d):
    from lecture import conductor

    c = bg((0, 0, 0))
    end = d - 0.45
    reveal(c, "一次只看一个视频。", 84, 800, WHITE, W / 2, 140, t, 0.15, end=end)
    reveal(c, "保护已看的进度。", 40, 500, GREY_D, W / 2, 232, t, 0.7, end=end)
    a = prog(t, 0.25, 0.8) * (1 - prog(t, end, 0.45, ease))
    frame = conductor(6.0 + t * 1.2).convert("RGBA").resize((1024, 576), Image.LANCZOS)
    frame = rounded(frame, 22)
    put(c, frame, W / 2, 330 + 288 + (1 - prog(t, 0.25, 1.0)) * 40, alpha=a)
    # progress bar under the video
    bar_w, y = 1024, 960
    p = 0.38 + 0.2 * prog(t, 0.6, d - 1.0, ease_in_out)
    layer = Image.new("RGBA", (bar_w + 40, 70), (0, 0, 0, 0))
    ld = ImageDraw.Draw(layer)
    ld.rounded_rectangle((20, 10, 20 + bar_w, 18), 4, fill=(60, 60, 64, 255))
    ld.rounded_rectangle((20, 10, 20 + int(bar_w * p), 18), 4, fill=BLUE + (255,))
    secs = int(754 * p)
    ld.text((20, 30), "3.2 导体的静电平衡.mp4", font=font(24, 500), fill=GREY_D)
    ld.text((20 + bar_w, 30), f"{secs // 60:02d}:{secs % 60:02d} / 12:34", font=font(24, mono=True),
            fill=GREY_D, anchor="ra")
    put(c, layer, W / 2, y, alpha=a)
    return c


@lru_cache(maxsize=None)
def phone_screen(name: str, width: int) -> Image.Image:
    im = load(f"phone/{name}.png")
    im = im.crop((0, 0, im.width, 2290))           # drop the system navigation bar
    h = int(im.height * width / im.width)
    return im.resize((width, h), Image.LANCZOS)


@lru_cache(maxsize=None)
def phone_body(sw: int, sh: int) -> Image.Image:
    bez = 18
    w, h = sw + bez * 2, sh + bez * 2
    im = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, w - 1, h - 1), 64, fill=(18, 18, 20, 255))
    d.rounded_rectangle((3, 3, w - 4, h - 4), 61, outline=(70, 70, 76, 255), width=2)
    return im


def s_phone(t, d):
    c = bg(PAPER)
    end = d - 0.45
    reveal(c, "手机上", 92, 800, INK, 200, 400, t, 0.3, anchor="lm", end=end)
    reveal(c, "也一样。", 92, 800, INK, 200, 515, t, 0.55, anchor="lm", end=end)
    reveal(c, "Android 手机版，界面与电脑版一致", 36, 500, GREY, 204, 625, t, 1.2, anchor="lm", end=3.6)
    reveal(c, "验证码，也能自动识别。", 44, 700, BLUE, 204, 625, t, 3.9, anchor="lm", end=end)
    sw = 430
    screens = [("light-tasks", 0.0), ("light-quiz", 2.6), ("dark-quiz", 5.0)]
    body = phone_body(sw, phone_screen("light-tasks", sw).height)
    p = prog(t, 0.0, 1.4)
    a = 1 - prog(t, end, 0.45, ease)
    cx, top = 1270, 66 + (1 - p) * 400
    sh = shadow(body.width, body.height, 64, 40, 80)
    put(c, sh, cx, top + body.height / 2 + 14, alpha=p * a)
    put(c, body, cx, top + body.height / 2, alpha=p * a)
    screen = None
    for name, s0 in screens:
        im = rounded(phone_screen(name, sw), 48)
        if t >= s0:
            k = prog(t, s0, 0.5, ease) if s0 > 0 else 1.0
            if screen is None or k >= 1:
                screen = im
            else:
                screen = Image.blend(screen, im, k)
    put(c, screen, cx, top + body.height / 2, alpha=p * a)
    return c


def shield(size: int, color, check_p: float) -> Image.Image:
    s = size
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    pts = [(s * 0.5, s * 0.04), (s * 0.88, s * 0.18), (s * 0.86, s * 0.52), (s * 0.5, s * 0.96),
           (s * 0.14, s * 0.52), (s * 0.12, s * 0.18)]
    d.polygon(pts, fill=color + (255,))
    big = im.resize((s, s))
    if check_p > 0:
        a, b, e = (s * 0.31, s * 0.50), (s * 0.45, s * 0.64), (s * 0.70, s * 0.36)
        seg1 = min(1, check_p * 2)
        p1 = (a[0] + (b[0] - a[0]) * seg1, a[1] + (b[1] - a[1]) * seg1)
        d2 = ImageDraw.Draw(big)
        d2.line([a, p1], fill=(255, 255, 255, 255), width=int(s * 0.07), joint="curve")
        if check_p > 0.5:
            seg2 = (check_p - 0.5) * 2
            p2 = (b[0] + (e[0] - b[0]) * seg2, b[1] + (e[1] - b[1]) * seg2)
            d2.line([b, p2], fill=(255, 255, 255, 255), width=int(s * 0.07), joint="curve")
    return big


def s_signed(t, d):
    c = bg((0, 0, 0))
    end = d - 0.45
    a = prog(t, 0.2, 0.9) * (1 - prog(t, end, 0.45, ease))
    glow(c, W / 2, 330, 330, (52, 199, 89), 0.45 * a)
    put(c, shield(230, (48, 176, 80), prog(t, 0.6, 0.7, ease)), W / 2, 330, alpha=a,
        scale=0.9 + 0.1 * prog(t, 0.2, 1.0), blur=(1 - prog(t, 0.2, 0.8)) * 10)
    reveal(c, "修复，自动送达。", 84, 800, WHITE, W / 2, 570, t, 0.7, end=end)
    reveal(c, "只运行开发者签名的代码；出问题自动退回自带版本。", 36, 500, GREY_D, W / 2, 660, t, 1.3, end=end)
    row = card("desktop-dark-settings-auto.png", 1100, 18, crop=(770, 690, 2030, 760))
    place_card(c, row, W / 2, 770 + (1 - prog(t, 1.8, 0.8)) * 30, alpha=prog(t, 1.8, 0.8) *
               (1 - prog(t, end, 0.45, ease)), shadow_k=0, radius=18)
    return c


def lock(size: int, color, open_p: float) -> Image.Image:
    s = size
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    lift = s * 0.10 * (1 - open_p)
    d.rounded_rectangle((s * 0.16, s * 0.44, s * 0.84, s * 0.94), int(s * 0.1), fill=color + (255,))
    d.arc((s * 0.27, s * 0.08 - lift, s * 0.73, s * 0.62 - lift), 180, 360, fill=color + (255,), width=int(s * 0.09))
    d.line((s * 0.27 + s * 0.045, s * 0.35 - lift, s * 0.27 + s * 0.045, s * 0.5), fill=color + (255,),
           width=int(s * 0.09))
    d.line((s * 0.73 - s * 0.045, s * 0.35 - lift, s * 0.73 - s * 0.045, s * 0.5), fill=color + (255,),
           width=int(s * 0.09))
    d.ellipse((s * 0.45, s * 0.6, s * 0.55, s * 0.7), fill=(255, 255, 255, 255))
    d.rectangle((s * 0.48, s * 0.66, s * 0.52, s * 0.8), fill=(255, 255, 255, 255))
    return im


def s_local(t, d):
    c = bg(PAPER)
    end = d - 0.45
    a = prog(t, 0.15, 0.8) * (1 - prog(t, end, 0.45, ease))
    put(c, lock(200, INK, prog(t, 0.4, 0.5, ease)), W / 2, 330, alpha=a, scale=0.92 + 0.08 * prog(t, 0.15, 1.0))
    reveal(c, "数据留在本机。", 84, 800, INK, W / 2, 560, t, 0.6, end=end)
    reveal(c, "账号、密码和 API Key 加密保存 · 匿名统计可随时关闭", 36, 500, GREY, W / 2, 650, t, 1.2, end=end)
    return c


def s_end(t, d):
    c = bg(WHITE)
    a = prog(t, 0.1, 1.0)
    put(c, icon(170), W / 2, 330, alpha=a, scale=0.9 + 0.1 * prog(t, 0.1, 1.4), blur=(1 - prog(t, 0.1, 0.8)) * 8)
    reveal(c, "学习通 PLUS", 96, 800, INK, W / 2, 520, t, 0.45)
    reveal(c, "Windows · Android · 开源免费", 38, 500, GREY, W / 2, 612, t, 0.9)
    reveal(c, "github.com/Kerxs/XueXiTong-Plus", 34, 600, BLUE, W / 2, 690, t, 1.3)
    reveal(c, "仅供学习交流使用 · 与超星、学习通官方无关", 24, 400, GREY_D, W / 2, 980, t, 1.8)
    fade = prog(t, d - 0.7, 0.7, ease)
    if fade > 0:
        c.alpha_composite(Image.new("RGBA", (W, H), (255, 255, 255, int(255 * fade))))
    return c


SCENE_FN = {"intro": s_intro, "brand": s_brand, "auto": s_auto, "visible": s_visible, "steady": s_steady,
            "one": s_one, "phone": s_phone, "signed": s_signed, "local": s_local, "end": s_end}
XFADE = 0.28


def frame(t: float) -> Image.Image:
    name, local, dur = tl.scene_at(t)
    im = SCENE_FN[name](local, dur)
    idx = [s[0] for s in tl.SCENES].index(name)
    if idx > 0 and local < XFADE:
        pname, a, b = tl.SCENES[idx - 1]
        prev = SCENE_FN[pname](b - a - 1e-3, b - a)
        im = Image.blend(prev, im, ease(local / XFADE))
    return im.convert("RGB")


# ---------- output ----------
def ffmpeg() -> str:
    tools = HERE / ".tools" / "ffmpeg-env" / "Lib" / "site-packages" / "imageio_ffmpeg" / "binaries"
    return str(next(tools.glob("ffmpeg-*.exe")))


def render_chunk(args) -> str:
    idx, f0, f1, fps, size, path = args
    w, h = size
    proc = subprocess.Popen([ffmpeg(), "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                             "-s", f"{w}x{h}", "-r", str(fps), "-i", "-", "-c:v", "libx264", "-preset", "slow",
                             "-crf", "16", "-pix_fmt", "yuv420p", "-x264-params", "keyint=120", path],
                            stdin=subprocess.PIPE)
    for i in range(f0, f1):
        im = frame(i / fps)
        if (w, h) != (W, H):
            im = im.resize((w, h), Image.LANCZOS)
        proc.stdin.write(im.tobytes())
    proc.stdin.close()
    if proc.wait():
        raise RuntimeError(f"ffmpeg failed on chunk {idx}")
    return path


def render_video(out: Path, fps: int, size: tuple[int, int], workers: int = 0) -> Path:
    total = int(round(tl.DURATION * fps))
    workers = workers or max(2, (os.cpu_count() or 4) - 4)
    n_chunks = workers * 2
    step = math.ceil(total / n_chunks)
    tmp = OUT / "chunks"
    tmp.mkdir(parents=True, exist_ok=True)
    jobs = [(k, k * step, min(total, (k + 1) * step), fps, size, str(tmp / f"c{k:03d}.mp4"))
            for k in range(n_chunks) if k * step < total]
    with Pool(workers) as pool:
        for done in pool.imap_unordered(render_chunk, jobs):
            print("chunk", Path(done).name, flush=True)
    listing = tmp / "list.txt"
    listing.write_text("".join(f"file '{Path(j[5]).name}'\n" for j in jobs), encoding="utf-8")
    music = OUT / "music.wav"
    subprocess.run([ffmpeg(), "-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", str(listing),
                    "-i", str(music), "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k",
                    "-shortest", "-movflags", "+faststart", str(out)], check=True)
    for j in jobs:
        Path(j[5]).unlink()
    listing.unlink()
    print(out, f"{out.stat().st_size / 1e6:.1f} MB")
    return out


def sheet() -> Path:
    thumbs = []
    for name, a, b in tl.SCENES:
        for k in (0.35, 0.6, 0.97):
            t = a + (b - a) * k
            thumbs.append((f"{name} {t:.1f}s", frame(t).resize((480, 270), Image.LANCZOS)))
    cols = 6
    rows = math.ceil(len(thumbs) / cols)
    s = Image.new("RGB", (cols * 490, rows * 300), (40, 40, 40))
    d = ImageDraw.Draw(s)
    for i, (label, im) in enumerate(thumbs):
        x, y = (i % cols) * 490 + 5, (i // cols) * 300 + 5
        s.paste(im, (x, y))
        d.text((x + 4, y + 272), label, font=font(18, 500), fill=(230, 230, 230))
    path = OUT / "sheet.png"
    s.save(path)
    print(path)
    return path


def web(src: Path) -> None:
    site = ROOT / "site" / "media"
    site.mkdir(parents=True, exist_ok=True)
    subprocess.run([ffmpeg(), "-y", "-loglevel", "error", "-i", str(src), "-c:v", "libx264", "-preset", "slow",
                    "-crf", "26", "-maxrate", "2M", "-bufsize", "4M", "-pix_fmt", "yuv420p", "-c:a", "aac",
                    "-b:a", "128k", "-movflags", "+faststart", str(site / "intro.mp4")], check=True)
    Image.open(OUT / "poster.png").convert("RGB").save(site / "poster.jpg", quality=88)
    print(site / "intro.mp4", f"{(site / 'intro.mp4').stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    sys.path.insert(0, str(HERE))
    OUT.mkdir(exist_ok=True)
    mode = sys.argv[1] if len(sys.argv) > 1 else "sheet"
    if mode == "sheet":
        sheet()
    elif mode == "frame":
        for arg in sys.argv[2:]:
            frame(float(arg)).save(OUT / f"frame-{arg}.png")
    elif mode == "draft":
        render_video(OUT / "draft.mp4", 30, (960, 540))
    elif mode == "final":
        render_video(OUT / "XueXiTong-Plus-intro-1080p.mp4", tl.FPS, (W, H))
        frame(16.0).save(OUT / "poster.png")
    elif mode == "web":
        web(OUT / "XueXiTong-Plus-intro-1080p.mp4")
