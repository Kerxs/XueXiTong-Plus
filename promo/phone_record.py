"""Screen recordings of the 1.3.6 phone app on the emulator, for the promo videos.

  python phone_record.py build                 promo debug APK + test APK (gradle -Pxxtplus.promo=true)
  python phone_record.py demo [dark]           running panel: 开始运行, video, quiz, network drop, settings
  python phone_record.py tutorial              guide (welcome & disclaimer, account, answer source,
                                               permissions), 识别课程, 开始运行
  python phone_record.py shots                 screenshots (shots/phone/*.png)
  python phone_record.py probe [guide]         prints the visible texts and their bounds

Output: shots/rec/phone-<name>.mp4 (30 fps, screen pixels) and .json (taps and named marks in video
pixels and frames, the same format as record.py's) for edit.py.

The APK is a debug build whose core plays the made-up run (rust/crates/xxt-core/src/promo.rs): no
login, no network, nothing sent to an AI provider. The taps are real (UiAutomator,
android/app/src/androidTest/.../PromoScript.kt, which only runs with -e promo true). The emulator
only: the script refuses to run against a real phone.
"""
from __future__ import annotations

import json
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
SHOTS = HERE / "shots"
REC = SHOTS / "rec"
ADB = r"D:\Android\platform-tools\adb.exe"
PKG = "io.github.kerxs.xxtplus"
APK = Path(r"D:\Claude\xxtplus\android\app\build\outputs\apk")     # ASCII path (Gradle refuses the real one)
GUIDE_VERSION = 3                       # MainActivity.kt Guide.VERSION
FPS = 30


def adb(*args: str, check: bool = True, **kw) -> str:
    r = subprocess.run([ADB, *args], capture_output=True, text=True, encoding="utf-8", errors="replace", **kw)
    if check and r.returncode != 0:
        raise RuntimeError(f"adb {' '.join(args)}: {r.stderr or r.stdout}")
    return r.stdout


def sh(cmd: str, check: bool = True) -> str:
    return adb("shell", cmd, check=check)


def ffmpeg() -> str:
    tools = HERE / ".tools" / "ffmpeg-env" / "Lib" / "site-packages" / "imageio_ffmpeg" / "binaries"
    return str(next(tools.glob("ffmpeg-*.exe")))


def build() -> None:
    gradlew = Path(r"D:\Claude\xxtplus\android\gradlew.bat")
    subprocess.run(["cmd", "/c", str(gradlew), "assembleDebug", "assembleDebugAndroidTest", "-Pxxtplus.promo=true"],
                   cwd=gradlew.parent, check=True)


def emulator_only() -> None:
    serial = adb("get-serialno").strip()
    if not serial.startswith("emulator-"):
        raise SystemExit(f"not an emulator ({serial}); phone_record.py only runs on the emulator")


def prepare(theme: str, guide: bool) -> None:
    """Fresh app data, the promo build, permissions as a set-up phone has them, lectures, config."""
    emulator_only()
    adb("install", "-r", "-t", str(APK / "debug" / "app-debug.apk"))
    adb("install", "-r", "-t", str(APK / "androidTest" / "debug" / "app-debug-androidTest.apk"))
    sh(f"pm clear {PKG}")
    sh(f"pm grant {PKG} android.permission.POST_NOTIFICATIONS", check=False)
    sh(f"dumpsys deviceidle whitelist +{PKG}", check=False)
    uid = re.search(rf"package:{re.escape(PKG)} uid:(\d+)", sh(f"pm list packages -U {PKG}"))
    if uid:
        sh(f"cmd netpolicy add restrict-background-whitelist {uid.group(1)}", check=False)
    sh("settings put system show_touches 0", check=False)
    prefs = {"telemetry_asked": "true", "theme": theme}
    ints = {}
    if not guide:                       # the tutorial ticks 自启动 itself on the permissions page
        prefs["autostart_confirmed"] = "true"
        ints = {"onboarding": GUIDE_VERSION, "disclaimer": 1}
        write_config()
    xml = "<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<map>\n"
    for k, v in prefs.items():
        xml += (f'    <boolean name="{k}" value="{v}" />\n' if v in ("true", "false")
                else f'    <string name="{k}">{v}</string>\n')
    for k, v in ints.items():
        xml += f'    <int name="{k}" value="{v}" />\n'
    xml += "</map>\n"
    put_file("shared_prefs/app.xml", xml)


