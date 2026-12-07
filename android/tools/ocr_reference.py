"""Reference for the phone's captcha preprocessing (CaptchaOcr.kt), in plain Python.

ddddocr (api/captcha.py on the desktop) prepares a captcha like this: Pillow opens the PNG,
resizes it to height 64 with LANCZOS, converts it to grayscale ("L"), divides by 255 and feeds
[1, 1, 64, W] to common_old.onnx; the output is CTC-decoded (repeats and index 0 dropped).

The phone cannot use Pillow, so CaptchaOcr.kt redoes Pillow's resampling (libImaging/Resample.c:
the same filter, the same fixed-point coefficients, the same rounding) and its RGB -> L formula.
This file is the same algorithm written once in Python so tests/test_ocr_reference.py can check,
on the desktop, that it gives exactly Pillow's pixels; CaptchaOcr.kt is a line-by-line port of it.
Keep the two in step.

Input is the decoded image as rows of (r, g, b, a) tuples and whether the PNG is a palette image
(Pillow resizes "P" images with NEAREST whatever filter is asked for).
"""

from __future__ import annotations

import math

PRECISION_BITS = 32 - 8 - 2
TARGET_HEIGHT = 64


def _sinc(x: float) -> float:
    if x == 0.0:
        return 1.0
    x *= math.pi
    return math.sin(x) / x


def _lanczos(x: float) -> float:
    if -3.0 <= x < 3.0:
        return _sinc(x) * _sinc(x / 3.0)
    return 0.0


def _coeffs(in_size: int, out_size: int) -> list[tuple[int, list[int]]]:
    """Pillow precompute_coeffs + normalize_coeffs_8bpc: per output pixel (first source pixel,
    integer weights)."""
    scale = in_size / out_size
    filterscale = max(scale, 1.0)
    support = 3.0 * filterscale
    ss = 1.0 / filterscale
    out = []
    for xx in range(out_size):
        center = (xx + 0.5) * scale
        xmin = int(center - support + 0.5)
        if xmin < 0:
            xmin = 0
        xmax = int(center + support + 0.5)
        if xmax > in_size:
            xmax = in_size
        xmax -= xmin
        weights = [_lanczos((x + xmin - center + 0.5) * ss) for x in range(xmax)]
        total = sum(weights)
        if total != 0.0:
            weights = [w / total for w in weights]
        ints = [int(-0.5 + w * (1 << PRECISION_BITS)) if w < 0 else int(0.5 + w * (1 << PRECISION_BITS))
                for w in weights]
        out.append((xmin, ints))
    return out


def _clip8(v: int) -> int:
    v >>= PRECISION_BITS
    return 0 if v < 0 else 255 if v > 255 else v


def _resample(channels: list[list[list[int]]], width: int, height: int, out_w: int, out_h: int):
    """Horizontal pass, then vertical pass, 8 bits in between (as Pillow does)."""
    if out_w != width:
        cx = _coeffs(width, out_w)
        new = []
        for ch in channels:
            rows = []
            for row in ch:
                line = []
                for xmin, k in cx:
                    acc = 1 << (PRECISION_BITS - 1)
                    for i, w in enumerate(k):
                        acc += row[xmin + i] * w
                    line.append(_clip8(acc))
                rows.append(line)
            new.append(rows)
        channels = new
    if out_h != height:
        cy = _coeffs(height, out_h)
        new = []
        for ch in channels:
            rows = []
            for ymin, k in cy:
                line = []
                for x in range(out_w):
                    acc = 1 << (PRECISION_BITS - 1)
                    for i, w in enumerate(k):
                        acc += ch[ymin + i][x] * w
                    line.append(_clip8(acc))
                rows.append(line)
            new.append(rows)
        channels = new
    return channels


def _steps(in_size: int, out_size: int) -> list[int]:
    # Pillow's ImagingScaleAffine: the source coordinate is advanced by adding the scale each step
    # (floating-point sums, not (x + 0.5) * scale), then truncated
    scale = in_size / out_size
    pos = scale * 0.5
    out = []
    for _ in range(out_size):
        out.append(min(in_size - 1, max(0, int(pos))))
        pos += scale
    return out


def _nearest(channels, width, height, out_w, out_h):
    xs, ys = _steps(width, out_w), _steps(height, out_h)
    return [[[ch[y][x] for x in xs] for y in ys] for ch in channels]


def _mul255(v: int, a: int) -> int:
    t = v * a + 128
    return ((t >> 8) + t) >> 8


def preprocess(pixels: list[list[tuple[int, int, int, int]]], palette: bool, has_alpha: bool) -> list[list[int]]:
    """The grayscale 64-high image ddddocr feeds the model, as integers 0..255."""
    height, width = len(pixels), len(pixels[0])
    out_w, out_h = int(width * (TARGET_HEIGHT / height)), TARGET_HEIGHT
    r = [[p[0] for p in row] for row in pixels]
    g = [[p[1] for p in row] for row in pixels]
    b = [[p[2] for p in row] for row in pixels]
    if (out_w, out_h) == (width, height):
        pass
    elif palette:
        r, g, b = _nearest([r, g, b], width, height, out_w, out_h)
    elif has_alpha:
        # Pillow resizes RGBA premultiplied ("RGBa") and divides again afterwards
        a = [[p[3] for p in row] for row in pixels]
        r, g, b = ([[_mul255(c[y][x], a[y][x]) for x in range(width)] for y in range(height)] for c in (r, g, b))
        r, g, b, a = _resample([r, g, b, a], width, height, out_w, out_h)

        def unmul(c):
            # Pillow rgba2rgbA: alpha 0 and 255 copied as they are, otherwise 255 * v / alpha truncated
            return [[c[y][x] if a[y][x] in (0, 255) else min(255, (255 * c[y][x]) // a[y][x])
                     for x in range(out_w)] for y in range(out_h)]
        r, g, b = unmul(r), unmul(g), unmul(b)
    else:
        r, g, b = _resample([r, g, b], width, height, out_w, out_h)
    return [[(r[y][x] * 19595 + g[y][x] * 38470 + b[y][x] * 7471 + 0x8000) >> 16 for x in range(out_w)]
            for y in range(out_h)]


def ctc_decode(indices: list[int], charset: list[str]) -> str:
    out, prev = [], None
    for idx in indices:
        if idx != prev and idx != 0 and 0 <= idx < len(charset):
            out.append(charset[idx])
        prev = idx
    return "".join(out)
