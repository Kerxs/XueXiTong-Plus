"""Hot updates of the task code (main.py, api/*.py, core/*.py), desktop and phone.

The task process calls ``activate()`` before it imports ``main``. It reads the signed channel
manifest (a fixed GitHub release, ``hotfix-channel``), picks the newest package made for this app
version, downloads and checks it, and puts a finder in front of ``sys.meta_path`` that loads the
package's modules instead of the shipped ones. Anything wrong at any step: the shipped code runs,
as before.

Trust: only what is signed with the developer's Ed25519 key (``PUBLIC_KEY``; the private key is
on the developer's computer, packaging/hotfix.py). The manifest names every file of a package with
its SHA-256, and only these paths can be in one: main.py, api/<name>.py, core/<name>.py, never the
files in ``FIXED`` (this loader, the signature check, the version it compares against) nor any
__init__.py. ``seq`` only goes up, so an old manifest cannot bring back a revoked package.

Going back to the shipped code:
* the package fails to import (syntax error, missing dependency): ``fallback()`` in the same process;
* three task starts in a row with the package never reached the course list (``mark_healthy()``):
  the package is not used again on this device;
* the manifest lists it under ``revoked``.

Never part of a package itself (``FIXED``): the shipped copy always decides.
"""

from __future__ import annotations

import configparser
import hashlib
import importlib.abc
import importlib.util
import io
import json
import os
import re
import shutil
import sys
import zipfile

from core import ed25519
from core.version import APP_VERSION

REPO = "Kerxs/XueXiTong-Plus"
TRUSTED_PREFIX = f"https://github.com/{REPO}/releases/download/"
CHANNEL_URL = TRUSTED_PREFIX + "hotfix-channel/"
# The developer's key (packaging/hotfix.py genkey). A new key needs a new app release.
PUBLIC_KEY = bytes.fromhex("d99f076dac5857da0b606022cd4462e7125412641b8bec6abf726b24b8f2d826")

FORMAT = 1
FIXED = frozenset({"core/hotfix.py", "core/ed25519.py", "core/version.py"})
_PATH = re.compile(r"^(main\.py|(api|core)/[a-z][a-z0-9_]*\.py)$")
_PACKAGE_FILE = re.compile(r"^xxtplus-hotfix-(\d+)\.zip$")
MAX_PACKAGE = 5 * 1024 * 1024
MANIFEST_TIMEOUT = 5
PACKAGE_TIMEOUT = 15
MAX_UNCONFIRMED = 3             # starts in a row without reaching the course list -> not used again

_status: dict = {"id": 0, "app": APP_VERSION, "reason": "未启用"}
_finder = None
_root = ""
_before: set[str] = set()
_activated = False


def allowed_path(path: str) -> bool:
    return bool(_PATH.match(path)) and path not in FIXED


def module_name(path: str) -> str:
    return path[:-3].replace("/", ".")


def parse_version(text: str) -> tuple[int, ...]:
    parts = []
    for piece in str(text).strip().lstrip("vV").split("."):
        digits = re.match(r"\d+", piece)
        parts.append(int(digits.group()) if digits else 0)
    return tuple(parts)


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


# ---------------------------------------------------------------- manifest

