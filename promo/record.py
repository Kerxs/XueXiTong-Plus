"""Screen recordings of the real desktop interface for the promo videos.

  python record.py demo       running panel: click 开始运行, tasks, quiz, network drop, settings, dark theme
  python record.py tutorial   first start: welcome & disclaimer, account, answer source, start
  python record.py probe      dumps the visible texts and their rectangles (for writing scripts)

Output: shots/rec/<name>.mp4 (constant 30 fps, window pixels) and shots/rec/<name>.json
(per-frame cursor position, clicks, key presses and named marks with element rectangles,
all in video pixels) for the editor.

Isolation is the same as capture.py: temporary APPDATA, own QSettings organisation (removed at
the end), own single-instance name, statistics / hot updates / update check off, and the fake
task process (promo/fake_run_worker.py, PROMO_PACED=1). The window sits outside every screen
and is grabbed with PrintWindow. Input is synthesised Qt mouse events sent to that window only;
the window is never activated, so the user's keyboard focus is untouched. Model lists and the
"测试一下" call are stubbed in-process: nothing goes to an AI provider.
"""
from __future__ import annotations

import ctypes
import functools
import http.server
import json
import os
import queue
import random
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from ctypes import wintypes
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SHOTS = HERE / "shots"
REC = SHOTS / "rec"
ORG = "XxtplusPromo"
FPS = 30
MODE = sys.argv[1] if len(sys.argv) > 1 else "demo"
THEME = sys.argv[2] if len(sys.argv) > 2 else "light"

TMP = Path(tempfile.mkdtemp(prefix="xxtplus-rec-"))
os.environ.update({
    "APPDATA": str(TMP),
    "CHAOXING_DESKTOP_SETTINGS_ORG": ORG,
    "USERNAME": "xxtplus-promo",
    "XXTPLUS_TELEMETRY_URL": "off",
    "XXTPLUS_HOTFIX": "off",
    "XXTPLUS_UPDATE_CHECK": "0",
    "CHAOXING_DESKTOP_FAKE_WORKER": str(HERE / "fake_run_worker.py"),
    "PROMO_PACED": "1",
})
if MODE in ("tutorial", "probe-guide"):
    os.environ["CHAOXING_DESKTOP_ONBOARDING"] = "1"
sys.path.insert(0, str(ROOT))
os.chdir(ROOT)


def ffmpeg() -> str:
    tools = HERE / ".tools" / "ffmpeg-env" / "Lib" / "site-packages" / "imageio_ffmpeg" / "binaries"
    return str(next(tools.glob("ffmpeg-*.exe")))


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
    cfg.set("common", "course_list", "")
    if MODE not in ("tutorial", "probe-guide"):
        cfg.set("common", "username", "13800000000")
        cfg.set("common", "password", "promo-demo-only")
        cfg.set("tiku", "provider", "AI")
        cfg.set("tiku", "endpoint", "https://api.deepseek.com/v1")
        cfg.set("tiku", "key", "sk-promo-demo-only")
        cfg.set("tiku", "model", "deepseek-chat")
    secret.write_config(cfg, data / "config.ini")


def stub_network() -> None:
    """The answer-source page asks the provider for its model list and can send a test question.
    For the recording both answer from here."""
    from ui import cloudmodels

    def list_models(endpoint, key, proxy="", timeout=15):
        time.sleep(0.7)
        return ["deepseek-chat", "deepseek-reasoner"]

    def test_chat(endpoint, key, model, proxy="", timeout=30):
        time.sleep(1.1)
        return ""

    cloudmodels.list_models = list_models
    cloudmodels.test_chat = test_chat


# ---------- window grabbing ----------
user32 = ctypes.windll.user32
gdi32 = ctypes.windll.gdi32


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", wintypes.DWORD), ("biWidth", wintypes.LONG), ("biHeight", wintypes.LONG),
                ("biPlanes", wintypes.WORD), ("biBitCount", wintypes.WORD), ("biCompression", wintypes.DWORD),
                ("biSizeImage", wintypes.DWORD), ("biXPelsPerMeter", wintypes.LONG),
                ("biYPelsPerMeter", wintypes.LONG), ("biClrUsed", wintypes.DWORD),
                ("biClrImportant", wintypes.DWORD)]


