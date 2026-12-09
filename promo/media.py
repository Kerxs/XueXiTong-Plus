"""Pictures for the README (docs/media, PNG) and the website (site/media, WebP) from promo/shots.

Run after record.py shots (desktop), phone_record.py shots (phone) and edit.py demo web (poster).
"""
from __future__ import annotations

from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SHOTS = HERE / "shots"
DOCS = ROOT / "docs" / "media"
SITE = ROOT / "site" / "media"
NAV_BAR = 2274          # phone screenshots: everything below is the system navigation bar


def shot(name: str) -> Image.Image:
    return Image.open(SHOTS / name).convert("RGB")


def phone(name: str) -> Image.Image:
    im = shot(f"phone/{name}.png")
    return im.crop((0, 0, im.width, NAV_BAR))


def fit(im: Image.Image, width: int) -> Image.Image:
    return im.resize((width, round(im.height * width / im.width)), Image.LANCZOS) if im.width > width else im


def save_png(im: Image.Image, name: str, width: int) -> None:
    out = fit(im, width)
    out.save(DOCS / name, optimize=True)
    print("docs", name, out.size, f"{(DOCS / name).stat().st_size // 1024} KB")


def save_webp(im: Image.Image, name: str, width: int, quality: int = 86) -> None:
    out = fit(im, width)
    out.save(SITE / name, "WEBP", quality=quality, method=6)
    print("site", name, out.size, f"{(SITE / name).stat().st_size // 1024} KB")


def play_badge(im: Image.Image) -> Image.Image:
    """The video poster with a round play button, for the README link to the video."""
    im = im.copy().convert("RGBA")
    w, h = im.size
    r = h * 0.09
    layer = Image.new("RGBA", im.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    cx, cy = w / 2, h * 0.62
    d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(0, 0, 0, 150))
    d.polygon([(cx - r * 0.32, cy - r * 0.5), (cx - r * 0.32, cy + r * 0.5), (cx + r * 0.55, cy)],
              fill=(255, 255, 255, 240))
    return Image.alpha_composite(im, layer).convert("RGB")


def main() -> None:
    DOCS.mkdir(parents=True, exist_ok=True)
    SITE.mkdir(parents=True, exist_ok=True)
    run_light, run_dark = shot("desktop/light-run-work.png"), shot("desktop/dark-run-work.png")
    auto_light, auto_dark = shot("desktop/light-settings-auto.png"), shot("desktop/dark-settings-auto.png")
    poster = Image.open(HERE / "out" / "poster.png").convert("RGB")

    # README (same names as before where the picture shows the same thing)
    save_png(run_light, "dashboard-quiz-light.png", 1600)
    save_png(run_dark, "dashboard-quiz-dark.png", 1600)
    save_png(auto_light, "settings-menu.png", 1600)
    save_png(phone("light-tasks"), "phone-run.png", 540)
    save_png(phone("light-quiz"), "phone-quiz.png", 540)
    save_png(phone("light-settings"), "phone-settings.png", 540)
    save_png(play_badge(poster), "video-poster.png", 1280)

    # website
    save_webp(run_light, "run-light.webp", 1800)
    save_webp(run_dark, "run-dark.webp", 1800)
    panel = (985, 80, 2150, 1340)      # the right column (video / quiz) of the 2160x1350 window
    save_webp(run_dark.crop(panel), "panel-dark.webp", 1000)
    save_webp(run_light.crop(panel), "panel-light.webp", 1000)
    save_webp(auto_light, "settings-auto-light.webp", 1600)
    save_webp(auto_dark, "settings-auto-dark.webp", 1600)
    for name in ("light-tasks", "light-quiz", "light-data", "dark-quiz", "light-auto", "dark-auto"):
        save_webp(phone(name), f"phone-{name}.webp", 600)
    icon = Image.open(ROOT / "assets" / "learning_plus.png").convert("RGBA")
    icon.resize((256, 256), Image.LANCZOS).save(SITE / "icon.png", optimize=True)
    icon.resize((64, 64), Image.LANCZOS).save(SITE / "favicon.png", optimize=True)


if __name__ == "__main__":
    main()
