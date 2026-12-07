"""The phone's captcha OCR (CaptchaOcr.kt) is a port of android/tools/ocr_reference.py. Here, on the
desktop, the reference must give exactly Pillow's pixels and, run through the model, exactly what
ddddocr reads (the same samples CaptchaOcrTest checks on the phone)."""

import io
import json
import os
import random
import sys
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "android", "tools"))

try:
    import numpy as np
    import onnxruntime
    from PIL import Image, ImageDraw

    import ocr_reference as ref
    HAVE = True
except ImportError:          # pragma: no cover - the desktop venv has them
    HAVE = False

SAMPLES = os.path.join(ROOT, "android", "app", "src", "androidTest", "assets", "ocr-samples")
CHARSET = os.path.join(ROOT, "android", "app", "src", "main", "assets", "ocr", "charset.json")


def _pixels(img):
    rgba = img.convert("RGBA")
    w, h = rgba.size
    return [[rgba.getpixel((x, y)) for x in range(w)] for y in range(h)]


def _random_image(mode, w, h, seed):
    rnd = random.Random(seed)
    img = Image.new("RGB", (w, h), tuple(rnd.randrange(256) for _ in range(3)))
    d = ImageDraw.Draw(img)
    for _ in range(25):
        d.line((rnd.randrange(w), rnd.randrange(h), rnd.randrange(w), rnd.randrange(h)),
               fill=tuple(rnd.randrange(256) for _ in range(3)), width=rnd.randint(1, 3))
    if mode == "RGBA":
        img = img.convert("RGBA")
        px = img.load()
        for y in range(h):
            for x in range(w):
                r, g, b, _ = px[x, y]
                px[x, y] = (r, g, b, rnd.choice([255, 200, 0, 128]))
    elif mode == "P":
        img = img.convert("P", palette=Image.ADAPTIVE, colors=16)
    elif mode == "L":
        img = img.convert("L")
    return img


@unittest.skipUnless(HAVE, "needs numpy, onnxruntime and Pillow")
class ReferenceMatchesPillow(unittest.TestCase):
    def test_resize_and_grayscale_are_pillows(self):
        sizes = [(100, 40), (80, 30), (160, 64), (120, 70), (90, 25), (200, 100)]
        for seed in range(12):
            for mode in ("RGB", "L", "P", "RGBA"):
                w, h = sizes[(seed + len(mode)) % len(sizes)]
                img = _random_image(mode, w, h, seed)
                expect = img.resize((int(w * (64 / h)), 64), Image.LANCZOS).convert("L")
                got = ref.preprocess(_pixels(img), palette=img.mode == "P", has_alpha=img.mode == "RGBA")
                self.assertEqual([v for row in got for v in row], list(expect.tobytes()), (mode, w, h, seed))


@unittest.skipUnless(HAVE, "needs numpy, onnxruntime and Pillow")
class ReferenceMatchesDdddocr(unittest.TestCase):
    def test_samples_read_like_ddddocr(self):
        import ddddocr

        with open(CHARSET, encoding="utf-8") as f:
            charset = json.load(f)["charset"]
        session = onnxruntime.InferenceSession(
            os.path.join(os.path.dirname(ddddocr.__file__), "common_old.onnx"), providers=["CPUExecutionProvider"])
        with open(os.path.join(SAMPLES, "expected.json"), encoding="utf-8") as f:
            expected = json.load(f)
        self.assertGreaterEqual(len(expected), 10)
        for name, text in expected.items():
            with open(os.path.join(SAMPLES, name), "rb") as f:
                img = Image.open(io.BytesIO(f.read()))
                img.load()
            gray = ref.preprocess(_pixels(img), palette=img.mode == "P", has_alpha=img.mode == "RGBA")
            tensor = (np.array(gray, dtype=np.float32) / 255.0)[None, None, :, :]
            out = session.run(None, {session.get_inputs()[0].name: tensor})[0]
            seq = out[:, 0, :] if out.shape[1] == 1 else out[0]
            self.assertEqual(ref.ctc_decode([int(i) for i in seq.argmax(axis=1)], charset), text, name)

    def test_charset_belongs_to_the_installed_model(self):
        import hashlib

        import ddddocr

        with open(CHARSET, encoding="utf-8") as f:
            meta = json.load(f)
        with open(os.path.join(os.path.dirname(ddddocr.__file__), "common_old.onnx"), "rb") as f:
            self.assertEqual(hashlib.sha256(f.read()).hexdigest(), meta["model_sha256"],
                             "ddddocr changed: run android/tools/export_ocr_assets.py and make_ocr_samples.py")


if __name__ == "__main__":
    unittest.main()
