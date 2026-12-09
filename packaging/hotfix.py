"""Build, sign and revoke hot-update packages of the task code (core/hotfix.py). Developer only.

    .venv\\Scripts\\python packaging\\hotfix.py genkey              # once: private key + public key
    .venv\\Scripts\\python packaging\\hotfix.py build [--app 1.3.5]  # package the current task code
    .venv\\Scripts\\python packaging\\hotfix.py revoke <id>
    .venv\\Scripts\\python packaging\\hotfix.py publish             # prints the gh commands

The private key is %USERPROFILE%\\.xxtplus\\hotfix.key (override: XXTPLUS_HOTFIX_KEY), never in the
repository. Back it up: without it no package can be signed until an app release ships a new
public key (core/hotfix.PUBLIC_KEY).

Output goes to .build/hotfix/: hotfix.json (the signed manifest) and xxtplus-hotfix-<id>.zip. The
current manifest is downloaded from the channel (or read from .build/hotfix/hotfix.json) so ids and
seq keep going up. Uploading is a separate, deliberate step (publish prints the commands).

1.3.6 and later (Rust) take a signed rules pack instead of code (rust/crates/xxt-core/src/rules.rs):

    .venv\\Scripts\\python packaging\\hotfix.py rules build pack.json [--app 1.3.6] --note "…"
    .venv\\Scripts\\python packaging\\hotfix.py rules revoke <id>
    .venv\\Scripts\\python packaging\\hotfix.py rules publish

pack.json is {"values": {...}}: only keys of the built-in rust/crates/xxt-core/resource/rules.json
with the same JSON type are used. Output: .build/rules/ (rules-manifest.json, xxtplus-rules-<id>.json),
signed with the same key and uploaded to the same release; old versions never read these files.
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))

from core import ed25519, hotfix  # noqa: E402
from core.version import APP_VERSION  # noqa: E402

OUT = ROOT / ".build" / "hotfix"
TAG = "hotfix-channel"


def key_path() -> Path:
    return Path(os.environ.get("XXTPLUS_HOTFIX_KEY") or Path.home() / ".xxtplus" / "hotfix.key")


def load_secret() -> bytes:
    path = key_path()
    if not path.is_file():
        sys.exit(f"没有私钥 {path}：先运行 genkey")
    secret = bytes.fromhex(path.read_text(encoding="ascii").strip())
    if ed25519.public_key(secret) != hotfix.PUBLIC_KEY:
        sys.exit("私钥和 core/hotfix.PUBLIC_KEY 不匹配：应用不会接受这个私钥签的包")
    return secret


def task_files() -> dict[str, bytes]:
    files = {}
    for pattern in ("main.py", "api/*.py", "core/*.py"):
        for path in sorted(ROOT.glob(pattern)):
            rel = path.relative_to(ROOT).as_posix()
            if hotfix.allowed_path(rel):
                files[rel] = path.read_bytes()
    return files


def current_manifest() -> dict:
    """The channel's manifest (signature checked), else the last one built here, else a new one."""
    raw = None
    try:
        raw = hotfix._get(hotfix.CHANNEL_URL + "hotfix.json", 15, 256 * 1024)
    except Exception as exc:  # noqa: BLE001 - not created yet (404) or offline
        local = OUT / "hotfix.json"
        raw = local.read_bytes() if local.is_file() else None
        print(f"读不到渠道上的清单（{exc}），改用{'本机上次的' if raw else '新的'}清单")
    if raw is not None:
        manifest = hotfix.read_manifest(raw)
        if manifest is None:
            sys.exit("现有清单验签失败，拒绝在它上面继续")
        return manifest
    return {"format": hotfix.FORMAT, "seq": 0, "packages": [], "revoked": []}


def write(manifest: dict, secret: bytes) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    signed = hotfix.sign_manifest(secret, manifest)
    (OUT / "hotfix.json").write_text(json.dumps(signed, ensure_ascii=False, indent=1), encoding="utf-8")
    if hotfix.read_manifest((OUT / "hotfix.json").read_bytes()) != manifest:
        sys.exit("写出的清单验签不通过：私钥和 core/hotfix.PUBLIC_KEY 不一致？")


