"""Hot updates of the task code (core/hotfix.py, core/ed25519.py, packaging/hotfix.py)."""

from __future__ import annotations

import contextlib
import http.server
import io
import json
import os
import sys
import tempfile
import threading
import unittest
import zipfile
from pathlib import Path
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

from core import ed25519, hotfix  # noqa: E402
from core.version import APP_VERSION  # noqa: E402

SECRET = bytes(range(32))
PUBLIC = ed25519.public_key(SECRET)


class Ed25519Test(unittest.TestCase):
    # RFC 8032, section 7.1, tests 1 and 2
    VECTORS = [
        ("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
         "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", "",
         "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46b"
         "d25bf5f0595bbe24655141438e7a100b"),
        ("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
         "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c", "72",
         "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c"
         "387b2eaeb4302aeeb00d291612bb0c00"),
    ]

    def test_rfc_vectors(self):
        for secret, public, message, signature in self.VECTORS:
            secret, public, message, signature = map(bytes.fromhex, (secret, public, message, signature))
            self.assertEqual(ed25519.public_key(secret), public)
            self.assertEqual(ed25519.sign(secret, message), signature)
            self.assertTrue(ed25519.verify(public, message, signature))

    def test_tampering_fails(self):
        signature = ed25519.sign(SECRET, b"hello")
        self.assertTrue(ed25519.verify(PUBLIC, b"hello", signature))
        self.assertFalse(ed25519.verify(PUBLIC, b"hellp", signature))
        broken = bytearray(signature)
        broken[5] ^= 1
        self.assertFalse(ed25519.verify(PUBLIC, b"hello", bytes(broken)))
        self.assertFalse(ed25519.verify(ed25519.public_key(bytes(32)), b"hello", signature))

    def test_non_canonical_rejected(self):
        signature = ed25519.sign(SECRET, b"x")
        s = int.from_bytes(signature[32:], "little") + ed25519.L  # same value mod L, not canonical
        self.assertFalse(ed25519.verify(PUBLIC, b"x", signature[:32] + s.to_bytes(32, "little")))
        self.assertFalse(ed25519.verify(PUBLIC, b"x", b"short"))
        self.assertFalse(ed25519.verify(b"\xff" * 32, b"x", signature))


# ---------------------------------------------------------------- channel helpers

def make_zip(files: dict[str, bytes]) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for name, content in files.items():
            z.writestr(name, content)
    return buf.getvalue()


def make_package(pkg_id: int, files: dict[str, bytes], **extra) -> tuple[dict, bytes]:
    data = make_zip(files)
    pkg = {"id": pkg_id, "app_min": APP_VERSION, "app_max": APP_VERSION,
           "file": f"xxtplus-hotfix-{pkg_id}.zip", "size": len(data), "sha256": hotfix.sha256(data),
           "files": {p: hotfix.sha256(c) for p, c in files.items()}, "note": ""}
    pkg.update(extra)
    return pkg, data


def channel_file(packages, seq=1, revoked=(), secret=SECRET) -> bytes:
    manifest = {"format": 1, "seq": seq, "packages": packages, "revoked": list(revoked)}
    return json.dumps(hotfix.sign_manifest(secret, manifest)).encode("utf-8")


class Channel:
    """A local stand-in for the hotfix-channel release."""

    def __init__(self):
        self.files: dict[str, bytes] = {}
        self.requests: list[str] = []
        channel = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):  # noqa: N802
                name = self.path.rsplit("/", 1)[-1]
                channel.requests.append(name)
                body = channel.files.get(name)
                if body is None:
                    self.send_response(404)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}/"

    def publish(self, packages, seq=1, revoked=(), datas=(), secret=SECRET):
        self.files["hotfix.json"] = channel_file(packages, seq, revoked, secret)
        for pkg, data in datas:
            self.files[pkg["file"]] = data

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def reset_loader():
    if hotfix._finder is not None:
        try:
            sys.meta_path.remove(hotfix._finder)
        except ValueError:
            pass
    hotfix._finder = None
    hotfix._root = ""
    hotfix._activated = False
    hotfix._before = set()
    hotfix._status.clear()
    hotfix._status.update(id=0, app=APP_VERSION, reason="未启用")
    for name in [n for n in sys.modules if n.startswith("core.zz_")]:
        sys.modules.pop(name)


