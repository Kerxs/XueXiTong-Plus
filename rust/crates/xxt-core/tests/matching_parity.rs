//! Answer matching must agree with the Python helpers (fixtures from tools/gen_matching_fixtures.py).

use serde_json::{json, Value};
use xxt_core::matching as m;

fn fx() -> Value {
    serde_json::from_str(include_str!("fixtures/matching.json")).unwrap()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

#[test]
fn ratio_matches_difflib() {
    for c in fx()["ratio"].as_array().unwrap() {
        let a: Vec<char> = s(&c[0]).chars().collect();
        let b: Vec<char> = s(&c[1]).chars().collect();
        let want = c[2].as_f64().unwrap();
        assert!(
            (m::ratio(&a, &b) - want).abs() < 1e-12,
            "{:?} {:?}: {} vs {want}",
            c[0],
            c[1],
            m::ratio(&a, &b)
        );
    }
}

#[test]
fn text_helpers_match() {
    let f = fx();
    let options: Vec<String> = f["options"].as_array().unwrap().iter().map(|v| s(v).to_string()).collect();
    for c in f["best"].as_array().unwrap() {
        assert_eq!(m::best_option_by_similarity(s(&c[0]), &options, 0.8), s(&c[1]), "best {:?}", c[0]);
    }
    for c in f["best_cases"].as_array().unwrap() {
        let options: Vec<String> = c[1].as_array().unwrap().iter().map(|v| s(v).to_string()).collect();
        assert_eq!(m::best_option_by_similarity(s(&c[0]), &options, 0.8), s(&c[2]), "best {:?}", c[0]);
    }
    for c in f["normalize_text"].as_array().unwrap() {
        assert_eq!(m::normalize_text(s(&c[0])), s(&c[1]));
    }
    for c in f["normalize_chars"].as_array().unwrap() {
        assert_eq!(m::normalize_chars(s(&c[0])), s(&c[1]));
    }
    for c in f["subseq"].as_array().unwrap() {
        assert_eq!(m::is_subsequence(s(&c[0]), s(&c[1])), c[2].as_bool().unwrap(), "{c:?}");
    }
    for c in f["cut"].as_array().unwrap() {
        assert_eq!(json!(m::cut(s(&c[0]))), c[1], "cut {:?}", c[0]);
    }
    for c in f["clean"].as_array().unwrap() {
        assert_eq!(json!(m::clean_res(&[s(&c[0]).to_string()])), c[1]);
    }
    let tl = vec!["yes!".to_string()];
    let fl = vec!["nope".to_string()];
    for c in f["check"].as_array().unwrap() {
        assert_eq!(
            m::check_answer(s(&c[0]), s(&c[1]), &tl, &fl, false),
            c[2].as_bool().unwrap(),
            "{c:?}"
        );
    }
    for c in f["norm_answer"].as_array().unwrap() {
        assert_eq!(m::normalize_answer_text(s(&c[0])), s(&c[1]), "{c:?}");
    }
}

#[test]
fn result_pages_match() {
    let f = fx();
    let got: Vec<Value> = m::parse_work_record_list(s(&f["record_list_html"]))
        .into_iter()
        .map(|(t, sc)| json!([t, sc]))
        .collect();
    assert_eq!(Value::Array(got), f["record_list"]);
    for c in f["detail"].as_array().unwrap() {
        let got: Vec<Value> = m::parse_work_record_detail(s(&c[0]))
            .into_iter()
            .map(|q| {
                json!({"id": q.id, "title": q.title, "type_label": q.type_label, "my_answer": q.my_answer,
                "correct_answer": q.correct_answer, "correct": q.correct, "parse_ok": q.parse_ok})
            })
            .collect();
        assert_eq!(Value::Array(got), c[1]);
    }
}
