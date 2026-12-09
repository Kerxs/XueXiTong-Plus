"""Write rust/crates/xxt-core/resource/{schema,providers}.json from ui/advanced.py and ui/cloudmodels.py.

The Rust app keeps the same settings form and provider list as the Python one; run this after
changing either Python file (or edit the JSON directly once the Python app is retired).
1.3.6 wording: 自动更新任务代码 -> 自动更新任务规则 (signed rules pack, rust/crates/xxt-core/src/rules.rs).
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from ui import advanced, cloudmodels  # noqa: E402

groups = json.loads(json.dumps(advanced.GROUPS, ensure_ascii=False))
for g in groups:
    for f in g["fields"]:
        if f["id"] == "common.hot_update":
            f["label"] = "自动更新任务规则"
            f["hint"] = "学习通接口变化时，不用重装就能拿到修复；只接受开发者签名的规则"
        if f["type"] == "localmodels":
            f["hint"] = "电脑：检测本机运行的模型；手机：检测局域网里的模型服务"
schema = {
    "groups": groups,
    "answer_modes": advanced.ANSWER_MODES,
    "more_ai": sorted(advanced.MORE_AI),
    "display_only": list(advanced.DISPLAY_ONLY),
}
providers = {"providers": cloudmodels.PROVIDERS, "regions": cloudmodels.REGIONS}
out = ROOT / "rust" / "crates" / "xxt-core" / "resource"
(out / "schema.json").write_text(json.dumps(schema, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
(out / "providers.json").write_text(json.dumps(providers, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
print("ok", sum(len(g["fields"]) for g in groups), "fields,", len(cloudmodels.PROVIDERS), "providers")
