"""Screen recordings of the real 1.3.6 desktop app (Rust / Slint) for the promo videos.

  python record.py build              promo builds of the app and the installer (rust/target/promo)
  python record.py demo [dark]        running panel: 开始运行, tasks, quiz, network drop, settings, dark theme
  python record.py tutorial           first start: guide (4 steps), 识别课程, 开始运行
  python record.py setup              the installer: welcome, options, installing, done
  python record.py shots              screenshots for README / the site (shots/desktop-*.png)
  python record.py probe [guide]      prints the visible texts and rectangles (for writing scripts)

Output: shots/rec/<name>.mp4 (30 fps, window pixels) and shots/rec/<name>.json (per-frame cursor
position, clicks, key presses, named marks with element rectangles) for edit.py.

The app is a build with the cargo feature `promo` (never shipped): its task process plays the
made-up run in rust/crates/xxt-core/src/promo.rs (no login, no network; model list and the
"测试一下" call are answered in-process), and it takes commands on stdin
(rust/crates/xxt-desktop/src/promo.rs): find / glide / down / up / text / rec / mark / stop.
Isolation: temporary APPDATA / LOCALAPPDATA / USERPROFILE, own settings organisation (removed at
the end), test Uninstall key, statistics / rules / update check off, the window outside every
screen. Input goes to that window only (Slint events), never to the user's desktop.
"""
from __future__ import annotations

import configparser
import http.server
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import winreg
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
RUST = ROOT / "rust"
BIN = RUST / "target" / "promo"
SHOTS = HERE / "shots"
REC = SHOTS / "rec"
ORG = "XxtplusPromo"
APP_NAME = "学习通PLUS"
TEST_KEY = "XueXiTongPlusPromo"
INSTALL_DIR = Path("D:/Programs") / APP_NAME          # LOCALAPPDATA=D:\ while recording the installer
ONBOARDING_VERSION = 5                                 # xxt-desktop/src/app.rs
DISCLAIMER_VERSION = 1
NO_WINDOW = 0x08000000


def ffmpeg() -> str:
    tools = HERE / ".tools" / "ffmpeg-env" / "Lib" / "site-packages" / "imageio_ffmpeg" / "binaries"
    return str(next(tools.glob("ffmpeg-*.exe")))


def build() -> None:
    subprocess.run(["cargo", "build", "--profile", "promo", "-p", "xxt-desktop", "-p", "xxt-setup",
                    "--features", "xxt-desktop/promo xxt-setup/promo"], cwd=RUST, check=True)


# ---------- the made-up lectures (video preview) ----------
class Lectures(http.server.SimpleHTTPRequestHandler):
    """…/promo/<clip>.mp4 → shots/lecture/<clip>.mp4, with Range (the video player seeks)."""

    def log_message(self, *a) -> None:
        pass

    def do_GET(self) -> None:
        # "/s1.cldisk.com/promo/x.mp4" (desktop test origin) or "http://s1.cldisk.com/promo/x.mp4" (phone proxy)
        name = self.path.split("?")[0].rsplit("/", 1)[-1]
        f = SHOTS / "lecture" / name
        if not re.fullmatch(r"[a-z]+\.mp4", name) or not f.is_file():
            self.send_error(404)
            return
        data = f.read_bytes()
        m = re.match(r"bytes=(\d*)-(\d*)", self.headers.get("Range", ""))
        if m:
            a = int(m.group(1) or 0)
            b = min(int(m.group(2)) if m.group(2) else len(data) - 1, len(data) - 1)
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {a}-{b}/{len(data)}")
            body = data[a:b + 1]
        else:
            self.send_response(200)
            body = data
        self.send_header("Content-Type", "video/mp4")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except OSError:
            pass


def lecture_server() -> str:
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Lectures)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_address[1]}"