class Grabber:
    def __init__(self, hwnd: int) -> None:
        rect = wintypes.RECT()
        user32.GetWindowRect(hwnd, ctypes.byref(rect))
        self.hwnd = hwnd
        self.w, self.h = rect.right - rect.left, rect.bottom - rect.top
        self.hdc = user32.GetWindowDC(hwnd)
        self.mem = gdi32.CreateCompatibleDC(self.hdc)
        self.bmp = gdi32.CreateCompatibleBitmap(self.hdc, self.w, self.h)
        gdi32.SelectObject(self.mem, self.bmp)
        self.info = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), self.w, -self.h, 1, 32, 0, 0, 0, 0, 0, 0)

    def grab(self) -> bytes:
        user32.PrintWindow(self.hwnd, self.mem, 2)  # PW_RENDERFULLCONTENT
        buf = ctypes.create_string_buffer(self.w * self.h * 4)
        gdi32.GetDIBits(self.mem, self.bmp, 0, self.h, buf, ctypes.byref(self.info), 0)
        return buf.raw

    def close(self) -> None:
        gdi32.DeleteObject(self.bmp)
        gdi32.DeleteDC(self.mem)
        user32.ReleaseDC(self.hwnd, self.hdc)


class Recorder:
    """Grabs on a timer; a writer thread turns the grabs into constant-rate video (a late grab is
    repeated, so time in the file is wall-clock time)."""

    def __init__(self, hwnd: int, name: str, scale: float) -> None:
        self.g = Grabber(hwnd)
        self.scale = scale
        REC.mkdir(parents=True, exist_ok=True)
        self.path = REC / f"{name}.mp4"
        self.proc = subprocess.Popen(
            [ffmpeg(), "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "bgra",
             "-s", f"{self.g.w}x{self.g.h}", "-r", str(FPS), "-i", "-",
             "-c:v", "libx264", "-preset", "veryfast", "-crf", "10", "-pix_fmt", "yuv420p", str(self.path)],
            stdin=subprocess.PIPE)
        self.q: queue.Queue = queue.Queue(maxsize=8)
        self.frames: list = []            # per written frame: [x, y, pressed]
        self.events: list = []            # {"f": frame, "kind": ..., ...}
        self.t0 = 0.0
        self.written = 0
        self.grab_ms: list = []
        self.cursor = (0.0, 0.0, 0)
        self.thread = threading.Thread(target=self._write, daemon=True)
        self.thread.start()

    def start(self) -> None:
        self.t0 = time.perf_counter()

    def now_frame(self) -> int:
        return int((time.perf_counter() - self.t0) * FPS + 0.5)

    def tick(self) -> None:
        a = time.perf_counter()
        data = self.g.grab()
        self.grab_ms.append((time.perf_counter() - a) * 1000)
        self.q.put((self.now_frame(), data, self.cursor))

    def event(self, kind: str, **kw) -> None:
        self.events.append({"f": self.now_frame(), "kind": kind, **kw})

    def _write(self) -> None:
        while True:
            item = self.q.get()
            if item is None:
                break
            idx, data, cur = item
            x, y, p = cur
            while self.written <= idx:
                self.proc.stdin.write(data)
                self.frames.append([round(x * self.scale, 1), round(y * self.scale, 1), p])
                self.written += 1

    def stop(self, extra: dict) -> None:
        self.q.put(None)
        self.thread.join()
        self.proc.stdin.close()
        self.proc.wait()
        self.g.close()
        meta = {"fps": FPS, "size": [self.g.w, self.g.h], "scale": self.scale, "frames": self.frames,
                "events": self.events, **extra}
        self.path.with_suffix(".json").write_text(json.dumps(meta, ensure_ascii=False), encoding="utf-8")
        ms = sorted(self.grab_ms)
        print(f"recorded {self.path.name}: {self.written} frames ({self.written / FPS:.1f} s), "
              f"grab median {ms[len(ms) // 2]:.0f} ms, p95 {ms[int(len(ms) * 0.95)]:.0f} ms", flush=True)


