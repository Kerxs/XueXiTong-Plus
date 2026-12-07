"""Screenshots of the real desktop interface for the promo video, the website and the README.

Runs gui.py's start-up in this process, fully isolated from the user's own copy:
  * APPDATA -> a temporary folder (config.ini with a made-up account)
  * QSettings organisation XxtplusPromo (registry key removed at the end)
  * USERNAME -> xxtplus-promo (own single-instance server name)
  * statistics and hot updates off
  * CHAOXING_DESKTOP_FAKE_WORKER -> promo/fake_run_worker.py (no network, no account)
The video preview plays made-up lectures (promo/lecture.py) from a local file server; only in
this process is 127.0.0.1 added to the preview proxy's allowed hosts.

The window is real but placed outside every screen and captured with PrintWindow
(PW_RENDERFULLCONTENT), which includes the WebView2 video.

Usage: .venv/Scripts/python promo/capture.py [light|dark ...]
"""
from __future__ import annotations

import ctypes
import functools
import http.server
import os
import shutil
import sys
import tempfile
import threading
from ctypes import wintypes
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SHOTS = HERE / "shots"
ORG = "XxtplusPromo"
THEMES = [a for a in sys.argv[1:] if a in ("light", "dark")] or ["light", "dark"]

TMP = Path(tempfile.mkdtemp(prefix="xxtplus-promo-"))
os.environ.update({
    "APPDATA": str(TMP),
    "CHAOXING_DESKTOP_SETTINGS_ORG": ORG,
    "USERNAME": "xxtplus-promo",
    "XXTPLUS_TELEMETRY_URL": "off",
    "XXTPLUS_HOTFIX": "off",
    "XXTPLUS_UPDATE_CHECK": "0",
    "CHAOXING_DESKTOP_FAKE_WORKER": str(HERE / "fake_run_worker.py"),
})
sys.path.insert(0, str(ROOT))
os.chdir(ROOT)


def lecture_server() -> str:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(SHOTS / "lecture"))
    handler.log_message = lambda *a: None
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_address[1]}"


def write_config() -> None:
    data = TMP / "ChaoxingDesktop"
    data.mkdir(parents=True, exist_ok=True)
    from core import secret

    cfg = secret.read_config(ROOT / "config_template.ini")
    cfg.set("common", "username", "13800000000")
    cfg.set("common", "password", "promo-demo-only")
    cfg.set("common", "course_list", "")
    cfg.set("tiku", "provider", "AI")
    cfg.set("tiku", "endpoint", "https://api.deepseek.com/v1")
    cfg.set("tiku", "key", "sk-promo-demo-only")
    cfg.set("tiku", "model", "deepseek-chat")
    secret.write_config(cfg, data / "config.ini")


# ---------- capture ----------
user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32



def print_window(hwnd: int, path: Path) -> None:
    from PIL import Image

    rect = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    w, h = rect.right - rect.left, rect.bottom - rect.top
    hdc = user32.GetWindowDC(hwnd)
    mem = gdi32.CreateCompatibleDC(hdc)
    bmp = gdi32.CreateCompatibleBitmap(hdc, w, h)
    gdi32.SelectObject(mem, bmp)
    user32.PrintWindow(hwnd, mem, 2)  # PW_RENDERFULLCONTENT

    class BITMAPINFOHEADER(ctypes.Structure):
        _fields_ = [("biSize", wintypes.DWORD), ("biWidth", wintypes.LONG), ("biHeight", wintypes.LONG),
                    ("biPlanes", wintypes.WORD), ("biBitCount", wintypes.WORD), ("biCompression", wintypes.DWORD),
                    ("biSizeImage", wintypes.DWORD), ("biXPelsPerMeter", wintypes.LONG),
                    ("biYPelsPerMeter", wintypes.LONG), ("biClrUsed", wintypes.DWORD),
                    ("biClrImportant", wintypes.DWORD)]

    info = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
    buf = ctypes.create_string_buffer(w * h * 4)
    gdi32.GetDIBits(mem, bmp, 0, h, buf, ctypes.byref(info), 0)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(mem)
    user32.ReleaseDC(hwnd, hdc)
    img = Image.frombuffer("RGBA", (w, h), buf, "raw", "BGRA", 0, 1).convert("RGB")
    path.parent.mkdir(parents=True, exist_ok=True)
    img.save(path)
    print("saved", path.relative_to(HERE), img.size, flush=True)