def sign_manifest(secret: bytes, manifest: dict) -> dict:
    """packaging/hotfix.py: the channel file for a manifest."""
    payload = json.dumps(manifest, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return {"payload": payload, "signature": ed25519.sign(secret, payload.encode("utf-8")).hex()}


def read_manifest(raw: bytes, key: bytes | None = None) -> dict | None:
    """The manifest inside a channel file, or None unless it is signed with ``key``."""
    try:
        outer = json.loads(raw.decode("utf-8"))
        payload = outer["payload"]
        signature = bytes.fromhex(outer["signature"])
        if not isinstance(payload, str):
            return None
        if not ed25519.verify(key or PUBLIC_KEY, payload.encode("utf-8"), signature):
            return None
        manifest = json.loads(payload)
        if manifest.get("format") != FORMAT or not isinstance(manifest.get("seq"), int):
            return None
        return manifest
    except Exception:  # noqa: BLE001
        return None


def _package_ok(pkg: dict) -> bool:
    try:
        files = pkg["files"]
        return (isinstance(pkg["id"], int) and pkg["id"] > 0
                and pkg["file"] == f"xxtplus-hotfix-{pkg['id']}.zip"
                and isinstance(files, dict) and files
                and all(allowed_path(p) and re.fullmatch(r"[0-9a-f]{64}", h or "") for p, h in files.items())
                and re.fullmatch(r"[0-9a-f]{64}", pkg["sha256"] or "") is not None
                and 0 < int(pkg["size"]) <= MAX_PACKAGE)
    except Exception:  # noqa: BLE001
        return False


def candidates(manifest: dict, version: str, bad: set[int]) -> list[dict]:
    """Packages for this app version, newest first, without revoked and locally failed ones."""
    revoked = {int(i) for i in manifest.get("revoked", []) if isinstance(i, int)}
    now = parse_version(version)
    found = []
    for pkg in manifest.get("packages", []):
        if not _package_ok(pkg) or pkg["id"] in revoked or pkg["id"] in bad:
            continue
        if parse_version(pkg.get("app_min", "0")) <= now <= parse_version(pkg.get("app_max", "0")):
            found.append(pkg)
    return sorted(found, key=lambda p: p["id"], reverse=True)


# ---------------------------------------------------------------- local state

def _state_path(root: str) -> str:
    return os.path.join(root, "state.json")


def _load_state(root: str) -> dict:
    try:
        with open(_state_path(root), encoding="utf-8") as f:
            state = json.load(f)
        if isinstance(state, dict):
            return state
    except (OSError, ValueError):
        pass
    return {}


def _save_state(root: str, state: dict) -> None:
    try:
        os.makedirs(root, exist_ok=True)
        tmp = _state_path(root) + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(state, f)
        os.replace(tmp, _state_path(root))
    except OSError:
        pass


# ---------------------------------------------------------------- network

def channel_url() -> str:
    """XXTPLUS_HOTFIX_URL may point elsewhere for tests: only 127.0.0.1 or this repo's releases."""
    url = os.environ.get("XXTPLUS_HOTFIX_URL", "").strip()
    if url and (url.startswith("http://127.0.0.1:") or url.startswith(TRUSTED_PREFIX)):
        return url.rstrip("/") + "/"
    return CHANNEL_URL


def _context():
    import ssl

    try:
        import certifi

        return ssl.create_default_context(cafile=certifi.where())
    except Exception:  # noqa: BLE001
        return ssl.create_default_context()


def _get(url: str, timeout: float, limit: int) -> bytes:
    import urllib.request

    # url is CHANNEL_URL (https, this repo's releases) or a local http://127.0.0.1: test channel
    request = urllib.request.Request(url, headers={"User-Agent": "xxtplus-hotfix"})  # noqa: S310
    kwargs = {"timeout": timeout}
    if url.startswith("https://"):
        kwargs["context"] = _context()
    with urllib.request.urlopen(request, **kwargs) as response:  # noqa: S310 - fixed https / 127.0.0.1 only
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError("too large")
    return data


# ---------------------------------------------------------------- packages on disk

def _verify_dir(folder: str, pkg: dict) -> bool:
    try:
        for path, digest in pkg["files"].items():
            with open(os.path.join(folder, *path.split("/")), "rb") as f:
                if sha256(f.read()) != digest:
                    return False
        return True
    except OSError:
        return False


def _unpack(data: bytes, pkg: dict, root: str) -> str:
    """Check the zip against the manifest and unpack it to <root>/<id>; returns the folder."""
    if len(data) != int(pkg["size"]) or sha256(data) != pkg["sha256"]:
        raise ValueError("package hash")
    target = os.path.join(root, str(pkg["id"]))
    tmp = target + ".tmp"
    shutil.rmtree(tmp, ignore_errors=True)
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        names = [i.filename for i in z.infolist() if not i.is_dir()]
        if sorted(names) != sorted(pkg["files"]):
            raise ValueError("package contents")
        for name in names:
            if not allowed_path(name):            # also rules out "..", absolute paths, backslashes
                raise ValueError("path")
            content = z.read(name)
            if sha256(content) != pkg["files"][name]:
                raise ValueError("file hash")
            dest = os.path.join(tmp, *name.split("/"))
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            with open(dest, "wb") as f:
                f.write(content)
    shutil.rmtree(target, ignore_errors=True)
    os.replace(tmp, target)
    return target


def _cleanup(root: str, keep=()) -> None:
    """Delete package folders except ``keep`` (ids): revoked, failed, or for another app version."""
    keep = {str(i) for i in keep}
    try:
        for name in os.listdir(root):
            path = os.path.join(root, name)
            if os.path.isdir(path) and name not in keep:
                shutil.rmtree(path, ignore_errors=True)
    except OSError:
        pass


# ---------------------------------------------------------------- import hook

class _Finder(importlib.abc.MetaPathFinder):
    """Serves exactly the package's modules (main, api.base, …) from its folder."""

    def __init__(self, folder: str, files: list[str]):
        self.folder = folder
        self.modules = {module_name(p): os.path.join(folder, *p.split("/")) for p in files}

    def find_spec(self, fullname, path=None, target=None):
        file = self.modules.get(fullname)
        if file is None:
            return None
        return importlib.util.spec_from_file_location(fullname, file)


def _install(folder: str, pkg: dict) -> None:
    global _finder, _before
    _before = set(sys.modules)
    _finder = _Finder(folder, list(pkg["files"]))
    sys.meta_path.insert(0, _finder)


def _purge() -> None:
    """Forget the task modules imported since activation, so the shipped ones load next time."""
    for name in list(sys.modules):
        if name in _before:
            continue
        top = name.split(".")[0]
        if top in ("main", "api", "core") and name not in ("core.hotfix", "core.ed25519", "core.version"):
            sys.modules.pop(name, None)


# ---------------------------------------------------------------- public

def is_packaged() -> bool:
    """Only the packaged desktop app and the phone app look for packages (like api/telemetry)."""
    return bool(getattr(sys, "frozen", False)) or sys.platform == "android" or hasattr(sys, "getandroidapilevel")


def enabled_in(config_path: str | None) -> bool:
    """The 自动更新任务代码 switch (common.hot_update, default on). Read without importing the task
    code: what is imported before activate() stays the shipped version."""
    if os.environ.get("XXTPLUS_HOTFIX", "").strip().lower() == "off":
        return False
    if not config_path:
        return True
    parser = configparser.ConfigParser(interpolation=None)
    try:
        parser.read(config_path, encoding="utf-8")
        value = parser.get("common", "hot_update", fallback="true")
    except (configparser.Error, OSError, UnicodeError):
        return True
    return str(value).strip().lower() not in ("false", "0", "no", "off")


def activate(data_dir: str, config_path: str | None = None, fetch: bool | None = None,
             count: bool = True) -> dict:
    """Use the newest good package for this app version, if there is one. Never raises.

    ``count``: this is a task run, which calls mark_healthy() once it has the course list; a
    start that never gets there counts towards MAX_UNCONFIRMED. Course listing passes False."""
    global _root, _activated
    if _activated:              # once per process: the task modules may already be imported
        return dict(_status)
    _activated = True
    try:
        if not enabled_in(config_path):
            _status.update(id=0, reason="已关闭")
            return dict(_status)
        if fetch is None:
            fetch = is_packaged() or bool(os.environ.get("XXTPLUS_HOTFIX_URL"))
        _root = os.path.join(data_dir, "hotfix")
        os.makedirs(_root, exist_ok=True)
        state = _load_state(_root)
        # a fallback not reported yet (log line + app.hotfix_bad); main.py clears it: fallback_reported()
        _status["last_fallback"] = state.get("last_fallback", "")
        manifest = None
        if fetch:
            try:
                raw = _get(channel_url() + "hotfix.json", MANIFEST_TIMEOUT, 256 * 1024)
                manifest = read_manifest(raw)
                if manifest is not None and manifest["seq"] >= int(state.get("seq", 0)):
                    with open(os.path.join(_root, "hotfix.json"), "wb") as f:
                        f.write(raw)
                    state["seq"] = manifest["seq"]
                else:
                    manifest = None
            except Exception:  # noqa: BLE001 - no network / channel not there: use what was saved
                manifest = None
        if manifest is None:
            try:
                with open(os.path.join(_root, "hotfix.json"), "rb") as f:
                    manifest = read_manifest(f.read())
            except OSError:
                manifest = None
            if manifest is not None and manifest["seq"] < int(state.get("seq", 0)):
                manifest = None
        if manifest is None:
            _save_state(_root, state)
            _cleanup(_root)
            _status.update(id=0, reason="没有可用的更新")
            return dict(_status)

        bad = {int(i) for i in state.get("bad", [])}
        pending = state.setdefault("pending", {})
        usable = candidates(manifest, APP_VERSION, bad)
        for pkg in usable:
            key = str(pkg["id"])
            if int(pending.get(key, 0)) >= MAX_UNCONFIRMED:
                bad.add(pkg["id"])
                state.setdefault("bad", []).append(pkg["id"])
                state["last_fallback"] = _status["last_fallback"] = f"#{pkg['id']} 连续 {MAX_UNCONFIRMED} 次没有正常运行"
                continue
            folder = os.path.join(_root, key)
            if not (os.path.isdir(folder) and _verify_dir(folder, pkg)):
                if not fetch:
                    continue
                try:
                    folder = _unpack(_get(channel_url() + pkg["file"], PACKAGE_TIMEOUT, MAX_PACKAGE), pkg, _root)
                except Exception:  # noqa: BLE001, S112 - download / check failed: try the next package
                    continue
                if not _verify_dir(folder, pkg):
                    continue
            if count:
                pending[key] = int(pending.get(key, 0)) + 1
            state["active"] = pkg["id"]
            _save_state(_root, state)
            # older usable packages stay: if this one fails, the next one needs no download
            _cleanup(_root, keep=[p["id"] for p in usable if p["id"] not in bad])
            _install(folder, pkg)
            _status.update(id=pkg["id"], reason="", files=len(pkg["files"]))
            return dict(_status)
        state["active"] = 0
        _save_state(_root, state)
        _cleanup(_root)
        _status.update(id=0, reason="没有适用于这个版本的更新")
        return dict(_status)
    except Exception as exc:  # noqa: BLE001 - never stop the task because of an update
        _status.update(id=0, reason=f"出错：{type(exc).__name__}")
        return dict(_status)


def fallback(reason: str) -> None:
    """The package broke (e.g. ``import main`` failed): never use it again on this device, and go
    back to the shipped code in this process."""
    global _finder
    pkg_id = _status.get("id", 0)
    if _finder is not None:
        try:
            sys.meta_path.remove(_finder)
        except ValueError:
            pass
        _finder = None
        _purge()
    if pkg_id and _root:
        state = _load_state(_root)
        state.setdefault("bad", []).append(pkg_id)
        state["active"] = 0
        state["last_fallback"] = f"#{pkg_id} {reason}"
        _save_state(_root, state)
        shutil.rmtree(os.path.join(_root, str(pkg_id)), ignore_errors=True)
    _status.update(id=0, reason="已退回自带版本", last_fallback=f"#{pkg_id} {reason}" if pkg_id else reason)


def _set_pending(value) -> None:
    pkg_id = _status.get("id", 0)
    if not pkg_id or not _root:
        return
    state = _load_state(_root)
    pending = state.setdefault("pending", {})
    pending[str(pkg_id)] = value(int(pending.get(str(pkg_id), 0)))
    _save_state(_root, state)


def fallback_reported() -> None:
    """main.py has logged and counted the fallback: do not report it again next run."""
    if not _root or not _status.get("last_fallback"):
        return
    state = _load_state(_root)
    if state.pop("last_fallback", None) is not None:
        _save_state(_root, state)


def mark_healthy() -> None:
    """The run got as far as the course list with this package: it works."""
    _set_pending(lambda n: 0)


def not_its_fault() -> None:
    """The run stopped for a reason that is not the code's (wrong password …): this start does not count."""
    _set_pending(lambda n: max(0, n - 1))


EXIT_STOPPED = 2      # main.EXIT_STOPPED: stopped on purpose (login failed …), not a crash


def import_task(name: str = "main"):
    """Import the task module; if the update makes that fail, go back to the shipped code and
    import it again (same process)."""
    import importlib

    try:
        return importlib.import_module(name)
    except Exception as exc:  # noqa: BLE001
        if not _status.get("id"):
            raise
        fallback(f"导入失败（{type(exc).__name__}）")
        return importlib.import_module(name)


def run_main(module) -> None:
    """module.main(), where a deliberate stop (exit code 2) does not count against the update."""
    try:
        module.main()
    except SystemExit as exc:
        if exc.code == EXIT_STOPPED:
            not_its_fault()
        raise


def status() -> dict:
    return dict(_status)


def describe() -> str:
    """One line for the run log."""
    if _status.get("id"):
        text = f"任务代码：热更新 #{_status['id']}（{APP_VERSION}）"
    else:
        text = f"任务代码：自带版本 {APP_VERSION}"
    if _status.get("last_fallback"):
        text += f"；更新 {_status['last_fallback']}，已停用"
    return text