def build_zip(files: dict[str, bytes]) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        for rel, data in files.items():
            info = zipfile.ZipInfo(rel, date_time=(2020, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, data)
    return buf.getvalue()


def cmd_genkey(_args) -> None:
    path = key_path()
    if path.exists():
        sys.exit(f"{path} 已存在，不覆盖")
    secret = ed25519.new_secret()
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(secret.hex(), encoding="ascii")
    print(f"私钥已保存到 {path}（请另外备份，不要放进仓库）")
    print(f"公钥（写进 core/hotfix.PUBLIC_KEY）：{ed25519.public_key(secret).hex()}")


def cmd_build(args) -> None:
    secret = load_secret()
    manifest = current_manifest()
    files = task_files()
    data = build_zip(files)
    if len(data) > hotfix.MAX_PACKAGE:
        sys.exit("代码包超过上限")
    new_id = max([p["id"] for p in manifest["packages"]] + list(manifest["revoked"]) + [0]) + 1
    pkg = {
        "id": new_id, "app_min": args.app_min or args.app, "app_max": args.app,
        "file": f"xxtplus-hotfix-{new_id}.zip", "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "files": {rel: hashlib.sha256(content).hexdigest() for rel, content in files.items()},
        "note": args.note or "",
    }
    manifest["packages"].append(pkg)
    manifest["seq"] += 1
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / pkg["file"]).write_bytes(data)
    write(manifest, secret)
    print(f"代码包 #{new_id}：{len(files)} 个文件，{len(data) / 1024:.0f} KB，适用 {pkg['app_min']} – {pkg['app_max']}")
    print(f"输出：{OUT}")


def cmd_revoke(args) -> None:
    secret = load_secret()
    manifest = current_manifest()
    before = len(manifest["packages"])
    manifest["packages"] = [p for p in manifest["packages"] if p["id"] != args.id]
    if len(manifest["packages"]) == before:
        sys.exit(f"清单里没有 #{args.id}")
    manifest["revoked"] = sorted(set(manifest["revoked"]) | {args.id})
    manifest["seq"] += 1
    write(manifest, secret)
    print(f"已撤回 #{args.id}（seq {manifest['seq']}）；上传新的 hotfix.json 后生效")


def cmd_publish(_args) -> None:
    manifest = hotfix.read_manifest((OUT / "hotfix.json").read_bytes())
    if manifest is None:
        sys.exit("没有签好的清单：先 build 或 revoke")
    files = [str(OUT / "hotfix.json")] + [str(OUT / p["file"]) for p in manifest["packages"]
                                           if (OUT / p["file"]).is_file()]
    print("# 第一次（渠道还不存在时）：")
    print(f'gh release create {TAG} -R {hotfix.REPO} --prerelease --title "任务代码更新渠道" '
          f'--notes "应用自动下载的任务代码更新，不用手动下载。"')
    print("# 上传（覆盖同名文件）：")
    print(f"gh release upload {TAG} -R {hotfix.REPO} --clobber " + " ".join(f'"{f}"' for f in files))


RULES_OUT = ROOT / ".build" / "rules"
RULES_DEFAULTS = ROOT / "rust" / "crates" / "xxt-core" / "resource" / "rules.json"
RULES_MANIFEST = "rules-manifest.json"
RULES_MAX = 256 * 1024


def rules_manifest() -> dict:
    """The channel's rules manifest (signature checked), else the last one built here, else a new one."""
    raw = None
    try:
        raw = hotfix._get(hotfix.CHANNEL_URL + RULES_MANIFEST, 15, 256 * 1024)
    except Exception as exc:  # noqa: BLE001 - not created yet (404) or offline
        local = RULES_OUT / RULES_MANIFEST
        raw = local.read_bytes() if local.is_file() else None
        print(f"读不到渠道上的规则清单（{exc}），改用{'本机上次的' if raw else '新的'}清单")
    if raw is not None:
        manifest = hotfix.read_manifest(raw)
        if manifest is None:
            sys.exit("现有规则清单验签失败，拒绝在它上面继续")
        return manifest
    return {"format": 1, "seq": 0, "packages": [], "revoked": []}


def write_rules(manifest: dict, secret: bytes) -> None:
    RULES_OUT.mkdir(parents=True, exist_ok=True)
    path = RULES_OUT / RULES_MANIFEST
    path.write_text(json.dumps(hotfix.sign_manifest(secret, manifest), ensure_ascii=False, indent=1), encoding="utf-8")
    if hotfix.read_manifest(path.read_bytes()) != manifest:
        sys.exit("写出的规则清单验签不通过")


def check_rules(values: dict) -> list[str]:
    """Keys the app would ignore: not in the built-in set, or a different JSON type."""
    defaults = json.loads(RULES_DEFAULTS.read_text(encoding="utf-8"))
    kind = lambda v: "number" if isinstance(v, (int, float)) and not isinstance(v, bool) else type(v).__name__  # noqa: E731
    return [k for k, v in values.items() if k not in defaults or kind(v) != kind(defaults[k])]


