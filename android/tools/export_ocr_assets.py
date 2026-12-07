"""Write the captcha OCR charset for the phone (android/app/src/main/assets/ocr/charset.json).

The phone runs the same model as the desktop's ddddocr (common_old.onnx, copied from the
installed ddddocr package by the Gradle task syncSharedAssets) and needs the model's character
table. Run this again only when ddddocr is upgraded:

    .venv\\Scripts\\python android\\tools\\export_ocr_assets.py
"""

from __future__ import annotations

import hashlib
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "android", "app", "src", "main", "assets", "ocr", "charset.json")


def charset() -> list[str]:
    from ddddocr.models.charset_manager import CharsetManager

    manager = CharsetManager()
    manager.load_default_charset(old=True)
    return list(manager.get_charset())


def model_path() -> str:
    import ddddocr

    return os.path.join(os.path.dirname(ddddocr.__file__), "common_old.onnx")


def main() -> int:
    chars = charset()
    with open(model_path(), "rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8", newline="\n") as f:
        json.dump({"model_sha256": digest, "charset": chars}, f, ensure_ascii=False, separators=(",", ":"))
        f.write("\n")
    print(f"{len(chars)} characters -> {OUT}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
