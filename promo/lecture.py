"""Made-up online-course videos for the preview panel in the promo screenshots.

Slide-style lectures (title bar, animated diagram, bullet points, a moving pointer), rendered with
Pillow and encoded by ffmpeg. No real course material. Output: promo/shots/lecture/<n>.mp4
"""
from __future__ import annotations

import math
import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
OUT = HERE / "shots" / "lecture"
FONT = r"C:\Windows\Fonts\NotoSansSC-VF.ttf"
W, H, FPS, SECONDS = 1280, 720, 30, 16


def ffmpeg() -> str:
    tools = HERE / ".tools" / "ffmpeg-env" / "Lib" / "site-packages" / "imageio_ffmpeg" / "binaries"
    return str(next(tools.glob("ffmpeg-*.exe")))


def font(size: int, weight: int = 400) -> ImageFont.FreeTypeFont:
    f = ImageFont.truetype(FONT, size)
    try:
        f.set_variation_by_axes([weight])
    except Exception:  # noqa: BLE001 - not a variable font: default weight
        pass
    return f


def ease(x: float) -> float:
    x = min(1.0, max(0.0, x))
    return 1 - (1 - x) ** 3


def slide(d: ImageDraw.ImageDraw, course: str, title: str, accent, t: float, page: str) -> None:
    d.rectangle((0, 0, W, 72), fill=(28, 52, 96))
    d.text((36, 18), course, font=font(28, 600), fill=(255, 255, 255))
    d.text((W - 36, 22), page, font=font(22), fill=(190, 205, 230), anchor="ra")
    d.text((60, 104), title, font=font(42, 700), fill=(30, 36, 48))
    d.rectangle((60, 160, 60 + int(220 * ease(t / 1.2)), 165), fill=accent)
    d.rectangle((0, H - 34, W, H), fill=(236, 240, 246))
    d.text((36, H - 29), "示例课程 · 仅用于界面演示", font=font(18), fill=(120, 130, 145))


def bullets(d, items, t, x=60, y=210, start=1.0, step=2.2, size=28):
    for i, text in enumerate(items):
        a = ease((t - start - i * step) / 0.6)
        if a <= 0:
            continue
        c = int(255 - (255 - 40) * a)
        d.ellipse((x, y + 14 + i * 64, x + 10, y + 24 + i * 64), fill=(c, c, c))
        d.text((x + 26 + int((1 - a) * 20), y + i * 64), text, font=font(size), fill=(c, c, c))


def pointer(img: Image.Image, t: float, path) -> None:
    k = (t * 0.25) % 1 * (len(path) - 1)
    i = int(k)
    f = k - i
    (x0, y0), (x1, y1) = path[i], path[min(i + 1, len(path) - 1)]
    x, y = x0 + (x1 - x0) * f, y0 + (y1 - y0) * f
    glow = Image.new("RGBA", img.size, (0, 0, 0, 0))
    g = ImageDraw.Draw(glow)
    g.ellipse((x - 16, y - 16, x + 16, y + 16), fill=(255, 60, 60, 90))
    g.ellipse((x - 6, y - 6, x + 6, y + 6), fill=(235, 40, 40, 255))
    img.alpha_composite(glow.filter(ImageFilter.GaussianBlur(2)))


def arrow(d, x0, y0, x1, y1, color, width=3):
    d.line((x0, y0, x1, y1), fill=color, width=width)
    ang = math.atan2(y1 - y0, x1 - x0)
    for s in (-0.45, 0.45):
        d.line((x1, y1, x1 - 14 * math.cos(ang + s), y1 - 14 * math.sin(ang + s)), fill=color, width=width)


def conductor(t: float) -> Image.Image:
    img = Image.new("RGBA", (W, H), (250, 251, 253, 255))
    d = ImageDraw.Draw(img, "RGBA")
    slide(d, "大学物理（上）", "3.2 导体的静电平衡", (66, 133, 244), t, "第 3 章 · 7 / 18")
    cx, cy, r = 900, 410, 130
    # external field lines, bending into the surface
    a = ease((t - 0.5) / 1.5)
    for k in range(-3, 4):
        y = cy + k * 52
        dx = (t * 60) % 80
        for x in range(560, 1240, 80):
            xx = x + dx
            if abs(xx - cx) < r + 10 and abs(y - cy) < r:
                continue
            arrow(d, xx, y, xx + 40, y, (120, 150, 210, int(255 * a)), 2)
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(214, 222, 234), outline=(90, 100, 120), width=4)
    # induced charges appear
    b = ease((t - 2.5) / 2)
    for i in range(9):
        ang = math.pi * (0.5 + i / 8)
        x, y = cx + (r - 18) * math.cos(ang), cy - (r - 18) * math.sin(ang)
        d.text((x, y), "−", font=font(30, 700), fill=(40, 90, 200, int(255 * b)), anchor="mm")
        x2 = cx - (r - 18) * math.cos(ang)
        d.text((x2, y), "+", font=font(30, 700), fill=(210, 60, 60, int(255 * b)), anchor="mm")
    c = ease((t - 5) / 1.2)
    d.text((cx, cy), "E内 = 0", font=font(36, 700), fill=(30, 36, 48, int(255 * c)), anchor="mm")
    bullets(d, ["导体内部场强处处为零", "导体是等势体，表面是等势面", "净电荷只分布在外表面",
                "表面附近场强垂直于表面"], t, start=6.0)
    pointer(img, t, [(cx - r, cy), (cx, cy), (cx + r, cy - 40), (300, 230), (300, 300)])
    return img


