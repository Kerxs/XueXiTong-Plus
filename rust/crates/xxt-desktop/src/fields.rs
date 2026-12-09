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

// ---------- keeping the rows on screen while the values change ----------
//
// The form rows live in one model that is updated in place. Replacing the whole model on every key
// press (as before) recreated every row, so the text field being typed in lost focus after one
// character (most visible in API Key: it also brings the model list in and out).

/// One change to the rows on screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// Update the row in place (the row and its text field stay).
    Set(usize, usize),
    /// Add the new row `.1` at `.0`.
    Insert(usize, usize),
    Remove(usize),
}

fn key(r: &SettingField) -> (String, String, String) {
    let label = if r.id.is_empty() { r.label.to_string() } else { String::new() };
    (r.id.to_string(), r.kind.to_string(), label)
}

fn same(a: &SettingField, b: &SettingField) -> bool {
    use slint::Model;
    let opts = |m: &ModelRc<Choice>| m.iter().map(|c| (c.value, c.label)).collect::<Vec<_>>();
    a.id == b.id
        && a.kind == b.kind
        && a.label == b.label
        && a.hint == b.hint
        && a.value == b.value
        && a.value_label == b.value_label
        && a.minimum == b.minimum
        && a.maximum == b.maximum
        && a.step == b.step
        && a.decimals == b.decimals
        && a.suffix == b.suffix
        && a.on == b.on
        && a.number == b.number
        && opts(&a.options) == opts(&b.options)
}

/// How to turn the rows `old` into `new` (indexes of `new` in the ops). `editing` is the field the
/// user is typing in: its row is only updated in place. Another row whose value changed is replaced,
/// so its control shows the new value (a text field the user typed in no longer follows `f.value`).
pub fn sync_plan(old: &[SettingField], new: &[SettingField], editing: &str) -> Vec<Op> {
    let mut cur: Vec<(String, String, String)> = old.iter().map(key).collect();
    let mut rows: Vec<&SettingField> = old.iter().collect();
    let mut ops = Vec::new();
    let mut i = 0;
    for (n, row) in new.iter().enumerate() {
        let k = key(row);
        let ahead: Vec<_> = new[n..].iter().map(key).collect();
        while i < cur.len() && !ahead.contains(&cur[i]) {
            ops.push(Op::Remove(i));
            cur.remove(i);
            rows.remove(i);
        }
        if i < cur.len() && cur[i] == k {
            if !same(rows[i], row) {
                if rows[i].value != row.value && row.id.as_str() != editing {
                    ops.push(Op::Remove(i));
                    ops.push(Op::Insert(i, n));
                } else {
                    ops.push(Op::Set(i, n));
                }
            }
        } else {
            ops.push(Op::Insert(i, n));
            cur.insert(i, k);
            rows.insert(i, row);
        }
        i += 1;
    }
    while cur.len() > i {
        ops.push(Op::Remove(i));
        cur.pop();
    }
    ops
}

/// Brings `model` to `new` with the fewest row changes (see `sync_plan`).
pub fn sync(model: &VecModel<SettingField>, new: Vec<SettingField>, editing: &str) {
    use slint::Model;
    let old: Vec<SettingField> = model.iter().collect();
    for op in sync_plan(&old, &new, editing) {
        match op {
            Op::Set(i, n) => model.set_row_data(i, new[n].clone()),
            Op::Insert(i, n) => model.insert(i, new[n].clone()),
            Op::Remove(i) => {
                model.remove(i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    fn row(id: &str, kind: &str, value: &str) -> SettingField {
        SettingField {
            id: id.into(),
            kind: kind.into(),
            value: value.into(),
            ..Default::default()
        }
    }

    fn ai(key: &str, models: bool) -> Vec<SettingField> {
        let mut v = vec![
            row("tiku.endpoint", "aiprovider", "https://api.deepseek.com"),
            row("tiku.key", "secret", key),
        ];
        if models {
            v.push(row("tiku.model", "modelpicker", ""));
        }
        v.push(row("tiku.test", "aitest", ""));
        v
    }

    #[test]
    fn typing_keeps_the_row_being_typed_in() {
        let ops = sync_plan(&ai("s", false), &ai("sk", false), "tiku.key");
        assert_eq!(ops, vec![Op::Set(1, 1)]);
    }

    #[test]
    fn the_model_list_coming_and_going_leaves_the_key_row() {
        let ops = sync_plan(&ai("sk", false), &ai("sk-1", true), "tiku.key");
        assert_eq!(ops, vec![Op::Set(1, 1), Op::Insert(2, 2)]);
        let ops = sync_plan(&ai("sk-1", true), &ai("sk-12", false), "tiku.key");
        assert_eq!(ops, vec![Op::Set(1, 1), Op::Remove(2)]);
    }

    #[test]
    fn a_value_changed_elsewhere_rebuilds_its_row() {
        let old = vec![row("tiku.key", "secret", "sk"), row("tiku.model", "text", "typed")];
        let new = vec![row("tiku.key", "secret", "sk"), row("tiku.model", "text", "deepseek-chat")];
        assert_eq!(sync_plan(&old, &new, ""), vec![Op::Remove(1), Op::Insert(1, 1)]);
    }

    #[test]
    fn nothing_changed_nothing_to_do() {
        assert!(sync_plan(&ai("sk", true), &ai("sk", true), "").is_empty());
    }

    #[test]
    fn sync_ends_with_the_new_rows() {
        let cases = [
            (ai("a", false), ai("ab", true), "tiku.key"),
            (ai("ab", true), vec![row("x", "switch", "true")], ""),
            (vec![], ai("a", true), ""),
            (
                vec![row("b", "text", "1"), row("a", "text", "1")],
                vec![row("a", "text", "2"), row("b", "text", "1")],
                "",
            ),
        ];
        for (old, new, editing) in cases {
            let model = VecModel::from(old);
            sync(&model, new.clone(), editing);
            let got: Vec<SettingField> = model.iter().collect();
            assert_eq!(got.len(), new.len());
            for (g, n) in got.iter().zip(&new) {
                assert!(same(g, n), "{g:?} != {n:?}");
            }
        }
    }
}