PROBE = b"VALUE = 'from the package'\n"
BROKEN = b"def oops(:\n"


class LoaderTest(unittest.TestCase):
    def setUp(self):
        self.channel = Channel()
        self.tmp = tempfile.TemporaryDirectory()
        self.data = self.tmp.name
        patches = [mock.patch.object(hotfix, "PUBLIC_KEY", PUBLIC),
                   mock.patch.dict(os.environ, {"XXTPLUS_HOTFIX_URL": self.channel.url}),
                   ]
        for p in patches:
            p.start()
            self.addCleanup(p.stop)
        os.environ.pop("XXTPLUS_HOTFIX", None)
        reset_loader()
        self.addCleanup(reset_loader)
        self.addCleanup(self.channel.close)
        self.addCleanup(self.tmp.cleanup)

    def activate(self, **kw):
        hotfix._activated = False
        return hotfix.activate(self.data, **kw)

    def state(self):
        with open(os.path.join(self.data, "hotfix", "state.json"), encoding="utf-8") as f:
            return json.load(f)

    def publish_probe(self, pkg_id=1, files=None, seq=1, **extra):
        pkg, data = make_package(pkg_id, files or {"core/zz_probe.py": PROBE}, **extra)
        self.channel.publish([pkg], seq=seq, datas=[(pkg, data)])
        return pkg, data

    # ---- happy path and the finder

    def test_package_is_used(self):
        self.publish_probe()
        status = self.activate()
        self.assertEqual(status["id"], 1)
        import importlib

        module = importlib.import_module("core.zz_probe")
        self.assertEqual(module.VALUE, "from the package")
        self.assertIn("热更新 #1", hotfix.describe())
        self.assertTrue(os.path.isfile(os.path.join(self.data, "hotfix", "1", "core", "zz_probe.py")))
        self.assertEqual(self.state()["pending"], {"1": 1})

    def test_finder_serves_only_listed_modules(self):
        self.publish_probe()
        self.activate()
        self.assertIsNone(hotfix._finder.find_spec("core.secret"))
        self.assertIsNone(hotfix._finder.find_spec("json"))
        self.assertIsNotNone(hotfix._finder.find_spec("core.zz_probe"))

    def test_once_per_process(self):
        self.publish_probe()
        hotfix.activate(self.data)
        finder = hotfix._finder
        hotfix.activate(self.data)
        self.assertIs(hotfix._finder, finder)
        self.assertEqual(sys.meta_path.count(finder), 1)

    def test_switch_and_env_turn_it_off(self):
        self.publish_probe()
        config = os.path.join(self.data, "config.ini")
        with open(config, "w", encoding="utf-8") as f:
            f.write("[common]\nhot_update = false\n")
        self.assertEqual(self.activate(config_path=config)["id"], 0)
        self.assertEqual(self.channel.requests, [])
        with mock.patch.dict(os.environ, {"XXTPLUS_HOTFIX": "off"}):
            self.assertEqual(self.activate()["id"], 0)
        self.assertEqual(self.channel.requests, [])
        self.assertEqual(self.activate()["id"], 1)

    def test_source_runs_do_not_fetch(self):
        self.publish_probe()
        with mock.patch.dict(os.environ, {"XXTPLUS_HOTFIX_URL": ""}):
            self.assertEqual(self.activate()["id"], 0)
        self.assertEqual(self.channel.requests, [])

    def test_override_url_only_local_or_repo(self):
        with mock.patch.dict(os.environ, {"XXTPLUS_HOTFIX_URL": "https://evil.example/x/"}):
            self.assertEqual(hotfix.channel_url(), hotfix.CHANNEL_URL)
        with mock.patch.dict(os.environ, {"XXTPLUS_HOTFIX_URL": "http://127.0.0.1:9/c"}):
            self.assertEqual(hotfix.channel_url(), "http://127.0.0.1:9/c/")

    # ---- what must be refused

    def test_wrong_signature(self):
        pkg, data = make_package(1, {"core/zz_probe.py": PROBE})
        self.channel.publish([pkg], datas=[(pkg, data)], secret=bytes(32))
        self.assertEqual(self.activate()["id"], 0)

    def test_tampered_payload(self):
        self.publish_probe()
        outer = json.loads(self.channel.files["hotfix.json"])
        outer["payload"] = outer["payload"].replace('"seq":1', '"seq":2')
        self.channel.files["hotfix.json"] = json.dumps(outer).encode()
        self.assertEqual(self.activate()["id"], 0)

    def test_seq_rollback(self):
        self.publish_probe(pkg_id=2, seq=5)
        self.assertEqual(self.activate()["id"], 2)
        reset_loader()
        # an older manifest (seq 4) that still lists a package: ignored, the saved seq-5 one is used
        self.publish_probe(pkg_id=1, seq=4)
        self.assertEqual(self.activate()["id"], 2)
        self.assertEqual(self.state()["seq"], 5)

    def test_package_hash_mismatch(self):
        pkg, data = make_package(1, {"core/zz_probe.py": PROBE})
        self.channel.publish([pkg], datas=[(pkg, data[:-1] + bytes([data[-1] ^ 1]))])
        self.assertEqual(self.activate()["id"], 0)
        self.assertFalse(os.path.exists(os.path.join(self.data, "hotfix", "1")))

    def test_file_hash_mismatch(self):
        pkg, data = make_package(1, {"core/zz_probe.py": PROBE})
        other = make_zip({"core/zz_probe.py": b"VALUE = 'evil'\n"})
        pkg.update(size=len(other), sha256=hotfix.sha256(other))  # zip hash right, file hash wrong
        self.channel.publish([pkg], datas=[(pkg, other)])
        self.assertEqual(self.activate()["id"], 0)

    def test_disallowed_paths(self):
        for path in ("core/hotfix.py", "core/ed25519.py", "core/version.py", "core/__init__.py",
                     "../evil.py", "/abs.py", "ui/controller.py", "api\\base.py", "core/sub/x.py", "main.pyc"):
            self.assertFalse(hotfix.allowed_path(path), path)
        for path in ("main.py", "api/base.py", "core/settings.py"):
            self.assertTrue(hotfix.allowed_path(path), path)
        pkg, data = make_package(1, {"core/hotfix.py": b"x = 1\n"})
        self.channel.publish([pkg], datas=[(pkg, data)])
        self.assertEqual(self.activate()["id"], 0)

    def test_zip_with_extra_or_traversal_entries(self):
        files = {"core/zz_probe.py": PROBE}
        pkg, _ = make_package(1, files)
        evil = make_zip({**files, "../../evil.py": b"x"})
        pkg.update(size=len(evil), sha256=hotfix.sha256(evil))
        self.channel.publish([pkg], datas=[(pkg, evil)])
        self.assertEqual(self.activate()["id"], 0)
        self.assertFalse(os.path.exists(os.path.join(self.data, "evil.py")))
        self.assertFalse(os.path.exists(os.path.join(os.path.dirname(self.data), "evil.py")))

    def test_files_changed_on_disk(self):
        self.publish_probe()
        self.activate()
        reset_loader()
        path = os.path.join(self.data, "hotfix", "1", "core", "zz_probe.py")
        with open(path, "wb") as f:
            f.write(b"VALUE = 'changed'\n")
        self.assertEqual(self.activate()["id"], 1)       # downloaded again
        with open(path, "rb") as f:
            self.assertEqual(f.read(), PROBE)

    def test_version_mismatch(self):
        self.publish_probe(app_min="0.0.1", app_max="0.0.2")
        self.assertEqual(self.activate()["id"], 0)
        self.assertNotIn("xxtplus-hotfix-1.zip", self.channel.requests)

    def test_newest_matching_package(self):
        a, da = make_package(1, {"core/zz_probe.py": PROBE})
        b, db = make_package(2, {"core/zz_probe.py": b"VALUE = 2\n"})
        c, dc = make_package(3, {"core/zz_probe.py": b"VALUE = 3\n"}, app_min="99.0", app_max="99.0")
        self.channel.publish([a, b, c], datas=[(a, da), (b, db), (c, dc)])
        self.assertEqual(self.activate()["id"], 2)

    def test_revoked(self):
        pkg, data = self.publish_probe()
        self.activate()
        reset_loader()
        self.channel.publish([pkg], seq=2, revoked=[1], datas=[(pkg, data)])
        self.assertEqual(self.activate()["id"], 0)
        self.assertFalse(os.path.exists(os.path.join(self.data, "hotfix", "1")))

    def test_offline_uses_saved_manifest(self):
        self.publish_probe()
        self.activate()
        reset_loader()
        self.channel.files.clear()
        self.assertEqual(self.activate()["id"], 1)
        reset_loader()
        # the saved copy is checked again
        with open(os.path.join(self.data, "hotfix", "hotfix.json"), "r+b") as f:
            raw = f.read().replace(b'"seq\\":1', b'"seq\\":7')
            f.seek(0)
            f.write(raw)
        self.assertEqual(self.activate()["id"], 0)

    # ---- going back to the shipped code

    def test_import_failure_falls_back(self):
        self.publish_probe(files={"core/zz_broken.py": b"def oops(:\n"})
        self.assertEqual(self.activate()["id"], 1)
        with self.assertRaises(ModuleNotFoundError):   # no shipped core.zz_broken to go back to
            hotfix.import_task("core.zz_broken")
        self.assertIsNone(hotfix._finder)
        self.assertEqual(hotfix.status()["id"], 0)
        self.assertIn("已停用", hotfix.describe())
        self.assertIn(1, self.state()["bad"])
        self.assertFalse(os.path.exists(os.path.join(self.data, "hotfix", "1")))
        reset_loader()
        self.assertEqual(self.activate()["id"], 0)

    def test_import_failure_without_package_raises(self):
        with self.assertRaises(ModuleNotFoundError):
            hotfix.import_task("core.zz_missing")

    def test_unconfirmed_starts(self):
        self.publish_probe()
        for _ in range(hotfix.MAX_UNCONFIRMED):
            self.assertEqual(self.activate()["id"], 1)
            reset_loader()
        status = self.activate()
        self.assertEqual(status["id"], 0)
        self.assertIn("连续", status["last_fallback"])
        self.assertIn(1, self.state()["bad"])
        reset_loader()
        # still there until main.py has logged it (a course listing in between must not lose it)
        self.assertIn("连续", self.activate(count=False)["last_fallback"])
        hotfix.fallback_reported()
        reset_loader()
        self.assertEqual(self.activate()["last_fallback"], "")   # reported once

    def test_course_listing_does_not_count(self):
        self.publish_probe()
        for _ in range(hotfix.MAX_UNCONFIRMED + 2):
            self.assertEqual(self.activate(count=False)["id"], 1)
            reset_loader()
        self.assertEqual(self.state()["pending"], {})
        self.assertEqual(self.activate()["id"], 1)

    def test_older_package_kept_for_fallback(self):
        a, da = make_package(1, {"core/zz_probe.py": PROBE})
        b, db = make_package(2, {"core/zz_broken.py": BROKEN})
        self.channel.publish([a], datas=[(a, da)])
        self.assertEqual(self.activate()["id"], 1)          # #1 in use
        reset_loader()
        self.channel.publish([a, b], seq=2, datas=[(a, da), (b, db)])
        self.assertEqual(self.activate()["id"], 2)          # #2 arrives; #1 stays on disk
        self.assertTrue(os.path.isdir(os.path.join(self.data, "hotfix", "1")))
        self.channel.requests.clear()
        with self.assertRaises(ModuleNotFoundError):
            hotfix.import_task("core.zz_broken")
        reset_loader()
        self.assertEqual(self.activate()["id"], 1)
        self.assertNotIn("xxtplus-hotfix-1.zip", self.channel.requests)   # #1 was kept on disk
        self.assertIn("#2", hotfix.status()["last_fallback"])

    def test_fallback_reported_once(self):
        self.publish_probe(files={"core/zz_broken.py": BROKEN})
        self.activate()
        with self.assertRaises(ModuleNotFoundError):
            hotfix.import_task("core.zz_broken")
        # this process logs it (main.py) and clears it
        self.assertIn("#1", hotfix.status()["last_fallback"])
        hotfix.fallback_reported()
        reset_loader()
        self.assertEqual(self.activate()["last_fallback"], "")

    def test_fallback_in_other_process_reported_next_run(self):
        self.publish_probe(files={"core/zz_broken.py": BROKEN})
        self.activate(count=False)                 # e.g. --list-courses, which never logs it
        with self.assertRaises(ModuleNotFoundError):
            hotfix.import_task("core.zz_broken")
        reset_loader()
        self.assertIn("导入失败", self.activate()["last_fallback"])

    def test_mark_healthy_and_deliberate_stops(self):
        self.publish_probe()
        for _ in range(hotfix.MAX_UNCONFIRMED + 2):
            self.assertEqual(self.activate()["id"], 1)
            hotfix.mark_healthy()
            reset_loader()
        self.assertEqual(self.state()["pending"], {"1": 0})
        self.activate()

        class Stopped:
            @staticmethod
            def main():
                raise SystemExit(hotfix.EXIT_STOPPED)

        with self.assertRaises(SystemExit):
            hotfix.run_main(Stopped)
        self.assertEqual(self.state()["pending"], {"1": 0})