# ---------- isolation ----------
class Sandbox:
    def __init__(self, theme: str = "light", guide: bool = False, signed_in: bool = True) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="xxtplus-rec-"))
        for d in ("Roaming", "Local", "Profile/Desktop"):
            (self.tmp / d).mkdir(parents=True, exist_ok=True)
        self.env = dict(os.environ, **{
            "APPDATA": str(self.tmp / "Roaming"),
            "LOCALAPPDATA": str(self.tmp / "Local"),
            "USERPROFILE": str(self.tmp / "Profile"),
            "CHAOXING_DESKTOP_SETTINGS_ORG": ORG,
            "XXTPLUS_UNINSTALL_KEY": TEST_KEY,
            "XXTPLUS_TELEMETRY_URL": "off",
            "XXTPLUS_HOTFIX": "off",
            "XXTPLUS_UPDATE_CHECK": "0",
            "XXTPLUS_WINDOW_POS": "20000,20000",
            "XXTPLUS_PROMO_CONTROL": "1",
            "XXTPLUS_PROMO_FFMPEG": ffmpeg(),
            "XXTPLUS_TEST_ORIGIN": lecture_server(),
        })
        self.prefs(theme, guide)
        self.config(signed_in)

    def prefs(self, theme: str, guide: bool) -> None:
        values = {"telemetry/asked": "true", "ui/theme": theme, "ui/previewMode": "single", "ui/splash": "false",
                  "ui/closeAction": "quit", "ui/trayHintShown": "true", "update/autoCheck": "false",
                  "window/width": "1440", "window/height": "900", "window/maximized": "false"}
        if not guide:
            values.update({"onboarding/done": "true", "onboarding/version": str(ONBOARDING_VERSION),
                           "onboarding/disclaimerVersion": str(DISCLAIMER_VERSION)})
        base = rf"Software\{ORG}\{APP_NAME}"
        for k, v in values.items():
            group, name = k.split("/")
            with winreg.CreateKey(winreg.HKEY_CURRENT_USER, base + "\\" + group) as key:
                winreg.SetValueEx(key, name, 0, winreg.REG_SZ, v)

    def config(self, signed_in: bool) -> None:
        data = self.tmp / "Roaming" / "ChaoxingDesktop"
        data.mkdir(parents=True, exist_ok=True)
        cfg = configparser.ConfigParser(interpolation=None)
        cfg.read(ROOT / "config_template.ini", encoding="utf-8")
        cfg.set("common", "course_list", "")
        if signed_in:
            cfg.set("common", "username", "13800000000")
            cfg.set("common", "password", "promo-demo-only")
            cfg.set("tiku", "provider", "AI")
            cfg.set("tiku", "endpoint", "https://api.deepseek.com/v1")
            cfg.set("tiku", "key", "sk-promo-demo-only")
            cfg.set("tiku", "model", "deepseek-chat")
        with open(data / "config.ini", "w", encoding="utf-8") as f:
            cfg.write(f)

    def close(self) -> None:
        delete_tree(winreg.HKEY_CURRENT_USER, rf"Software\{ORG}")
        delete_tree(winreg.HKEY_CURRENT_USER, rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{TEST_KEY}")
        shutil.rmtree(self.tmp, ignore_errors=True)


def delete_tree(root, path: str) -> None:
    try:
        with winreg.OpenKey(root, path, 0, winreg.KEY_ALL_ACCESS) as k:
            while True:
                try:
                    sub = winreg.EnumKey(k, 0)
                except OSError:
                    break
                delete_tree(root, path + "\\" + sub)
        winreg.DeleteKey(root, path)
    except FileNotFoundError:
        pass


# ---------- driving a window ----------
class App:
    def __init__(self, exe: Path, env: dict, args: list[str] | None = None) -> None:
        self.proc = subprocess.Popen([str(exe), *(args or [])], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, env=env, text=True, encoding="utf-8",
                                     creationflags=NO_WINDOW)
        self.pos = (0.0, 0.0)
        for _ in range(100):                 # the window answers once it is up
            time.sleep(0.2)
            if self.cmd("size", check=False).startswith("ok"):
                break
        w, h, self.scale = self.cmd("size").split()
        self.size = (int(w), int(h))

    def cmd(self, line: str, check: bool = True) -> str:
        if self.proc.poll() is not None:
            raise RuntimeError("the window has quit")
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        while True:
            out = self.proc.stdout.readline()
            if not out:
                raise RuntimeError("the window has quit")
            if out.startswith(("ok", "err")):
                out = out.rstrip("\n")
                if check and out.startswith("err"):
                    raise RuntimeError(f"{line}: {out}")
                return out[3:] if out.startswith("ok ") else ("" if out == "ok" else out)

    def probe(self) -> list:
        return json.loads(self.cmd("probe"))

    def find(self, text: str, index: int = 0, where=None, timeout: float = 6.0) -> list[float]:
        end = time.time() + timeout
        while True:
            if text.endswith("*"):              # prefix (long placeholders)
                found = [r for l, r in self.probe() if l.startswith(text[:-1])]
            else:
                found = json.loads(self.cmd("find " + text))
            rects = [r for r in found if where is None or where(r)]
            if len(rects) > index:
                return rects[index]
            if time.time() > end:
                seen = [f"{l[:30]!r}@{int(r[0])},{int(r[1])}" for l, r in self.probe() if not l.startswith("")]
                raise RuntimeError(f"not found: {text!r}; on screen: {' '.join(seen[-60:])}")
            time.sleep(0.2)

    @staticmethod
    def center(r) -> tuple[float, float]:
        return r[0] + r[2] / 2, r[1] + r[3] / 2

    def glide(self, p, dur: float = 0.8) -> None:
        self.cmd(f"glide {p[0]:.1f} {p[1]:.1f} {int(dur * 1000)}")
        time.sleep(dur + 0.03)
        self.pos = p

    def press(self, target, mark: str = "", dur: float = 0.8, settle: float = 0.18, **find) -> list[float]:
        r = self.find(target, **find) if isinstance(target, str) else target
        self.glide(self.center(r), dur)
        time.sleep(settle)
        if mark:
            self.mark(mark, rect=r)
        self.cmd("down")
        time.sleep(0.09)
        self.cmd("up")
        return r

    def type(self, text: str, cps: float = 13.0) -> None:
        import random
        for ch in text:
            self.cmd("text " + ch)
            time.sleep(random.uniform(0.6, 1.4) / cps)

    def wheel(self, notches: int, gap: float = 0.06) -> None:
        for _ in range(abs(notches)):
            self.cmd(f"wheel {120 if notches > 0 else -120}")
            time.sleep(gap)

    def mark(self, name: str, text: str = "", rect=None) -> None:
        if rect is not None:
            # the recorder knows the frame; the rectangle comes from here
            self.cmd(f"mark {name}")
            self.rects[name] = rect
        else:
            self.cmd(f"mark {name} {text}".rstrip())

    def ui(self, step: str) -> None:
        self.cmd("ui " + step)

    def rec(self, name: str) -> None:
        REC.mkdir(parents=True, exist_ok=True)
        self.rec_name = name
        self.rects: dict = {}
        self.cmd(f"rec {REC / (name + '.mp4')}")

    def stop(self) -> None:
        print(self.rec_name, self.cmd("stop"), flush=True)
        path = REC / (self.rec_name + ".json")
        meta = json.loads(path.read_text(encoding="utf-8"))
        for e in meta["events"]:
            if e["kind"] == "mark" and e.get("rect") is None and e["name"] in self.rects:
                e["rect"] = self.rects[e["name"]]
        path.write_text(json.dumps(meta), encoding="utf-8")

    def snap(self, path: Path) -> None:
        path.parent.mkdir(parents=True, exist_ok=True)
        self.cmd(f"snap {path}")

    def quit(self) -> None:
        try:
            self.cmd("quit", check=False)
        except RuntimeError:
            pass
        try:
            self.proc.wait(10)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def desktop(box: Sandbox) -> App:
    return App(BIN / "xxt-desktop.exe", box.env)


# ---------- scripts ----------
def demo(theme: str) -> None:
    box = Sandbox(theme)
    app = desktop(box)
    try:
        time.sleep(2.0)
        app.glide((1180, 760), 0.01)
        app.rec("demo" + ("" if theme == "light" else "-" + theme))
        time.sleep(1.2)
        app.press("开始运行", "start", dur=1.0)
        time.sleep(1.4)
        app.glide((1500, 600), 1.6)        # the video preview
        time.sleep(5.6)
        app.press("答题", "panel-work", dur=1.0, where=lambda r: r[1] < 200)   # the quiz: 查找中 → filled → 100 分
        time.sleep(7.5)
        app.press("视频", "panel-video", dur=0.9, where=lambda r: r[1] < 200)
        time.sleep(2.0)
        app.glide((420, 760), 1.4)          # tasks and log, network drop
        time.sleep(9.5)
        app.press("设置", "nav-settings", dur=1.0, where=lambda r: r[1] < 70)
        time.sleep(1.4)
        app.press("外观与动画", "look", dur=0.9)
        time.sleep(1.2)
        app.press("深色" if theme == "light" else "浅色", "dark", dur=0.9)
        time.sleep(1.8)
        app.press("运行", "nav-run", dur=1.0, where=lambda r: r[1] < 70)
        time.sleep(5.0)
        app.mark("end")
        app.stop()
    finally:
        app.quit()
        box.close()


def tutorial() -> None:
    box = Sandbox("light", guide=True, signed_in=False)
    app = desktop(box)
    try:
        time.sleep(2.0)
        app.glide((1180, 900), 0.01)
        app.rec("tutorial")
        time.sleep(1.5)
        app.mark("welcome")
        time.sleep(2.5)
        # 1 欢迎与声明: the first words typed, then the rest at once
        full = disclaimer()
        app.press("在这里输入声明内容", "disclaimer-input", dur=1.0)
        full = full.replace("\n", " ")              # one command per line; whitespace is not compared
        app.type(full[:26], cps=14)
        app.mark("disclaimer-skip")
        app.cmd("paste " + full[26:])
        time.sleep(1.6)
        app.press("开始设置", "next-1", dur=0.9)
        time.sleep(1.4)
        # 2 账号
        app.press("手机号或学号", "account-user", dur=1.0)
        app.type("13800000000", cps=11)
        time.sleep(0.4)
        app.press("学习通密码", "account-password", dur=0.7)
        app.type("promo-demo-8", cps=12)
        time.sleep(1.0)
        app.press("下一步", "next-2", dur=0.9)
        time.sleep(1.4)
        # 3 答题来源: AI → DeepSeek → Key → model → 测试一下
        app.press("AI 大模型", "answer-ai", dur=1.0)
        time.sleep(1.0)
        answer_source(app)
        app.press("下一步", "next-3", dur=1.0)
        time.sleep(1.6)
        # 4 开始使用
        app.press("开始使用", "finish", dur=1.0, where=lambda r: r[1] > 900)
        time.sleep(2.0)
        # 识别课程: read the course list, tick two, confirm (the step the 1.3.5 tutorial missed)
        app.press("识别课程", "detect", dur=1.0)
        app.find("全选", timeout=10)
        time.sleep(1.2)
        app.mark("courses")
        app.press("大学物理（上）", "course-1", dur=0.9)
        time.sleep(0.5)
        app.press("大学英语（二）", "course-2", dur=0.7)
        time.sleep(0.9)
        app.press("使用所选*", "courses-ok", dur=0.9)
        time.sleep(1.8)
        app.mark("course-ids", "点“识别课程”自动读取，或手动填写；多个 ID 用英文逗号分隔，留空学习全部")
        app.press("开始运行", "start", dur=1.0)
        time.sleep(22.0)
        app.mark("end")
        app.stop()
    finally:
        app.quit()
        box.close()


def disclaimer() -> str:
    """The text the guide asks for (xxt-desktop/src/app.rs DISCLAIMER; whitespace is not compared)."""
    src = (RUST / "crates" / "xxt-desktop" / "src" / "app.rs").read_text(encoding="utf-8")
    body = re.search(r'pub const DISCLAIMER: &str = "(.*?)";', src, re.S).group(1)
    body = re.sub(r"\\\n\s*", "", body)          # Rust's backslash-newline continuations
    return body.replace(r"\n", "\n").replace(r"\"", '"').replace("\\\\", "\\")


def answer_source(app: App) -> None:
    app.press("选择服务商", "provider", dur=0.9)
    time.sleep(1.3)
    app.press("DeepSeek", "deepseek", dur=0.9)
    time.sleep(1.0)
    app.press("在服务商的网站创建*", "api-key", dur=0.9)
    time.sleep(0.5)
    app.cmd("paste sk-7f3a9c2e5b8d41f6a0c4e9b2d7f1a3c8")     # keys are pasted (made up; nothing is sent)
    time.sleep(2.4)
    app.press("deepseek-chat", "model", dur=0.8)
    time.sleep(0.9)
    app.press("测试一下", "test", dur=0.8)
    time.sleep(2.4)


def setup() -> None:
    """The installer, into D:\\Programs\\学习通PLUS (no user name on screen), test Uninstall key."""
    if INSTALL_DIR.exists():
        raise SystemExit(f"{INSTALL_DIR} already exists; not touching it")
    box = Sandbox("light")
    env = dict(box.env, LOCALAPPDATA="D:\\")
    payload = next((ROOT / "dist").glob("XueXiTong-Plus-Setup-*.exe"))
    app = App(BIN / "xxt-setup.exe", env, ["--payload", str(payload)])
    try:
        time.sleep(1.5)
        app.glide((app.size[0] * 0.6, app.size[1] * 0.8), 0.01)
        app.rec("setup")
        time.sleep(1.6)
        app.mark("welcome")
        for name, label in [("next-1", "开始"), ("agree", "我接受许可协议和使用须知"), ("next-2", "下一步"), ("install", "安装")]:
            app.press(label, name, dur=0.9)
            time.sleep(1.4)
        app.find("安装完成", timeout=60)
        time.sleep(1.0)
        app.mark("done")
        time.sleep(2.5)
        app.mark("end")
        app.stop()
    finally:
        app.quit()
        box.close()
        remove_install()


def remove_install() -> None:
    """Only the folder this script installed (it has the installer's marker file)."""
    if (INSTALL_DIR / ".xxtplus-install").is_file():
        shutil.rmtree(INSTALL_DIR, ignore_errors=True)
        try:
            INSTALL_DIR.parent.rmdir()          # D:\Programs, if it is empty now
        except OSError:
            pass


def shots() -> None:
    """README / site screenshots, light and dark: running panel (video, quiz) and settings pages."""
    out = SHOTS / "desktop"
    for theme in ("light", "dark"):
        box = Sandbox(theme)
        app = desktop(box)
        try:
            time.sleep(2.0)
            app.press("开始运行", dur=0.01)
            time.sleep(12.8)                    # the quiz is filled in
            app.ui("panel=work")
            time.sleep(0.8)
            app.snap(out / f"{theme}-run-work.png")
            app.ui("panel=video")
            time.sleep(8.0)                     # the second lecture is playing
            app.snap(out / f"{theme}-run.png")
            app.press("停止", dur=0.01)         # settings are locked while running
            app.press("停止", dur=0.01, where=lambda r: r[1] > 300)   # the confirmation
            app.find("开始运行", timeout=30)
            time.sleep(1.0)
            app.press("设置", dur=0.01, where=lambda r: r[1] < 70)
            for name, label in [("account", "账号"), ("tiku", "答题来源"), ("auto", "自动完成"), ("data", "数据与隐私")]:
                app.press(label, dur=0.01, where=lambda r: r[0] < 700)
                time.sleep(0.8)
                app.snap(out / f"{theme}-settings-{name}.png")
        finally:
            app.quit()
            box.close()


def probe(guide: bool) -> None:
    box = Sandbox("light", guide=guide, signed_in=not guide)
    app = desktop(box)
    try:
        time.sleep(2.5)
        for label, r in app.probe():
            print(f"{r[0]:7.1f} {r[1]:7.1f} {r[2]:6.1f} {r[3]:6.1f}  {label[:70]!r}")
        app.snap(SHOTS / "probe.png")
    finally:
        app.quit()
        box.close()


def main() -> None:
    mode = sys.argv[1] if len(sys.argv) > 1 else "demo"
    arg = sys.argv[2] if len(sys.argv) > 2 else ""
    if mode == "build":
        build()
    elif mode == "demo":
        demo(arg or "light")
    elif mode == "tutorial":
        tutorial()
    elif mode == "setup":
        setup()
    elif mode == "shots":
        shots()
    elif mode == "probe":
        probe(arg == "guide")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