def cmd_rules_build(args) -> None:
    secret = load_secret()
    values = json.loads(Path(args.pack).read_text(encoding="utf-8")).get("values")
    if not isinstance(values, dict) or not values:
        sys.exit("规则包要写成 {\"values\": {...}}")
    ignored = check_rules(values)
    if ignored:
        sys.exit("这些键应用不会用（内置规则里没有，或类型不同）：" + "、".join(ignored))
    data = json.dumps({"values": values}, ensure_ascii=False, sort_keys=True, indent=1).encode("utf-8")
    if len(data) > RULES_MAX:
        sys.exit("规则包超过上限")
    manifest = rules_manifest()
    new_id = max([p["id"] for p in manifest["packages"]] + list(manifest["revoked"]) + [0]) + 1
    pkg = {"id": new_id, "app_min": args.app_min or args.app, "app_max": args.app,
           "file": f"xxtplus-rules-{new_id}.json", "size": len(data),
           "sha256": hashlib.sha256(data).hexdigest(), "note": args.note or ""}
    manifest["packages"].append(pkg)
    manifest["seq"] += 1
    RULES_OUT.mkdir(parents=True, exist_ok=True)
    (RULES_OUT / pkg["file"]).write_bytes(data)
    write_rules(manifest, secret)
    print(f"规则包 #{new_id}：{len(values)} 项，适用 {pkg['app_min']} – {pkg['app_max']}；输出：{RULES_OUT}")


def cmd_rules_revoke(args) -> None:
    secret = load_secret()
    manifest = rules_manifest()
    before = len(manifest["packages"])
    manifest["packages"] = [p for p in manifest["packages"] if p["id"] != args.id]
    if len(manifest["packages"]) == before:
        sys.exit(f"规则清单里没有 #{args.id}")
    manifest["revoked"] = sorted(set(manifest["revoked"]) | {args.id})
    manifest["seq"] += 1
    write_rules(manifest, secret)
    print(f"已撤回规则包 #{args.id}（seq {manifest['seq']}）；上传新的 {RULES_MANIFEST} 后生效")


def cmd_rules_publish(_args) -> None:
    manifest = hotfix.read_manifest((RULES_OUT / RULES_MANIFEST).read_bytes())
    if manifest is None:
        sys.exit("没有签好的规则清单：先 rules build 或 rules revoke")
    files = [str(RULES_OUT / RULES_MANIFEST)] + [str(RULES_OUT / p["file"]) for p in manifest["packages"]
                                                 if (RULES_OUT / p["file"]).is_file()]
    print("# 上传（覆盖同名文件；渠道与旧版代码包相同）：")
    print(f"gh release upload {TAG} -R {hotfix.REPO} --clobber " + " ".join(f'"{f}"' for f in files))


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description="任务代码热更新包")
    sub = parser.add_subparsers(dest="cmd", required=True)
    sub.add_parser("genkey").set_defaults(fn=cmd_genkey)
    b = sub.add_parser("build")
    b.add_argument("--app", default=APP_VERSION, help="适用的应用版本（最高）")
    b.add_argument("--app-min", default="", help="适用的最低应用版本，默认同 --app")
    b.add_argument("--note", default="", help="这个包修了什么（只给自己看）")
    b.set_defaults(fn=cmd_build)
    r = sub.add_parser("revoke")
    r.add_argument("id", type=int)
    r.set_defaults(fn=cmd_revoke)
    sub.add_parser("publish").set_defaults(fn=cmd_publish)
    rules = sub.add_parser("rules", help="1.3.6 起的签名规则包").add_subparsers(dest="rules_cmd", required=True)
    rb = rules.add_parser("build")
    rb.add_argument("pack", help="规则包 JSON：{\"values\": {...}}")
    rb.add_argument("--app", default=APP_VERSION, help="适用的应用版本（最高）")
    rb.add_argument("--app-min", default="", help="适用的最低应用版本，默认同 --app")
    rb.add_argument("--note", default="", help="这个包改了什么（只给自己看）")
    rb.set_defaults(fn=cmd_rules_build)
    rr = rules.add_parser("revoke")
    rr.add_argument("id", type=int)
    rr.set_defaults(fn=cmd_rules_revoke)
    rules.add_parser("publish").set_defaults(fn=cmd_rules_publish)
    args = parser.parse_args(argv)
    args.fn(args)


if __name__ == "__main__":
    main()
