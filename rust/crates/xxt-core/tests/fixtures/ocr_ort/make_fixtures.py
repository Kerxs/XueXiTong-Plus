r"""Fixtures for xxt-core/tests/ocr_samples.rs: captcha images and ONNX Runtime's raw output for them.

For each PNG, ort.json records the text ddddocr reads and the SHA-256 of the model output (float32,
little endian) that ONNX Runtime computes; the Rust interpreter (src/onnx.rs) must give the same bits.
The images are ones where tract (used before 1.3.6's own interpreter) differed from ONNX Runtime.
Run again only when the model changes:

    .venv\Scripts\python -I rust\crates\xxt-core\tests\fixtures\ocr_ort\make_fixtures.py <model> <folder>
"""

import hashlib
import json
import os
import sys

import numpy as np
import onnxruntime as ort
from PIL import Image


def main() -> int:
    model, folder = sys.argv[1], sys.argv[2]
    s = ort.InferenceSession(model, providers=["CPUExecutionProvider"])
    out = {}
    for name in sorted(f for f in os.listdir(folder) if f.endswith(".png")):
        im = Image.open(os.path.join(folder, name))
        im = im.resize((int(im.size[0] * (64 / im.size[1])), 64), Image.LANCZOS).convert("L")
        x = (np.array(im, dtype=np.float32) / 255.0)[None, None]
        o = s.run(None, {"input1": x})[0].astype("<f4")
        best = o.reshape(-1, o.shape[-1]).argmax(axis=1)
        out[name] = {"sha256": hashlib.sha256(o.tobytes()).hexdigest(), "steps": int(best.size), "argmax_head": best[:8].tolist()}
    with open(os.path.join(folder, "ort.json"), "w", encoding="utf-8", newline="\n") as f:
        json.dump(out, f, indent=1)
        f.write("\n")
    print(len(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