def gauss(t: float) -> Image.Image:
    img = Image.new("RGBA", (W, H), (250, 251, 253, 255))
    d = ImageDraw.Draw(img, "RGBA")
    slide(d, "大学物理（上）", "2.4 高斯定理的应用", (52, 168, 83), t, "第 2 章 · 11 / 16")
    cx, cy = 920, 420
    d.ellipse((cx - 10, cy - 10, cx + 10, cy + 10), fill=(210, 60, 60))
    d.text((cx + 16, cy - 30), "q", font=font(28, 700), fill=(210, 60, 60))
    for i in range(16):
        ang = i * math.pi / 8 + t * 0.15
        L = 60 + 160 * ease((t - 0.4) / 2)
        arrow(d, cx + 20 * math.cos(ang), cy + 20 * math.sin(ang), cx + L * math.cos(ang),
              cy + L * math.sin(ang), (230, 120, 110), 2)
    rr = 150 * ease((t - 2.5) / 1.5)
    if rr > 2:
        d.ellipse((cx - rr, cy - rr, cx + rr, cy + rr), outline=(52, 168, 83), width=4)
        d.text((cx + rr * 0.72, cy - rr * 0.95), "高斯面 S", font=font(24, 600), fill=(52, 168, 83))
    f = ease((t - 4.2) / 1.2)
    d.text((80, 220), "∮ E · dS = q / ε0", font=font(46, 700), fill=(30, 36, 48, int(255 * f)))
    bullets(d, ["选取对称的高斯面", "E 在面上大小处处相等", "E · 4πr² = q / ε0",
                "E = q / (4πε0 r²)"], t, y=320, start=6.0, step=2.0)
    pointer(img, t, [(cx, cy), (cx + 150, cy), (300, 245), (300, 450)])
    return img


def practice(t: float) -> Image.Image:
    img = Image.new("RGBA", (W, H), (250, 251, 253, 255))
    d = ImageDraw.Draw(img, "RGBA")
    slide(d, "马克思主义基本原理", "4.1 实践的本质与基本特征", (196, 64, 64), t, "第 4 章 · 3 / 12")
    labels = ["实践", "认识", "再实践", "再认识"]
    cx, cy, R = 910, 420, 150
    for i, lab in enumerate(labels):
        a = ease((t - 0.6 - i * 0.9) / 0.7)
        ang = -math.pi / 2 + i * math.pi / 2
        x, y = cx + R * math.cos(ang), cy + R * math.sin(ang)
        d.rounded_rectangle((x - 70, y - 30, x + 70, y + 30), 14, fill=(255, 236, 236, int(255 * a)),
                            outline=(196, 64, 64, int(255 * a)), width=3)
        d.text((x, y), lab, font=font(28, 700), fill=(150, 40, 40, int(255 * a)), anchor="mm")
    spin = (t * 0.6) % (2 * math.pi)
    b = ease((t - 4.2) / 1)
    for i in range(4):
        a0 = -math.pi / 2 + i * math.pi / 2 + 0.42
        a1 = a0 + math.pi / 2 - 0.84
        pts = [(cx + R * math.cos(a0 + (a1 - a0) * s / 10), cy + R * math.sin(a0 + (a1 - a0) * s / 10))
               for s in range(11)]
        d.line(pts, fill=(196, 64, 64, int(255 * b)), width=3)
        arrow(d, *pts[-2], *pts[-1], (196, 64, 64, int(255 * b)), 3)
    dot = (cx + R * math.cos(spin - math.pi / 2), cy + R * math.sin(spin - math.pi / 2))
    d.ellipse((dot[0] - 7, dot[1] - 7, dot[0] + 7, dot[1] + 7), fill=(196, 64, 64, int(255 * b)))
    bullets(d, ["实践是人能动地改造世界的", "客观物质性活动", "基本特征：客观实在性、",
                "自觉能动性、社会历史性"], t, start=5.5, step=1.8)
    pointer(img, t, [(cx, cy - R), (cx + R, cy), (300, 230), (300, 360)])
    return img


LECTURES = {"conductor": conductor, "gauss": gauss, "practice": practice}


def render(name: str) -> Path:
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"{name}.mp4"
    proc = subprocess.Popen([ffmpeg(), "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24",
                             "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-c:v", "libx264", "-preset",
                             "medium", "-crf", "22", "-pix_fmt", "yuv420p", "-movflags", "+faststart",
                             str(path)], stdin=subprocess.PIPE)
    draw = LECTURES[name]
    for i in range(FPS * SECONDS):
        t = i / FPS
        # the lesson holds its final state for the last seconds, so a loop does not jump mid-sentence
        frame = draw(min(t, SECONDS - 2.5)).convert("RGB")
        proc.stdin.write(np.asarray(frame).tobytes())
    proc.stdin.close()
    if proc.wait():
        raise SystemExit(f"ffmpeg failed for {name}")
    return path


if __name__ == "__main__":
    for n in (sys.argv[1:] or LECTURES):
        print(render(n))