def main() -> None:
    write_config()
    stub_network()
    os.environ["PROMO_LECTURE_URL"] = lecture_server()

    from PySide6.QtCore import QEvent, QObject, QPoint, QPointF, QSettings, Qt, QTimer
    from PySide6.QtGui import QGuiApplication, QKeyEvent, QMouseEvent, QWheelEvent
    from PySide6.QtQuick import QQuickItem

    import gui
    from ui import startup as startup_mod
    from ui.controller import DISCLAIMER_VERSION, ONBOARDING_VERSION

    QGuiApplication.setOrganizationName(ORG)
    QGuiApplication.setApplicationName(startup_mod.APP_NAME)
    s = QSettings(ORG, startup_mod.APP_NAME)
    s.clear()
    prefs = {"telemetry/asked": True, "ui/theme": THEME, "ui/previewMode": "single", "ui/splash": False,
             "ui/closeAction": "quit", "ui/trayHintShown": True,
             "window/width": 1440, "window/height": 900, "window/maximized": False}
    if MODE not in ("tutorial", "probe-guide"):
        prefs.update({"onboarding/done": True, "onboarding/version": ONBOARDING_VERSION,
                      "onboarding/disclaimerVersion": DISCLAIMER_VERSION})
    for k, v in prefs.items():
        s.setValue(k, v)
    s.sync()

    def reveal(loader) -> None:
        window = loader.main_window
        if window is None:
            return
        right = max(sc.geometry().right() for sc in QGuiApplication.screens())
        window.setPosition(QPoint(right + 400, 0))
        window.setProperty("visible", True)
        loader._log_startup()

    startup_mod.StartupLoader._reveal = reveal
    original_start = startup_mod.StartupLoader.start

    def start(loader) -> None:
        original_start(loader)
        loader._promo_driver = Driver(loader)
        QTimer.singleShot(500, loader._promo_driver.wait_ready)

    startup_mod.StartupLoader.start = start

    class Driver:
        def __init__(self, loader) -> None:
            self.loader = loader
            self.cur = QPointF(1180, 760)
            self.buttons = Qt.NoButton
            self.rec: Recorder | None = None
            self.timer = None

        # ----- set-up -----
        def wait_ready(self) -> None:
            w = self.loader.main_window
            if w is None or not w.property("visible"):
                QTimer.singleShot(300, self.wait_ready)
                return
            self.win = w
            self.ctl = self.loader.controller
            self.ctl._video_proxy.allowed_hosts = tuple(self.ctl._video_proxy.allowed_hosts) + ("127.0.0.1",)
            right = max(sc.geometry().right() for sc in QGuiApplication.screens())
            w.setPosition(QPoint(right + 400, 0))
            QTimer.singleShot(1500, self.begin)

        def begin(self) -> None:
            script = {"demo": self.demo, "tutorial": self.tutorial, "probe": self.probe,
                      "probe-guide": self.probe}[MODE]()
            if not MODE.startswith("probe"):
                self.rec = Recorder(int(self.win.winId()), MODE + ("" if THEME == "light" else "-" + THEME),
                                    self.win.devicePixelRatio())
                self.rec.cursor = (self.cur.x(), self.cur.y(), 0)
                self.rec.start()
                self.timer = QTimer()
                self.timer.setTimerType(Qt.PreciseTimer)
                self.timer.timeout.connect(self.rec.tick)
                self.timer.start(int(1000 / FPS))
            self.run(script)

        def run(self, gen) -> None:
            def step() -> None:
                try:
                    delay = next(gen)
                except StopIteration:
                    return
                except Exception as exc:  # noqa: BLE001 - report and end cleanly
                    import traceback
                    traceback.print_exc()
                    print("script failed:", exc, flush=True)
                    self.finish()
                    return
                QTimer.singleShot(max(0, int(delay * 1000)), step)
            step()

        def finish(self) -> None:
            if self.timer:
                self.timer.stop()
            if self.rec:
                self.rec.stop({"theme": THEME})
                self.rec = None
            try:
                self.ctl.stopRun()
            except Exception:  # noqa: BLE001
                pass
            QTimer.singleShot(800, lambda: (self.ctl.shutdown(), QGuiApplication.quit()))

        # ----- finding things -----
        def top(self):
            it = self.win.contentItem()
            while it.parentItem() is not None:
                it = it.parentItem()
            return it                     # includes the overlay (dialogs, popups)

        def walk(self, root=None):
            stack = [root or self.top()]
            while stack:
                it = stack.pop()
                yield it
                stack.extend(reversed(it.childItems()))

        def rect(self, it) -> tuple:
            tl = it.mapToScene(QPointF(0, 0))
            return (tl.x(), tl.y(), it.width(), it.height())

        def shown(self, it) -> bool:
            if not it.isVisible() or it.width() <= 0 or it.height() <= 0:
                return False
            x, y, w, h = self.rect(it)
            if x + w <= 0 or y + h <= 0 or x >= self.win.width() or y >= self.win.height():
                return False
            p = it
            while p is not None:
                if p.opacity() < 0.05:
                    return False
                p = p.parentItem()
            return True

        def find(self, text: str = "", placeholder: str = "", name: str = "", where=None, index: int = 0,
                 root=None):
            hits = []
            for it in self.walk(root):
                if name and it.objectName() != name:
                    continue
                if text and str(it.property("text") or "") != text:
                    continue
                if placeholder and str(it.property("placeholderText") or "") != placeholder:
                    continue
                if not self.shown(it):
                    continue
                r = self.rect(it)
                if where and not where(r):
                    continue
                hits.append(it)
            if len(hits) <= index:
                raise RuntimeError(f"not found: text={text!r} placeholder={placeholder!r} name={name!r}")
            return hits[index]

        def center(self, it) -> QPointF:
            x, y, w, h = self.rect(it)
            return QPointF(x + w / 2, y + h / 2)

        def mark(self, label: str, it=None, rect=None) -> None:
            if self.rec is None:
                return
            r = self.rect(it) if it is not None else rect
            sc = self.rec.scale
            self.rec.event("mark", name=label, rect=[round(v * sc, 1) for v in r] if r else None)

        # ----- input -----
        def send(self, kind, buttons, button=Qt.NoButton) -> None:
            ev = QMouseEvent(kind, self.cur, self.win.mapToGlobal(self.cur), button, buttons, Qt.NoModifier)
            ev.setTimestamp(int(time.monotonic() * 1000))
            QGuiApplication.sendEvent(self.win, ev)

        def set_cursor(self, p: QPointF) -> None:
            self.cur = QPointF(p)
            if self.rec:
                self.rec.cursor = (p.x(), p.y(), 1 if self.buttons != Qt.NoButton else 0)
            self.send(QEvent.MouseMove, self.buttons)

        def move(self, target, dur: float = 0.8):
            if isinstance(target, QQuickItem):
                target = self.center(target)
            a, b = QPointF(self.cur), QPointF(target)
            # a slight arc, like a hand
            mx, my = (a.x() + b.x()) / 2, (a.y() + b.y()) / 2
            nx, ny = -(b.y() - a.y()) * 0.08, (b.x() - a.x()) * 0.08
            t0 = time.perf_counter()
            while True:
                u = min(1.0, (time.perf_counter() - t0) / dur)
                e = u * u * (3 - 2 * u)
                e = 1 - (1 - e) ** 1.6
                x = (1 - e) ** 2 * a.x() + 2 * (1 - e) * e * (mx + nx) + e * e * b.x()
                y = (1 - e) ** 2 * a.y() + 2 * (1 - e) * e * (my + ny) + e * e * b.y()
                self.set_cursor(QPointF(x, y))
                if u >= 1.0:
                    break
                yield 1 / 60

        def click(self, label: str = "", it=None):
            if label and self.rec:
                self.mark(label, it)
            self.buttons = Qt.LeftButton
            self.set_cursor(self.cur)
            if self.rec:
                self.rec.event("click", x=round(self.cur.x() * self.rec.scale, 1), y=round(self.cur.y() * self.rec.scale, 1))
            self.send(QEvent.MouseButtonPress, Qt.LeftButton, Qt.LeftButton)
            yield 0.09
            self.buttons = Qt.NoButton
            self.send(QEvent.MouseButtonRelease, Qt.NoButton, Qt.LeftButton)
            self.set_cursor(self.cur)

        def wheel(self, notches: int, gap: float = 0.06):
            """Scroll under the cursor, one wheel notch at a time (negative = down)."""
            from PySide6.QtCore import QPoint as _P
            step = -120 if notches < 0 else 120
            for _ in range(abs(notches)):
                ev = QWheelEvent(self.cur, self.win.mapToGlobal(self.cur), _P(0, 0), _P(0, step), Qt.NoButton,
                                 Qt.NoModifier, Qt.NoScrollPhase, False)
                QGuiApplication.sendEvent(self.win, ev)
                yield gap

        def scroll_to(self, it, target: float = 520, dur: float = 0.7):
            """Smoothly scroll the Flickable that holds it so its centre lands near target (window y)."""
            fl = it.parentItem()
            while fl is not None and fl.property("contentHeight") is None:
                fl = fl.parentItem()
            if fl is None:
                raise RuntimeError("no scroll area around the item")
            y0 = float(fl.property("contentY"))
            room = max(0.0, float(fl.property("contentHeight")) - fl.height())
            y1 = min(room, max(0.0, y0 + self.center(it).y() - target))
            t0 = time.perf_counter()
            while True:
                u = min(1.0, (time.perf_counter() - t0) / dur)
                e = 1 - (1 - u) ** 3
                fl.setProperty("contentY", y0 + (y1 - y0) * e)
                if u >= 1.0:
                    break
                yield 1 / 60

        def press(self, it, label: str = "", dur: float = 0.8, settle: float = 0.18):
            yield from self.move(it, dur)
            yield settle
            yield from self.click(label, it)

        def key(self, text: str) -> None:
            for kind in (QEvent.KeyPress, QEvent.KeyRelease):
                QGuiApplication.sendEvent(self.win, QKeyEvent(kind, 0, Qt.NoModifier, text))

        def type(self, it, text: str, cps: float = 13.0):
            """Real key events to the focused field (so onTextEdited runs, like a person typing)."""
            for ch in text:
                self.key(ch)
                if self.rec:
                    self.rec.event("key")
                yield random.uniform(0.6, 1.4) / cps
            if text and not str(it.property("text") or "").endswith(text[-1:]) and str(it.property("placeholderText")) != "密码":
                print("typing did not reach the field:", repr(it.property("text"))[:60], flush=True)

        # ----- scripts -----
        def snap_text(self, root=None) -> list:
            return [str(it.property("text") or "") for it in self.walk(root)
                    if it.property("placeholderText") is not None and self.shown(it)]

        def snap(self, tag: str, root=None) -> None:
            """Debug aid: the visible texts (json) and a picture of the window."""
            from PIL import Image
            g = Grabber(int(self.win.winId()))
            REC.mkdir(parents=True, exist_ok=True)
            Image.frombuffer("RGBA", (g.w, g.h), g.grab(), "raw", "BGRA", 0, 1).convert("RGB").save(REC / f"snap-{tag}.png")
            g.close()
            out = []
            for it in self.walk(root):
                t, ph = it.property("text"), it.property("placeholderText")
                if (t or ph or it.objectName()) and self.shown(it):
                    out.append({"text": str(t or "")[:80], "ph": str(ph or ""), "name": it.objectName(),
                                "rect": [round(v) for v in self.rect(it)]})
            (REC / f"snap-{tag}.json").write_text(json.dumps(out, ensure_ascii=False, indent=1), encoding="utf-8")

        def probe(self):
            yield 0.5
            from PIL import Image
            g = Grabber(int(self.win.winId()))
            REC.mkdir(parents=True, exist_ok=True)
            Image.frombuffer("RGBA", (g.w, g.h), g.grab(), "raw", "BGRA", 0, 1).convert("RGB").save(REC / "probe.png")
            g.close()
            out = []
            for it in self.walk():
                t = it.property("text")
                ph = it.property("placeholderText")
                if (t or ph or it.objectName()) and self.shown(it):
                    out.append({"text": str(t or "")[:60], "ph": str(ph or ""), "name": it.objectName(),
                                "type": type(it).__name__, "rect": [round(v) for v in self.rect(it)]})
            (REC / "probe.json").parent.mkdir(parents=True, exist_ok=True)
            (REC / "probe.json").write_text(json.dumps(out, ensure_ascii=False, indent=1), encoding="utf-8")
            print("probe:", len(out), "items", flush=True)
            self.finish()

        def demo(self):
            left_nav = lambda r: r[0] < 240
            yield 1.0
            self.mark("idle")
            yield 1.2
            yield from self.press(self.find(text="开始运行"), "start", dur=1.0)
            yield 1.4
            # watch: tasks, the quiz panel, the log
            yield from self.move(QPointF(1060, 520), 1.6)
            yield 9.0
            yield from self.move(QPointF(980, 700), 1.4)
            yield 6.0
            yield from self.move(QPointF(420, 760), 1.4)
            yield 9.5
            # settings -> appearance -> dark
            yield from self.press(self.find(text="设置", where=left_nav), "nav-settings", dur=1.0)
            yield 1.4
            yield from self.press(self.find(text="外观与动画"), "look", dur=0.9)
            yield 1.2
            yield from self.press(self.find(text="深色"), "dark", dur=0.9)
            yield 1.8
            yield from self.press(self.find(text="运行面板", where=left_nav), "nav-run", dur=1.0)
            yield 5.0
            self.mark("end")
            self.finish()

        def tutorial(self):
            guide = self.find(name="guide")
            g = lambda **kw: self.find(root=guide, **kw)
            yield 1.5
            self.mark("welcome")
            yield 2.5
            # 1 欢迎与声明: write the disclaimer (the first words typed, then the rest at once)
            box = g(name="agreeInput")
            yield from self.press(box, "disclaimer-input", dur=1.0)
            full = ""
            for it in self.walk(guide):
                t = str(it.property("text") or "")
                if t.startswith("1. ") and len(t) > 200 and self.shown(it):
                    full = t
                    break
            yield from self.type(box, full[:26], cps=14)
            self.mark("disclaimer-skip")
            self.key(full[26:])
            yield 1.6
            yield from self.press(g(name="nextButton"), "next-1", dur=0.9)
            yield 1.4
            self.snap("account", guide)
            # 2 账号
            user = g(placeholder="手机号或学习通账号")
            yield from self.press(user, "account-user", dur=1.0)
            yield from self.type(user, "13800000000", cps=11)
            yield 0.4
            pw = g(placeholder="密码")
            yield from self.press(pw, "account-password", dur=0.7)
            yield from self.type(pw, "promo-demo-8", cps=12)
            yield 1.0
            yield from self.press(g(name="nextButton"), "next-2", dur=0.9)
            yield 1.4
            # 3 答题来源: AI
            yield from self.press(g(text="AI 大模型"), "answer-ai", dur=1.0)
            yield 1.0
            yield from self.press(g(text="更换"), "provider", dur=0.9)
            yield 1.3
            yield from self.press(self.find(text="DeepSeek"), "deepseek", dur=0.9)
            yield 1.0
            key = g(placeholder="未填写")
            yield from self.press(key, "api-key", dur=0.9)
            yield from self.type(key, "sk-7f3a9c2e5b8d41f6a0c4e9b2d7f1a3c8", cps=16)
            yield 2.4
            # the model list came back: scroll down, pick one, test it
            yield from self.move(QPointF(820, 520), 0.8)
            chat = g(text="deepseek-chat")
            yield from self.scroll_to(chat, target=470)
            yield 0.5
            yield from self.press(chat, "model", dur=0.8)
            yield 0.3
            if not self.ctl.property("cloudModel") and "deepseek-chat" not in str(self.snap_text(guide)):
                print("model click did not land; using the same call", flush=True)
                self.ctl.useCloudModel("deepseek-chat")
            yield 0.6
            test = g(text="测试一下")
            yield from self.scroll_to(test, target=560)
            yield 0.5
            yield from self.press(test, "test", dur=0.8)
            yield 2.4
            yield from self.press(g(name="nextButton"), "next-3", dur=1.0)
            yield 1.6
            self.snap("finish", guide)
            # 4 开始使用
            yield from self.press(g(text="开始使用", where=lambda r: r[1] > 600), "finish", dur=1.0)
            yield 2.0
            yield from self.press(self.find(text="开始运行"), "start", dur=1.0)
            yield 16.0
            self.mark("end")
            self.finish()

    try:
        gui.main()
    except SystemExit:
        pass
    finally:
        QSettings(ORG, startup_mod.APP_NAME).clear()
        shutil.rmtree(TMP, ignore_errors=True)


if __name__ == "__main__":
    main()
