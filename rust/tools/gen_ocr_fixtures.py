"""Fixtures for the Rust OCR preprocessing: random PNGs in the four modes and Pillow's own
resize(LANCZOS) + convert("L") result (what ddddocr feeds the model)."""
import base64, io, json, os, random
from PIL import Image, ImageDraw

OUT = os.path.join(os.path.dirname(__file__), "..", "crates", "xxt-core", "tests", "fixtures", "ocr_pre.json")


def image(mode, w, h, seed):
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


cases = []
sizes = [(100, 40), (80, 30), (160, 64), (120, 70), (90, 25), (200, 100)]
for seed in range(8):
    for mode in ("RGB", "L", "P", "RGBA"):
        w, h = sizes[(seed + len(mode)) % len(sizes)]
        img = image(mode, w, h, seed)
        buf = io.BytesIO()
        img.save(buf, "PNG")
        img2 = Image.open(io.BytesIO(buf.getvalue()))
        expect = img2.resize((int(w * (64 / h)), 64), Image.LANCZOS).convert("L")
        cases.append({"mode": mode, "png": base64.b64encode(buf.getvalue()).decode(),
                      "w": expect.size[0], "gray": base64.b64encode(expect.tobytes()).decode()})
with open(OUT, "w", encoding="utf-8") as f:
    json.dump(cases, f)
print(len(cases), "cases")
