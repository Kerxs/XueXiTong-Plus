//! Settings form rows from the shared schema (AdvancedOptions.qml): which fields of a group are
//! shown for the current values, in the shape the Slint `FieldRow` draws.

use crate::{Choice, MenuEntry, ProviderPick, SettingField};
use serde_json::Value;
use slint::{ModelRc, SharedString, VecModel};
use xxt_core::schema::{self, Values};

fn s(v: &Value, k: &str) -> String {
    v.get(k).map(xxt_core::util::py_str).unwrap_or_default()
}

fn f32_of(v: &Value, k: &str, d: f32) -> f32 {
    v.get(k).and_then(Value::as_f64).map(|x| x as f32).unwrap_or(d)
}

pub fn menu() -> Vec<MenuEntry> {
    let item = |id: &str, title: &str, icon: &str| MenuEntry {
        id: id.into(),
        title: title.into(),
        icon: icon.into(),
        heading: false,
    };
    let heading = |t: &str| MenuEntry {
        id: SharedString::new(),
        title: t.into(),
        icon: SharedString::new(),
        heading: true,
    };
    let mut out = vec![
        heading("账号与运行"),
        item("account", "账号", "\u{e77b}"),
        item("run", "运行", "\u{e9f5}"),
        item("count", "章节学习次数", "\u{e8ef}"),
        heading("任务"),
    ];
    for g in schema::groups() {
        out.push(item(&s(g, "id"), &s(g, "title"), &s(g, "icon")));
    }
    out.push(heading("应用"));
    out.push(item("look", "外观与动画", "\u{e790}"));
    out.push(item("data", "数据与隐私", "\u{e72e}"));
    out.push(item("about", "关于", "\u{e946}"));
    out
}

pub fn group_ids() -> Vec<String> {
    schema::groups().iter().map(|g| s(g, "id")).collect()
}

fn more_ids() -> Vec<String> {
    schema::SCHEMA["more_ai"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

fn choices(v: &Value) -> Vec<Choice> {
    v.get("options")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|o| Choice {
                    value: s(o, "value").into(),
                    label: s(o, "label").into(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The rows of one group (`only`) or of several, for the current values.
pub fn rows(groups: &[&str], values: &Values, more_open: bool) -> Vec<SettingField> {
    let more = more_ids();
    let mut out = Vec::new();
    for g in schema::groups() {
        if !groups.contains(&s(g, "id").as_str()) {
            continue;
        }
        for f in g["fields"].as_array().into_iter().flatten() {
            let kind = s(f, "type");
            let id = s(f, "id");
            if kind == "hidden" {
                continue;
            }
            if let Some(show) = f.get("show") {
                if !schema::shown(show, values) {
                    continue;
                }
            }
            let is_more = f.get("more").and_then(Value::as_bool).unwrap_or(false) || more.contains(&id);
            if is_more && !more_open {
                continue;
            }
            // 硅基流动 is only for people already using it (legacy)
            let value = values.get(&id).cloned().unwrap_or_default();
            let opts = choices(f);
            let mut value_label = opts
                .iter()
                .find(|c| c.value.as_str() == value)
                .map(|c| c.label.to_string())
                .unwrap_or_default();
            if kind == "providers" {
                value_label = schema::answer_mode(&value).to_string();
            }
            let number = value
                .trim()
                .parse::<f32>()
                .unwrap_or_else(|_| s(f, "default").parse().unwrap_or(0.0));
            out.push(SettingField {
                id: id.clone().into(),
                kind: kind.clone().into(),
                label: s(f, "label").into(),
                hint: s(f, "hint").into(),
                value: value.clone().into(),
                value_label: value_label.into(),
                options: ModelRc::new(VecModel::from(opts)),
                minimum: f32_of(f, "min", 0.0),
                maximum: f32_of(f, "max", 100.0),
                step: f32_of(f, "step", 1.0),
                decimals: f.get("decimals").and_then(Value::as_i64).unwrap_or(0) as i32,
                suffix: s(f, "suffix").into(),
                on: value.trim().eq_ignore_ascii_case("true"),
                number,
            });
        }
    }
    out
}

/// The 答题方式 list: every answer source of the current mode, numbered in query order.
pub fn provider_picks(values: &Values) -> Vec<ProviderPick> {
    let current = values.get("tiku.provider").cloned().unwrap_or_default();
    let picked: Vec<String> = current.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let mode = schema::answer_mode(&current);
    let options = schema::groups()
        .iter()
        .flat_map(|g| g["fields"].as_array().cloned().unwrap_or_default())
        .find(|f| f["id"] == "tiku.provider")
        .and_then(|f| f["options"].as_array().cloned())
        .unwrap_or_default();
    options
        .iter()
        .filter(|o| {
            let kind = s(o, "kind");
            let value = s(o, "value");
            let wanted = match mode {
                "tiku" => kind == "tiku",
                "ai" => kind == "ai",
                "both" => true,
                _ => false,
            };
            // legacy sources only for people who use them
            let legacy = o.get("legacy").and_then(Value::as_bool).unwrap_or(false);
            wanted && (!legacy || picked.contains(&value))
                // with only AI 大模型 to choose from there is nothing to pick
                && !(mode == "ai" && value == "AI" && !options.iter().any(|x| s(x, "kind") == "ai" && s(x, "value") != "AI" && (picked.contains(&s(x, "value")) || !x.get("legacy").and_then(Value::as_bool).unwrap_or(false))))
        })
        .map(|o| {
            let value = s(o, "value");
            let order = picked.iter().position(|p| *p == value).map(|i| i as i32 + 1).unwrap_or(0);
            ProviderPick { value: value.into(), label: s(o, "label").into(), hint: s(o, "hint").into(), order }
        })
        .collect()
}