def main() -> None:
    write_config()
    os.environ["PROMO_LECTURE_URL"] = lecture_server()

    from PySide6.QtCore import QObject, QPoint, QSettings, QTimer
    from PySide6.QtGui import QGuiApplication

    import gui
    from ui import startup as startup_mod
    from ui.controller import DISCLAIMER_VERSION, ONBOARDING_VERSION

    QGuiApplication.setOrganizationName(ORG)
    QGuiApplication.setApplicationName(startup_mod.APP_NAME)
    s = QSettings(ORG, startup_mod.APP_NAME)
    s.clear()
    for k, v in {"onboarding/done": True, "onboarding/version": ONBOARDING_VERSION,
                 "onboarding/disclaimerVersion": DISCLAIMER_VERSION, "telemetry/asked": True,
                 "ui/theme": THEMES[0], "ui/previewMode": "single", "ui/splash": False,
                 "ui/closeAction": "quit", "ui/trayHintShown": True,
                 "window/width": 1440, "window/height": 1000, "window/maximized": False}.items():
        s.setValue(k, v)
    s.sync()

    original_start = startup_mod.StartupLoader.start

    def start(loader) -> None:
        original_start(loader)
        loader._promo_driver = Driver(loader)
        QTimer.singleShot(500, loader._promo_driver.wait_ready)

    startup_mod.StartupLoader.start = start

    class Driver:
        def __init__(self, loader) -> None:
            self.loader = loader
            self.steps: list = []

        def wait_ready(self) -> None:
            w = self.loader.main_window
            if w is None or not w.property("visible"):
                QTimer.singleShot(300, self.wait_ready)
                return
            self.win = w
            self.ctl = self.loader.controller
            self.ctl._video_proxy.allowed_hosts = tuple(self.ctl._video_proxy.allowed_hosts) + ("127.0.0.1",)
            # outside every screen: real rendering (WebView2 needs it), nothing on the user's desktop
            right = max(sc.geometry().right() for sc in QGuiApplication.screens())
            w.setPosition(QPoint(right + 400, 0))
            self.plan()
            self.next()

        def settings_page(self):
            for obj in self.win.findChildren(QObject):
                mo = obj.metaObject()
                if mo.indexOfProperty("section") >= 0 and mo.indexOfProperty("menu") >= 0:
                    return obj
            raise RuntimeError("settings page not found")

        def shot(self, name: str):
            return lambda: print_window(int(self.win.winId()), SHOTS / f"{name}.png")

        def plan(self) -> None:
            add = self.steps.append
            for i, theme in enumerate(THEMES):
                add((0, lambda t=theme: self.ctl.setProperty("themeMode", t)))
                add((0, lambda: self.win.setProperty("page", 1)))
                for sec in ("account", "auto", "tiku", "data"):
                    add((900, lambda s_=sec: self.settings_page().setProperty("section", s_)))
                    add((1100, self.shot(f"desktop-{theme}-settings-{sec}")))
                add((0, lambda: self.win.setProperty("page", 0)))
                if i == 0:
                    add((1200, self.ctl.startRun))
                    add((9000, lambda: None))
                else:
                    add((1500, lambda: None))
                add((0, lambda: self.ctl.setProperty("previewMode", "single")))
                add((2500, self.shot(f"desktop-{theme}-run")))
            add((0, self.ctl.stopRun))
            add((1500, self.finish))

        def next(self) -> None:
            if not self.steps:
                return
            delay, fn = self.steps.pop(0)
            QTimer.singleShot(delay, lambda: (self.run(fn), self.next()))

        def run(self, fn) -> None:
            try:
                fn()
            except Exception as exc:  # noqa: BLE001 - keep going, report it
                print("step failed:", type(exc).__name__, exc, flush=True)

        def finish(self) -> None:
            self.ctl.shutdown()
            QGuiApplication.quit()

    try:
        gui.main()
    except SystemExit:
        pass
    finally:
        QSettings(ORG, startup_mod.APP_NAME).clear()
        shutil.rmtree(TMP, ignore_errors=True)


if __name__ == "__main__":
    main()