def write_config() -> None:
    import configparser
    import io
    cfg = configparser.ConfigParser(interpolation=None)
    cfg.read(ROOT / "config_template.ini", encoding="utf-8")
    cfg.set("common", "course_list", "")
    cfg.set("common", "username", "13800000000")
    cfg.set("common", "password", "promo-demo-only")
    cfg.set("tiku", "provider", "AI")
    cfg.set("tiku", "endpoint", "https://api.deepseek.com/v1")
    cfg.set("tiku", "key", "sk-promo-demo-only")
    cfg.set("tiku", "model", "deepseek-chat")
    buf = io.StringIO()
    cfg.write(buf)
    put_file("files/config.ini", buf.getvalue())


def put_file(rel: str, text: str) -> None:
    tmp = HERE / ".phone-tmp"
    tmp.write_text(text, encoding="utf-8", newline="\n")
    try:
        adb("push", str(tmp), "/data/local/tmp/xxtpromo/file")
    finally:
        tmp.unlink()
    folder = rel.rsplit("/", 1)[0]
    sh(f"run-as {PKG} mkdir -p {folder}")
    sh(f"run-as {PKG} sh -c 'cat /data/local/tmp/xxtpromo/file > {rel}'")


def instrument(script: str) -> str:
    return adb("shell", "am", "instrument", "-w", "-e", "promo", "true", "-e", "script", script,
               "-e", "class", f"{PKG}.PromoScript", f"{PKG}.test/androidx.test.runner.AndroidJUnitRunner",
               check=False, timeout=600)


class Lectures:
    """The video preview's http://s1.cldisk.com/promo/<clip>.mp4 (xxt-core promo.rs) served from this
    machine: the emulator's HTTP proxy points at record.py's lecture server meanwhile (the app only
    plays 学习通 / cldisk addresses, and that check stays). Restored afterwards."""

    def __enter__(self):
        import record
        port = record.lecture_server().rsplit(":", 1)[1]
        sh(f"settings put global http_proxy 10.0.2.2:{port}")
        return self

    def __exit__(self, *exc):
        sh("settings put global http_proxy :0", check=False)
        sh("settings delete global http_proxy", check=False)


class NoKeyboard:
    """The on-screen keyboard off while recording (its suggestion prompts get in the picture);
    the script sets the text fields directly. Restored afterwards."""

    def __enter__(self):
        self.default = sh("settings get secure default_input_method", check=False).strip()
        self.enabled = [l.strip() for l in sh("ime list -s", check=False).splitlines() if l.strip()]
        for i in self.enabled:
            sh(f"ime disable {i}", check=False)
        return self

    def __exit__(self, *exc):
        for i in self.enabled:
            sh(f"ime enable {i}", check=False)
        if self.default and self.default != "null":
            sh(f"ime set {self.default}", check=False)


def record(name: str, script: str, theme: str = "light", guide: bool = False) -> None:
    prepare(theme, guide)
    with NoKeyboard(), Lectures():
        _record(name, script)


def _record(name: str, script: str) -> None:
    REC.mkdir(parents=True, exist_ok=True)
    adb("logcat", "-c")
    sh("rm -f /sdcard/xxtpromo.mp4", check=False)
    t0 = float(sh("date +%s.%N").strip()) * 1000          # device clock, ms
    rec = subprocess.Popen([ADB, "shell", "screenrecord", "--bit-rate", "16000000", "/sdcard/xxtpromo.mp4"])
    time.sleep(1.0)
    out = instrument(script)
    time.sleep(0.5)
    sh("pkill -INT screenrecord", check=False)
    rec.wait(20)
    time.sleep(1.5)
    if "OK (1 test)" not in out:
        raise RuntimeError("promo script failed:\n" + out[-3000:])
    raw = REC / f"phone-{name}-raw.mp4"
    adb("pull", "/sdcard/xxtpromo.mp4", str(raw))
    mp4 = REC / f"phone-{name}.mp4"
    subprocess.run([ffmpeg(), "-y", "-v", "error", "-i", str(raw), "-vf", f"fps={FPS}", "-c:v", "libx264",
                    "-preset", "veryfast", "-crf", "12", "-pix_fmt", "yuv420p", str(mp4)], check=True)
    raw.unlink()
    write_json(name, mp4, t0)
    sh(f"am force-stop {PKG}", check=False)


