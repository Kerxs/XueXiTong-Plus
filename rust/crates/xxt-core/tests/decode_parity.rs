//! The Rust decoders must return what the Python ones did (fixtures from tools/gen_decode_fixtures.py).

use serde_json::{json, Value};
use xxt_core::decode;

fn obj_list(v: Vec<decode::Obj>) -> Value {
    Value::Array(v.into_iter().map(Value::Object).collect())
}

#[test]
fn decoders_match_python() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/decode.json")).unwrap();
    for (i, case) in cases.iter().enumerate() {
        let input = case["input"].as_str().unwrap();
        let got = match case["fn"].as_str().unwrap() {
            "course_list" => obj_list(decode::decode_course_list(input)),
            "course_folder" => Value::Array(
                decode::decode_course_folder(input)
                    .into_iter()
                    .map(|(id, r)| json!({"id": id, "rename": r}))
                    .collect(),
            ),
            "course_point" => {
                let cp = decode::decode_course_point(input);
                json!({"hasLocked": cp.has_locked, "points": obj_list(cp.points)})
            }
            "course_card" => {
                let r = decode::decode_course_card(input);
                json!({"jobs": obj_list(r.jobs), "info": Value::Object(r.info)})
            }
            "questions" => {
                let f = decode::decode_questions_info(input).unwrap();
                let fields: serde_json::Map<String, Value> = f.fields.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
                json!({
                    "fields": fields,
                    "questions": f.questions.iter().map(|q| q.to_json()).collect::<Vec<_>>(),
                    "answerwqbid": f.answerwqbid(),
                })
            }
            other => panic!("unknown fn {other}"),
        };
        assert_eq!(got, case["expected"], "case {i} ({})", case["fn"]);
    }
}

#[test]
fn font_hash_matches_python() {
    let fx: Value = serde_json::from_str(include_str!("fixtures/font.json")).unwrap();
    let map = xxt_core::font::font_to_map(include_bytes!("fixtures/font.ttf")).unwrap();
    let got: serde_json::Map<String, Value> = map.into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut want = fx["map"].as_object().unwrap().clone();
    want.sort_keys();
    let mut got = got;
    got.sort_keys();
    assert_eq!(Value::Object(got), Value::Object(want));
    assert_eq!(
        xxt_core::font::decrypt(&Default::default(), "⼈⼝⻢abc"),
        fx["kx"].as_str().unwrap()
    );
}
