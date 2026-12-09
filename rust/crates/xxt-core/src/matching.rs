//! Answer matching (api/base.py helpers + api/answer_check.py): turning an answer text into the
//! option letters / true-false the form wants, and reading 章节检测 result pages.

use once_cell::sync::Lazy;
use rand::seq::{IndexedRandom, SliceRandom};
use rand::Rng;
use regex::Regex;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

macro_rules! re {
    ($name:ident, $s:expr) => {
        static $name: Lazy<Regex> = Lazy::new(|| Regex::new($s).unwrap());
    };
}

// ------------------------------------------------------------------ difflib

/// `difflib.SequenceMatcher(None, a, b).ratio()`, same algorithm (autojunk included).
pub fn ratio(a: &[char], b: &[char]) -> f64 {
    let total = a.len() + b.len();
    if total == 0 {
        return 1.0;
    }
    2.0 * matching_chars(a, b) as f64 / total as f64
}

fn matching_chars(a: &[char], b: &[char]) -> usize {
    let n = b.len();
    let mut b2j: HashMap<char, Vec<usize>> = HashMap::new();
    for (j, c) in b.iter().enumerate() {
        b2j.entry(*c).or_default().push(j);
    }
    if n >= 200 {
        let ntest = n / 100 + 1;
        b2j.retain(|_, v| v.len() <= ntest);
    }
    let longest = |alo: usize, ahi: usize, blo: usize, bhi: usize| -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
        let mut j2len: HashMap<usize, usize> = HashMap::new();
        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(js) = b2j.get(&a[i]) {
                for &j in js {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = j.checked_sub(1).and_then(|p| j2len.get(&p)).copied().unwrap_or(0) + 1;
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        while besti > alo && bestj > blo && a[besti - 1] == b[bestj - 1] {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi && bestj + bestsize < bhi && a[besti + bestsize] == b[bestj + bestsize] {
            bestsize += 1;
        }
        (besti, bestj, bestsize)
    };
    let mut queue = vec![(0usize, a.len(), 0usize, n)];
    let mut total = 0;
    while let Some((alo, ahi, blo, bhi)) = queue.pop() {
        let (i, j, k) = longest(alo, ahi, blo, bhi);
        if k > 0 {
            total += k;
            if alo < i && blo < j {
                queue.push((alo, i, blo, j));
            }
            if i + k < ahi && j + k < bhi {
                queue.push((i + k, ahi, j + k, bhi));
            }
        }
    }
    total
}

// ------------------------------------------------------------------ normalisation

static RADICALS: Lazy<HashMap<char, char>> = Lazy::new(|| {
    let pairs = "⻛风⻔门⻋车⻢马⻣骨⻝食⻜飞⻥鱼⻦鸟⻓长⻅见⻆角⻚页⻨麦⻩黄⻬齐⻮齿⻯龙⻰龟⻊足⻁虎⻄西⻉贝⻈讠\
⻑镸⻒镸⻙韦⻗雨⻘青⻤鬼⻧卤⻪黾⻫齐⻭齿⻱龟⺁厂⺇几⺈刀⺊卜⺌小⺍小⺏尢⺒巳⺓幺⺛旡⺝月⺟母⺠民⺣火⺦丬⺨犭⺩王⺫目\
⺬示⺭礻⺮竹⺶羊⺷羊⺸羊⺻聿⺼肉⻃襾⻌辶⻍辶⻎辶⻏阝⻖阝⻟饣";
    let cs: Vec<char> = pairs.chars().collect();
    cs.chunks(2).map(|p| (p[0], p[1])).collect()
});

/// Ordinary characters for disguised ones (radicals, full-width forms).
pub fn normalize_chars(text: &str) -> String {
    let t: String = text.chars().map(|c| *RADICALS.get(&c).unwrap_or(&c)).collect();
    t.nfkc().collect()
}

re!(LEAD_LETTER, r"^[A-Za-z]\s*[.、:：)?）]?\s*");
re!(SPACES, r"\s+");
re!(PUNCT, r#"[，。！？；：,.!?;:()（）\[\]【】"“”‘’\-_/\\|]"#);

pub fn normalize_text(text: &str) -> String {
    let n = normalize_chars(text);
    let n = LEAD_LETTER.replace(&n, "");
    let n = SPACES.replace_all(&n, "");
    let n = PUNCT.replace_all(&n, "");
    n.to_lowercase()
}

pub fn get_option_text(option: &str) -> String {
    LEAD_LETTER.replace(option, "").trim().to_string()
}

pub fn best_option_by_similarity(target: &str, options: &[String], threshold: f64) -> String {
    if target.is_empty() || options.is_empty() {
        return String::new();
    }
    let tn: Vec<char> = normalize_text(target).chars().collect();
    if tn.is_empty() {
        return String::new();
    }
    let threshold = if tn.len() <= 4 {
        threshold.min(crate::rules::f64_or("match.similarity_short", 0.75))
    } else {
        threshold
    };
    let (mut best_letter, mut best) = (String::new(), 0.0f64);
    for option in options {
        let on: Vec<char> = normalize_text(&get_option_text(option)).chars().collect();
        if on.is_empty() {
            continue;
        }
        let score = ratio(&tn, &on);
        if score > best {
            best = score;
            best_letter = option.chars().next().map(String::from).unwrap_or_default();
        }
    }
    if best >= threshold {
        info!(
            "相似度兜底匹配成功: {} (score={:.2}, threshold={:.2})",
            best_letter, best, threshold
        );
        return best_letter;
    }
    String::new()
}

pub fn is_subsequence(a: &str, o: &str) -> bool {
    let o = normalize_chars(o).to_lowercase();
    let mut it = o.chars();
    normalize_chars(a).to_lowercase().chars().all(|c| it.any(|x| x == c))
}

// ------------------------------------------------------------------ cutting

const CUT_CHARS: [char; 19] = [
    '\n', ',', '，', '|', '\r', '\t', '#', '*', '-', '_', '+', '@', '~', '/', '\\', '.', '&', ' ', '、',
];

/// Split a multi-part answer / option list on the first separator it contains.
pub fn cut(answer: &str) -> Option<Vec<String>> {
    for ch in CUT_CHARS {
        if !answer.contains(ch) {
            continue;
        }
        let res: Vec<String> = answer
            .split(ch)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        if !res.is_empty() {
            return Some(res);
        }
    }
    let s = answer.trim();
    if s.is_empty() {
        None
    } else {
        Some(vec![s.to_string()])
    }
}

pub fn multi_cut(answer: &str) -> Option<Vec<String>> {
    let r = cut(answer);
    if r.is_none() {
        warn!("未能从网页中提取题目信息, 以下为相关信息：\n\t{}\n", answer);
        warn!("未能正确提取题目选项信息! 请反馈并提供以上信息");
    }
    r
}

re!(CLEAN_RES, r"^[A-Za-z]\s*[.、:：)?）]?\s*|[.,!?;:，。！？；：]");

pub fn clean_res(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|c| {
            if c.chars().count() > 1 {
                CLEAN_RES.replace_all(c, "").trim().to_string()
            } else {
                c.trim().to_string()
            }
        })
        .collect()
}

// ------------------------------------------------------------------ answer checks

pub const TRUE_WORDS: [&str; 9] = ["true", "t", "1", "对", "正确", "√", "是", "yes", "y"];
pub const FALSE_WORDS: [&str; 11] = ["false", "f", "0", "错", "错误", "×", "否", "no", "n", "不对", "不正确"];

pub fn check_single(answer: &str) -> bool {
    let text = answer.trim();
    if text.is_empty() {
        return false;
    }
    for sep in ["\n", "|", "#", "\t", "\r", "、"] {
        if text.split(sep).filter(|p| !p.trim().is_empty()).count() > 1 {
            return false;
        }
    }
    true
}

pub fn check_multiple(answer: &str) -> bool {
    cut(answer).is_some_and(|v| !v.is_empty())
}

/// 1 true, 0 false, -1 neither.
pub fn check_judgement(answer: &str, true_list: &[String], false_list: &[String]) -> i32 {
    let v = answer.trim().to_lowercase();
    if TRUE_WORDS.contains(&v.as_str()) || true_list.iter().any(|x| x.to_lowercase() == v) {
        1
    } else if FALSE_WORDS.contains(&v.as_str()) || false_list.iter().any(|x| x.to_lowercase() == v) {
        0
    } else {
        -1
    }
}

pub fn check_answer(answer: &str, qtype: &str, true_list: &[String], false_list: &[String], skip: bool) -> bool {
    if skip {
        return true;
    }
    match qtype {
        "single" => check_single(answer) && check_judgement(answer, true_list, false_list) == -1,
        "multiple" => check_multiple(answer) && check_judgement(answer, true_list, false_list) == -1,
        "completion" => !answer.is_empty(),
        "judgement" => check_judgement(answer, true_list, false_list) != -1,
        _ => true,
    }
}

// ------------------------------------------------------------------ random answers

pub fn random_answer(options: &str, qtype: &str) -> String {
    let mut answer = String::new();
    if options.is_empty() {
        return answer;
    }
    let mut rng = rand::rng();
    match qtype {
        "multiple" => {
            debug!("当前选项列表[cut前] -> {}", options);
            let list = multi_cut(options);
            debug!("当前选项列表[cut后] -> {:?}", list);
            let Some(list) = list.filter(|l| !l.is_empty()) else {
                error!("选项为空, 未能正确提取题目选项信息! 请反馈并提供以上信息");
                return answer;
            };
            let n = list.len();
            let count = if n <= 1 {
                n
            } else {
                let max = n.min(4);
                let min = n.min(2);
                let weights: Vec<f64> = match max {
                    2 => vec![1.0],
                    3 => vec![0.3, 0.7],
                    4 => vec![0.1, 0.5, 0.4],
                    5 => vec![0.1, 0.4, 0.3, 0.2],
                    _ => vec![0.3, 0.4, 0.3],
                };
                let counts: Vec<usize> = (min..=max).collect();
                let weights: Vec<f64> = weights.into_iter().take(counts.len()).collect();
                let sum: f64 = weights.iter().sum();
                let mut x = rng.random::<f64>() * sum;
                let mut pick = *counts.last().unwrap();
                for (c, w) in counts.iter().zip(weights.iter()) {
                    if x < *w {
                        pick = *c;
                        break;
                    }
                    x -= w;
                }
                pick
            };
            let mut chosen: Vec<&String> = list.iter().collect();
            chosen.shuffle(&mut rng);
            let mut letters: Vec<char> = chosen.into_iter().take(count).filter_map(|o| o.chars().next()).collect();
            letters.sort();
            answer = letters.into_iter().collect();
        }
        "single" => {
            let opts: Vec<&str> = options.split('\n').collect();
            answer = opts
                .choose(&mut rng)
                .and_then(|o| o.chars().next())
                .map(String::from)
                .unwrap_or_default();
        }
        "judgement" => {
            answer = if rng.random::<bool>() { "true".into() } else { "false".into() };
        }
        _ => {}
    }
    info!("随机选择 -> {}", answer);
    answer
}

// ------------------------------------------------------------------ result pages

re!(VIEW_NUM, r#"viewNum">第(\d+)次"#);
re!(VIEW_SCORE, r#"viewScore">([\d.]+)分"#);

pub fn parse_work_record_list(html: &str) -> Vec<(i64, f64)> {
    let times: Vec<String> = VIEW_NUM.captures_iter(html).map(|c| c[1].to_string()).collect();
    let mut scores: Vec<String> = VIEW_SCORE.captures_iter(html).map(|c| c[1].to_string()).collect();
    if times.len() != scores.len() {
        warn!("作答记录次数/成绩数量不匹配({}/{}), 成绩按0处理", times.len(), scores.len());
        scores = vec!["0".into(); times.len()];
    }
    times
        .iter()
        .zip(scores.iter())
        .filter_map(|(t, s)| Some((t.parse().ok()?, s.parse().ok()?)))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordQuestion {
    pub id: String,
    pub title: String,
    pub type_label: String,
    pub my_answer: String,
    pub correct_answer: String,
    pub correct: Option<bool>,
    pub parse_ok: bool,
}

re!(QBLOCK_START, r#"<div class="TiMu[^"]*singleQuesId" data="(\d+)"[^>]*>"#);
re!(TITLE_RE, r#"(?s)newZy_TItle">(.*?)</span>(.*?)</div>"#);
re!(TAGS, r"<[^>]+>");
re!(MARK_DUI, r#"class="[^"]*marking_dui"#);
re!(MARK_CUO, r#"class="[^"]*marking_(?:cuo|bandui)"#);

fn extract_answer(block: &str, label: &str) -> Option<String> {
    let l = regex::escape(label);
    let pats = [
        format!(r#"(?s){l}[:：]</span>\s*<div class="fl answerCon">\s*(.*?)\s*</div>"#),
        format!(r#"(?s){l}[:：]\s*</span>\s*<div[^>]*class="[^"]*answerCon[^"]*"[^>]*>\s*(.*?)\s*</div>"#),
        format!(r#"(?s){l}[:：]\s*</span>\s*<span[^>]*>\s*(.*?)\s*</span>"#),
    ];
    for p in pats {
        if let Some(m) = Regex::new(&p).ok()?.captures(block) {
            return Some(TAGS.replace_all(&m[1], "").trim().to_string());
        }
    }
    None
}

pub fn parse_work_record_detail(html: &str) -> Vec<RecordQuestion> {
    // Python: <div class="TiMu…singleQuesId" data="(\d+)"…>(.*?)(?=<div class="TiMu|$)
    let starts: Vec<(usize, usize, String)> = QBLOCK_START
        .captures_iter(html)
        .map(|c| {
            let m = c.get(0).unwrap();
            (m.start(), m.end(), c[1].to_string())
        })
        .collect();
    let mut out = Vec::new();
    let mut search_from = 0usize;
    for (start, body_start, id) in starts {
        if start < search_from {
            continue;
        }
        let rest = &html[body_start..];
        let end = rest.find("<div class=\"TiMu").map(|p| body_start + p).unwrap_or(html.len());
        search_from = end;
        let block = &html[body_start..end];
        let (type_label, title) = match TITLE_RE.captures(block) {
            Some(m) => (
                TAGS.replace_all(&m[1], "").trim().to_string(),
                TAGS.replace_all(&m[2], "").to_string(),
            ),
            None => (String::new(), String::new()),
        };
        let title = SPACES.replace_all(&title, " ").trim().to_string();
        let my = extract_answer(block, "我的答案");
        let right = extract_answer(block, "正确答案");
        let correct = if MARK_DUI.is_match(block) {
            Some(true)
        } else if MARK_CUO.is_match(block) {
            Some(false)
        } else {
            None
        };
        out.push(RecordQuestion {
            id,
            title,
            type_label,
            parse_ok: my.is_some() && (right.is_some() || correct.is_some()),
            my_answer: my.unwrap_or_default(),
            correct_answer: right.unwrap_or_default(),
            correct,
        });
    }
    out
}

re!(ANS_LEAD, r"^[A-Z][.、:：)?）]");
re!(ALNUM_UP, r"^[A-Z0-9]+$");

pub fn normalize_answer_text(ans: &str) -> String {
    let s = SPACES.replace_all(ans, "").to_uppercase();
    const T: [&str; 9] = ["TRUE", "T", "1", "对", "正确", "√", "是", "YES", "Y"];
    const F: [&str; 12] = ["FALSE", "F", "0", "错", "错误", "×", "X", "否", "NO", "N", "不对", "不正确"];
    if T.contains(&s.as_str()) {
        return "TRUE".into();
    }
    if F.contains(&s.as_str()) {
        return "FALSE".into();
    }
    if ALNUM_UP.is_match(&s) {
        return s;
    }
    let s = ANS_LEAD.replace(&s, "");
    PUNCT_ANS.replace_all(&s, "").to_string()
}
re!(PUNCT_ANS, r#"[，。、！？；：,.!?;:()（）\[\]【】"“”‘’\-_/\\|]"#);

/// The 章节检测 page is the marked (已批阅) view.
pub fn is_graded_work_page(url: &str, html: &str) -> bool {
    if url.contains("selectWorkQuestionYiPiYue") {
        return true;
    }
    static MARKED: Lazy<Regex> = Lazy::new(|| Regex::new(r#"class="[^"]*(?:myAnswerBx|marking_(?:dui|cuo|bandui))"#).unwrap());
    static FILL: Lazy<Regex> = Lazy::new(|| Regex::new(r#"name="answer\d+""#).unwrap());
    MARKED.is_match(html) && !FILL.is_match(html)
}

pub const WORK_SUBMITTED_MARKS: [&str; 7] = ["待批阅", "已批阅", "已提交", "已完成", "本次成绩", "最终成绩", "查看作答记录"];
pub const WORK_CLOSED_MARKS: [&str; 9] = [
    "已截止",
    "已过期",
    "截止时间已过",
    "作答时间已结束",
    "不在作答时间",
    "未开始",
    "未到开始时间",
    "不允许作答",
    "已关闭",
];

/// A 章节检测 page without questions: "submitted", "closed", "empty", or "" (a real error).
pub fn classify_empty_work_page(status: u16, text: &str) -> &'static str {
    if status != 200 {
        return "";
    }
    if WORK_SUBMITTED_MARKS.iter().any(|m| text.contains(m)) {
        "submitted"
    } else if WORK_CLOSED_MARKS.iter().any(|m| text.contains(m)) {
        "closed"
    } else {
        "empty"
    }
}

#[cfg(test)]
mod tests {
    //! Ported from tests/test_chapter_content.py (classification) and test_v129.py (graded pages).
    use super::*;

    const GRADED: &str = r#"<div class="TiMu newTiMu singleQuesId" data="1"><div class="Zy_TItle"><span class="newZy_TItle">【单选题】</span>题</div><div class="newAnswerBx"><div class="myAnswerBx"><span class="answerFont">我的答案：</span><div class="fl answerCon">C</div><div class="CorrectOrNot"><span class="marking_dui"></span></div></div></div></div>"#;
    const FILLABLE: &str = r#"<form><div class="TiMu singleQuesId" data="1"></div><input type="hidden" name="answer1" value=""></form>"#;

    #[test]
    fn empty_work_pages_are_classified() {
        assert_eq!(classify_empty_work_page(200, "<div>作业状态：待批阅</div>"), "submitted");
        assert_eq!(classify_empty_work_page(200, "本次成绩 80 分"), "submitted");
        assert_eq!(classify_empty_work_page(200, "该测验已截止"), "closed");
        assert_eq!(classify_empty_work_page(200, "未到开始时间"), "closed");
        assert_eq!(classify_empty_work_page(200, "<form></form>"), "empty");
        assert_eq!(classify_empty_work_page(500, "已截止"), ""); // a real error stays an error
    }

    #[test]
    fn graded_pages_are_detected() {
        assert!(is_graded_work_page(
            "https://mooc1.chaoxing.com/mooc-ans/work/selectWorkQuestionYiPiYue?x=1",
            ""
        ));
        assert!(is_graded_work_page("https://mooc1.chaoxing.com/mooc-ans/api/work", GRADED));
        assert!(!is_graded_work_page("https://mooc1.chaoxing.com/mooc-ans/api/work", FILLABLE));
        assert!(!is_graded_work_page("", ""));
    }
}