def write_json(name: str, mp4: Path, t0: float) -> None:
    probe = subprocess.run([ffmpeg(), "-i", str(mp4)], capture_output=True, text=True, encoding="utf-8", errors="replace").stderr
    w, h = map(int, re.search(r", (\d{3,4})x(\d{3,4})", probe).groups())
    frames_total = int(float(re.search(r"Duration: (\d+):(\d+):([\d.]+)", probe).group(3)) * FPS
                       + 60 * FPS * int(re.search(r"Duration: (\d+):(\d+)", probe).group(2)))
    events, taps = [], []
    for line in adb("logcat", "-d", "-v", "raw", "-s", "XXTPROMO").splitlines():
        parts = line.split()
        if len(parts) < 2 or not parts[0].isdigit():
            continue
        f = max(0, int(round((int(parts[0]) - t0) / 1000 * FPS)))
        kind = parts[1]
        if kind == "tap":
            x, y = float(parts[2]), float(parts[3])
            events.append({"f": f, "kind": "click", "x": x, "y": y})
            taps.append((f, x, y))
        elif kind == "mark":
            events.append({"f": f, "kind": "mark", "name": parts[2], "rect": None})
        elif kind == "key":
            events.append({"f": f, "kind": "key"})
        elif kind == "swipe":
            events.append({"f": f, "kind": "swipe", "from": [float(parts[2]), float(parts[3])],
                           "to": [float(parts[4]), float(parts[5])]})
        elif kind == "launch":
            events.append({"f": f, "kind": "mark", "name": "launch", "rect": None})
    frames, last, i = [], (w / 2, h * 0.7), 0
    for f in range(frames_total):
        while i < len(taps) and taps[i][0] <= f:
            last = taps[i][1:]
            i += 1
        frames.append([last[0], last[1], False])
    meta = {"fps": FPS, "size": [w, h], "scale": 2.625, "touch": True, "frames": frames, "events": events}
    (REC / f"phone-{name}.json").write_text(json.dumps(meta), encoding="utf-8")
    print(f"phone-{name}: {frames_total} frames, {len(events)} events")


def shots() -> None:
    """shots/phone/<theme>-<name>.png (PromoScript.shots saves them in the app's cache)."""
    out = SHOTS / "phone"
    out.mkdir(parents=True, exist_ok=True)
    for theme in ("light", "dark"):
        prepare(theme, guide=False)
        with NoKeyboard(), Lectures():
            res = instrument("shots")
            if "OK (1 test)" not in res:
                raise RuntimeError("promo script failed:\n" + res[-3000:])
        for name in ("tasks", "quiz", "log", "settings", "auto", "data"):
            data = subprocess.run([ADB, "exec-out", "run-as", PKG, "cat", f"cache/promo-shots/{name}.png"],
                                  capture_output=True, check=True).stdout
            if not data.startswith(bytes([0x89]) + b"PNG"):
                raise RuntimeError(f"no picture {name}: {data[:200]!r}")
            (out / f"{theme}-{name}.png").write_bytes(data)
            print("shot", f"{theme}-{name}.png", flush=True)


def probe(guide: bool) -> None:
    prepare("light", guide)
    sh(f"monkey -p {PKG} -c android.intent.category.LAUNCHER 1", check=False)
    time.sleep(6)
    sh("uiautomator dump /sdcard/xxtpromo.xml")
    xml = sh("cat /sdcard/xxtpromo.xml")
    for n in ET.fromstring(xml[xml.index("<"):]).iter("node"):
        t = n.get("text") or n.get("content-desc")
        if t:
            print(n.get("bounds"), repr(t[:60]), "clickable" if n.get("clickable") == "true" else "")


def main() -> None:
    mode = sys.argv[1] if len(sys.argv) > 1 else "demo"
    arg = sys.argv[2] if len(sys.argv) > 2 else ""
    if mode == "build":
        build()
    elif mode == "demo":
        record("demo" + ("-dark" if arg == "dark" else ""), "demo", theme=arg or "light")
    elif mode == "tutorial":
        record("tutorial", "tutorial", guide=True)
    elif mode == "shots":
        shots()
    elif mode == "probe":
        probe(arg == "guide")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
