"""Captcha-like sample images and what the desktop's ddddocr reads in them.

The phone's CaptchaOcrTest (androidTest) reads the same images with CaptchaOcr.kt and must get the
same text: what matters is that the phone behaves like the desktop, not whether ddddocr is right.
Written to android/app/src/androidTest/assets/ocr-samples/ (PNG files + expected.json). Run again
only when ddddocr or this script changes:

    .venv\\Scripts\\python android\\tools\\make_ocr_samples.py
"""

from __future__ import annotations

import io
import json
import os
import random
import sys

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "android", "app", "src", "androidTest", "assets", "ocr-samples")
CHARS = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghjkmnpqrstuvwxyz23456789"


def _font(size: int):
    for name in ("arial.ttf", "DejaVuSans.ttf", "msyh.ttc"):
        try:
            return ImageFont.truetype(name, size)
        except OSError:
            continue
    return ImageFont.load_default()


def sample(seed: int) -> tuple[bytes, str]:
    rnd = random.Random(seed)
    w, h = rnd.choice([(100, 36), (120, 40), (90, 32), (160, 50), (130, 70)])
    bg = tuple(rnd.randint(200, 255) for _ in range(3))
    img = Image.new("RGB", (w, h), bg)
    d = ImageDraw.Draw(img)
    for _ in range(rnd.randint(2, 6)):
        d.line([(rnd.randrange(w), rnd.randrange(h)) for _ in range(2)],
               fill=tuple(rnd.randint(80, 200) for _ in range(3)), width=rnd.randint(1, 2))
    text = "".join(rnd.choice(CHARS) for _ in range(4))
    font = _font(int(h * 0.7))
    x = rnd.randint(2, 8)
    for ch in text:
        d.text((x, rnd.randint(0, max(1, h // 6))), ch, font=font,
               fill=tuple(rnd.randint(0, 110) for _ in range(3)))
        x += int(h * 0.55) + rnd.randint(-2, 3)
    for _ in range(w * h // 25):
        d.point((rnd.randrange(w), rnd.randrange(h)), fill=tuple(rnd.randint(0, 255) for _ in range(3)))
    if seed % 4 == 1:
        img = img.filter(ImageFilter.SMOOTH)
    if seed % 4 == 2:
        img = img.convert("P", palette=Image.ADAPTIVE, colors=32)
    if seed % 4 == 3:
        img = img.convert("L")
    buf = io.BytesIO()
    img.save(buf, "PNG")
    return buf.getvalue(), text


def main() -> int:
    from ddddocr import DdddOcr

    ocr = DdddOcr(show_ad=False)
    os.makedirs(OUT, exist_ok=True)
    expected = {}
    for seed in range(12):
        data, _drawn = sample(seed)
        name = f"sample{seed:02d}.png"
        with open(os.path.join(OUT, name), "wb") as f:
            f.write(data)
        expected[name] = ocr.classification(data)
    with open(os.path.join(OUT, "expected.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(expected, f, ensure_ascii=False, indent=1)
        f.write("\n")
    print(json.dumps(expected, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