class ToolTest(unittest.TestCase):
    """packaging/hotfix.py builds what core/hotfix.py accepts."""

    def test_build_and_revoke(self):
        sys.path.insert(0, os.path.join(ROOT, "packaging"))
        try:
            import importlib

            tool = importlib.import_module("hotfix")
        finally:
            sys.path.pop(0)
        self.assertIsNot(tool, hotfix)
        with tempfile.TemporaryDirectory() as out, \
                mock.patch.object(hotfix, "PUBLIC_KEY", PUBLIC), \
                mock.patch.object(tool, "OUT", Path(out)), \
                mock.patch.object(tool, "load_secret", lambda: SECRET), \
                mock.patch.object(tool, "current_manifest", lambda: {"format": 1, "seq": 0, "packages": [], "revoked": []}):
            with contextlib.redirect_stdout(io.StringIO()):
                tool.main(["build", "--note", "test"])
            with open(os.path.join(out, "hotfix.json"), "rb") as f:
                manifest = hotfix.read_manifest(f.read())
            self.assertIsNotNone(manifest)
            pkg = manifest["packages"][0]
            self.assertEqual((manifest["seq"], pkg["id"], pkg["app_min"], pkg["app_max"]),
                             (1, 1, APP_VERSION, APP_VERSION))
            self.assertIn("main.py", pkg["files"])
            self.assertIn("api/base.py", pkg["files"])
            self.assertNotIn("core/hotfix.py", pkg["files"])
            self.assertEqual(hotfix.candidates(manifest, APP_VERSION, set()), [pkg])
            with open(os.path.join(out, pkg["file"]), "rb") as f:
                self.assertEqual(hotfix.sha256(f.read()), pkg["sha256"])
            with mock.patch.object(tool, "current_manifest", lambda: manifest),                     contextlib.redirect_stdout(io.StringIO()):
                tool.main(["revoke", "1"])
            with open(os.path.join(out, "hotfix.json"), "rb") as f:
                revoked = hotfix.read_manifest(f.read())
            self.assertEqual((revoked["seq"], revoked["packages"], revoked["revoked"]), (2, [], [1]))


if __name__ == "__main__":
    unittest.main()


class PackagingTest(unittest.TestCase):
    """Modules imported by name (import_task) are invisible to PyInstaller: app.spec lists them."""

    def test_worker_bundles_task_modules_imported_by_name(self):
        import re

        with open(os.path.join(ROOT, "worker.py"), encoding="utf-8") as f:
            names = re.findall(r'import_task\("([\w.]+)"\)', f.read())
        self.assertIn("main", names)
        self.assertIn("core.courses", names)
        with open(os.path.join(ROOT, "packaging", "app.spec"), encoding="utf-8") as f:
            spec = f.read()
        self.assertIn('hiddenimports=["api.captcha", "ddddocr"] + TASK_MODULES', spec)
        self.assertIn('TASK_MODULES = ["main", "ui.advanced", "ui.cloudmodels"]', spec)
        for name in names:
            self.assertTrue(name == "main" or name.split(".")[0] in ("api", "core"), name)
