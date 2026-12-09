//! 作业 (the course's 作业 tab) and 课堂活动 (api/homework.py).
//!
//! 作业: the course page has the hidden field `workEnc`; the list is `mooc2/work/list`; every entry
//! is `<li data="…/work/task?…">` with the title in `p.overHidden2` and the state in `p.status`. The
//! answer page is read like a chapter test (hidden `answertype<id>` fields), answered by
//! `Chaoxing::fill_answers` and sent by `Chaoxing::post_work_form`. Open 随堂练习 / 任务 in 课堂活动
//! cannot be answered from here: they are announced at once.

use crate::chaoxing::Chaoxing;
use crate::decode::{Obj, Question};
use crate::error::{Result, TaskError};
use crate::font::FontDecoder;
use crate::http::{self, Request};
use crate::util::{get_str, py_str};
use crate::{event, manual, matching, pause, stop};
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Value};

pub const COURSE_PAGE: &str = "https://mooc1.chaoxing.com/visit/stucoursemiddle";
pub const WORK_LIST: &str = "https://mooc1.chaoxing.com/mooc2/work/list";
pub const ACTIVE_LIST: &str = "https://mobilelearn.chaoxing.com/v2/apis/active/student/activelist";
pub const DONE_MARKS: [&str; 6] = ["已完成", "待批阅", "已批阅", "已交", "已提交", "互评"];
pub const CLOSED_MARKS: [&str; 4] = ["已截止", "已过期", "已结束", "已关闭"];
pub const QUIZ_TYPE: i64 = 42;
pub const TASK_TYPE: i64 = 35;

fn type_code(code: &str) -> Option<&'static str> {
    Some(match code {
        "0" => "single",
        "1" => "multiple",
        "2" => "completion",
        "3" => "judgement",
        "4" => "shortanswer",
        _ => return None,
    })
}

const TYPE_NAMES: [(&str, &str); 4] = [("单选", "0"), ("多选", "1"), ("填空", "2"), ("判断", "3")];

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("selector")
}

static S_INPUT: Lazy<Selector> = Lazy::new(|| sel("input"));
static S_LI: Lazy<Selector> = Lazy::new(|| sel("li"));
static S_P: Lazy<Selector> = Lazy::new(|| sel("p"));
static S_OVERHIDDEN: Lazy<Selector> = Lazy::new(|| sel(".overHidden2"));
static S_STATUS: Lazy<Selector> = Lazy::new(|| sel(".status"));
static S_STYLE: Lazy<Selector> = Lazy::new(|| sel("style#cxSecretStyle"));
static S_SUBMIT_FORM: Lazy<Selector> = Lazy::new(|| sel("form#submitForm"));
static S_ALL: Lazy<Selector> = Lazy::new(|| sel("*"));
static S_OPTIONS: Lazy<Selector> = Lazy::new(|| sel(".answerBg, .answer_bg, ul li"));
static S_LETTER: Lazy<Selector> = Lazy::new(|| sel(".num_option, .num_option_dx, span[data]"));
static S_OPT_TEXT: Lazy<Selector> = Lazy::new(|| sel(".answer_p, .after"));
static S_IMG: Lazy<Selector> = Lazy::new(|| sel("img"));
static S_QTITLE: Lazy<Selector> = Lazy::new(|| sel(".mark_name, .Zy_TItle, .qtContent, h3"));

/// BeautifulSoup get_text(sep, strip=True): the stripped text pieces joined with `sep`.
fn text_sep(el: ElementRef, sep: &str) -> String {
    el.text().map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(sep)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Homework {
    pub title: String,
    pub status: String,
    pub url: String,
    pub params: Vec<(String, String)>,
}

impl Homework {
    pub fn done(&self) -> bool {
        DONE_MARKS.iter().any(|m| self.status.contains(m))
    }
    pub fn closed(&self) -> bool {
        CLOSED_MARKS.iter().any(|m| self.status.contains(m))
    }
    pub fn todo(&self) -> bool {
        !self.done() && !self.closed()
    }
    pub fn param(&self, k: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
}

/// Hidden fields of the course page (workEnc, cpi …): first id-or-name wins.
pub fn parse_course_page(html: &str) -> Vec<(String, String)> {
    let doc = Html::parse_document(html);
    let mut found: Vec<(String, String)> = Vec::new();
    for t in doc.select(&S_INPUT) {
        let key = t
            .value()
            .attr("id")
            .filter(|s| !s.is_empty())
            .or_else(|| t.value().attr("name"))
            .unwrap_or("");
        if !key.is_empty() && !found.iter().any(|(k, _)| k == key) {
            found.push((key.to_string(), t.value().attr("value").unwrap_or("").to_string()));
        }
    }
    found
}

/// parse_qs without blank values (the Python default): first value of each key.
fn query_params(url: &str) -> Vec<(String, String)> {
    let query = url.split_once('?').map(|(_, q)| q.split('#').next().unwrap_or("")).unwrap_or("");
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        if v.is_empty() || out.iter().any(|(n, _)| *n == k) {
            continue;
        }
        out.push((k.into_owned(), v.into_owned()));
    }
    out
}

pub fn parse_work_list(html: &str) -> Vec<Homework> {
    let doc = Html::parse_document(html);
    let mut items = Vec::new();
    for li in doc.select(&S_LI) {
        let url = li.value().attr("data").unwrap_or("").to_string();
        if !url.contains("/work/") {
            continue;
        }
        let label: Vec<String> = li.value().attr("aria-label").unwrap_or("").split(';').map(str::to_string).collect();
        let title_tag = li.select(&S_OVERHIDDEN).next().or_else(|| li.select(&S_P).next());
        let mut title = title_tag.map(|t| text_sep(t, "")).unwrap_or_default();
        if title.is_empty() {
            title = label[0].trim().to_string();
        }
        let mut status = li.select(&S_STATUS).next().map(|t| text_sep(t, "")).unwrap_or_default();
        if status.is_empty() && label.len() > 1 {
            status = label[1].trim().to_string();
        }
        let params = query_params(&url);
        items.push(Homework {
            title,
            status,
            url,
            params,
        });
    }
    items
}

fn clean_title(text: &str) -> String {
    static WS: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\r\n\t]").unwrap());
    static NUM: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\d+\s*[.、．]\s*").unwrap());
    static TAGS: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"[（(]\s*(?:单选题|多选题|判断题|填空题|简答题|论述题|名词解释|计算题|问答题|其它|其他)[^)）]*[)）]").unwrap()
    });
    let t = WS.replace_all(text, "");
    let t = t.trim();
    let t = NUM.replace(t, "");
    TAGS.replace_all(&t, "").trim().to_string()
}

fn container<'a>(doc: &'a Html, input: ElementRef<'a>, qid: &str) -> Option<ElementRef<'a>> {
    for t in doc.select(&S_ALL) {
        if t.value().attr("data") == Some(qid) && matches!(t.value().name(), "div" | "li" | "section") {
            return Some(t);
        }
    }
    static CLS: Lazy<Regex> = Lazy::new(|| Regex::new(r"questionLi|singleQuesId|TiMu|question").unwrap());
    let ancestors: Vec<ElementRef> = input.ancestors().filter_map(ElementRef::wrap).collect();
    ancestors
        .iter()
        .find(|a| a.value().classes().any(|c| CLS.is_match(c)))
        .or_else(|| ancestors.iter().find(|a| a.value().name() == "div"))
        .copied()
}

fn options(box_: ElementRef) -> String {
    static WS: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
    static LEAD: Lazy<Regex> = Lazy::new(|| Regex::new(r"^([A-Z])\s*[.、．]?\s*(.*)$").unwrap());
    let mut lines: Vec<String> = Vec::new();
    for el in box_.select(&S_OPTIONS) {
        let mut letter = String::new();
        if let Some(lt) = el.select(&S_LETTER).next() {
            let d = lt
                .value()
                .attr("data")
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| text_sep(lt, ""));
            letter = d.trim().chars().take(1).collect();
        }
        let tt = el.select(&S_OPT_TEXT).next();
        let mut text = match tt {
            Some(t) => text_sep(t, " "),
            None => text_sep(el, " "),
        };
        text = WS.replace_all(&text, " ").trim().to_string();
        for img in el.select(&S_IMG) {
            if let Some(src) = img.value().attr("src").filter(|s| !s.is_empty()) {
                text.push_str(&format!(" <img src=\"{src}\">"));
            }
        }
        if !letter.is_empty() && text.starts_with(&letter) {
            text = text[letter.len()..].trim_start_matches([' ', '.', '、', '．']).to_string();
        }
        if letter.is_empty() {
            let Some(c) = LEAD.captures(&text) else { continue };
            letter = c[1].to_string();
            text = c[2].to_string();
        }
        let line = format!("{letter} {text}").trim().to_string();
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    lines.sort();
    lines.join("\n")
}

/// An answer page: its form's other fields and the questions (found by `answertype<id>`).
#[derive(Debug, Clone, Default)]
pub struct WorkPage {
    pub form: Vec<(String, String)>,
    pub questions: Vec<Question>,
    pub blanks: Vec<usize>,
}

pub fn parse_work_page(html: &str) -> WorkPage {
    static TYPE_INPUT: Lazy<Regex> = Lazy::new(|| Regex::new(r"^answertype\d+$").unwrap());
    let doc = Html::parse_document(html);
    let font = doc
        .select(&S_STYLE)
        .next()
        .map(|s| FontDecoder::from_style(&s.text().collect::<String>()));
    let decode = |s: String| -> String {
        match &font {
            Some(f) => f.decode(&s).unwrap_or(s),
            None => s,
        }
    };
    let type_inputs: Vec<ElementRef> = doc
        .select(&S_INPUT)
        .filter(|t| TYPE_INPUT.is_match(t.value().attr("name").unwrap_or("")))
        .collect();
    let form_tag = match type_inputs.first() {
        Some(t) => t.ancestors().filter_map(ElementRef::wrap).find(|a| a.value().name() == "form"),
        None => doc.select(&S_SUBMIT_FORM).next(),
    };
    let mut page = WorkPage::default();
    if let Some(f) = form_tag {
        for t in f.select(&S_INPUT) {
            let name = t.value().attr("name").unwrap_or("");
            if name.is_empty() || name.starts_with("answer") {
                continue;
            }
            let v = t.value().attr("value").unwrap_or("").to_string();
            match page.form.iter_mut().find(|(k, _)| k == name) {
                Some(slot) => slot.1 = v,
                None => page.form.push((name.to_string(), v)),
            }
        }
    }
    for t in type_inputs {
        let qid = t.value().attr("name").unwrap_or("")["answertype".len()..].to_string();
        let mut code = t.value().attr("value").unwrap_or("").to_string();
        let Some(b) = container(&doc, t, &qid) else { continue };
        if type_code(&code).is_none() {
            let name = b.value().attr("typename").unwrap_or("");
            code = TYPE_NAMES
                .iter()
                .find(|(k, _)| name.contains(k))
                .map(|(_, c)| c.to_string())
                .unwrap_or_else(|| "4".into());
        }
        let qtype = type_code(&code).unwrap_or("shortanswer");
        let title_tag = b.select(&S_QTITLE).next();
        let raw = match title_tag {
            Some(tt) => text_sep(tt, " "),
            None => text_sep(b, " ").chars().take(200).collect(),
        };
        let mut title = clean_title(&decode(raw));
        if let Some(tt) = title_tag {
            for img in tt.select(&S_IMG) {
                if let Some(src) = img.value().attr("src").filter(|s| !s.is_empty()) {
                    title.push_str(&format!(" <img src=\"{src}\">"));
                }
            }
        }
        let opts = if matches!(qtype, "single" | "multiple") {
            decode(options(b))
        } else {
            String::new()
        };
        let blanks = form_tag
            .and_then(|f| {
                f.select(&S_INPUT)
                    .find(|i| i.value().attr("name") == Some(&format!("tiankongsize{qid}")))
            })
            .and_then(|i| i.value().attr("value").and_then(|v| v.parse::<usize>().ok()))
            .unwrap_or(0);
        page.questions.push(Question {
            id: qid,
            title,
            options: opts,
            qtype: qtype.into(),
            type_code: code,
            ..Default::default()
        });
        page.blanks.push(blanks);
    }
    page
}

/// The POST body after `fill_answers` filled the questions.
pub fn build_form(page: &WorkPage, submit: bool) -> Vec<(String, String)> {
    static SPLIT: Lazy<Regex> = Lazy::new(|| Regex::new(r"[;；,，\n|]+|\s{2,}").unwrap());
    let mut form = page.form.clone();
    let set = |form: &mut Vec<(String, String)>, k: String, v: String| match form.iter_mut().find(|(n, _)| *n == k) {
        Some(slot) => slot.1 = v,
        None => form.push((k, v)),
    };
    let mut ids = Vec::new();
    for (i, q) in page.questions.iter().enumerate() {
        ids.push(q.id.clone());
        set(&mut form, format!("answer{}", q.id), q.answer.clone());
        set(&mut form, format!("answertype{}", q.id), q.type_code.clone());
        let blanks = page.blanks.get(i).copied().unwrap_or(0);
        if blanks > 1 && q.qtype == "completion" {
            let parts: Vec<&str> = SPLIT.split(&q.answer).filter(|p| !p.trim().is_empty()).collect();
            for b in 0..blanks {
                set(
                    &mut form,
                    format!("answerEditor{}{}", q.id, b + 1),
                    parts.get(b).map(|s| s.to_string()).unwrap_or_default(),
                );
            }
        }
    }
    set(&mut form, "answerwqbid".into(), format!("{},", ids.join(",")));
    set(&mut form, "pyFlag".into(), if submit { String::new() } else { "1".into() });
    form
}

fn work_enc(course: &Obj) -> Result<(String, String)> {
    let r = http::session().send(
        Request::get(COURSE_PAGE)
            .query("courseid", get_str(course, "courseId"))
            .query("clazzid", get_str(course, "clazzId"))
            .query("ismooc2", 1),
    )?;
    let fields = parse_course_page(&r.text());
    let get = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
    let mut cpi = get("cpi");
    if cpi.is_empty() {
        cpi = get_str(course, "cpi");
    }
    Ok((get("workEnc"), cpi))
}

pub fn list_homework(course: &Obj) -> Result<Vec<Homework>> {
    let (enc, cpi) = work_enc(course)?;
    if enc.is_empty() {
        return Err(TaskError::other("课程页面上没有找到作业入口参数（workEnc）"));
    }
    let r = http::session().send(
        Request::get(WORK_LIST)
            .query("courseId", get_str(course, "courseId"))
            .query("classId", get_str(course, "clazzId"))
            .query("cpi", cpi)
            .query("ut", "s")
            .query("enc", enc),
    )?;
    if r.status != 200 {
        return Err(TaskError::other(format!("读取作业列表失败（HTTP {}）", r.status)));
    }
    Ok(parse_work_list(&r.text()))
}

fn preview_questions(qs: &[Question], sources: &[String], origins: &[String]) -> Vec<Value> {
    qs.iter()
        .enumerate()
        .map(|(i, q)| {
            json!({"index": i + 1, "type": q.qtype, "title": q.title, "options": q.options, "answer": q.answer,
                   "source": sources.get(i).cloned().unwrap_or_default(), "origin": origins.get(i).cloned().unwrap_or_default()})
        })
        .collect()
}

/// Answer one 作业: "submitted", "saved" or "skipped".
pub fn do_homework(cx: &Chaoxing, hw: &Homework, submit: bool) -> Result<&'static str> {
    let r = http::session().send(Request::get(&hw.url))?;
    if r.status != 200 {
        return Err(TaskError::other(format!("打开作业失败（HTTP {}）", r.status)));
    }
    let html = r.text();
    if matching::is_graded_work_page(&r.url, &html) {
        info!("作业已提交并批阅: {}", hw.title);
        return Ok("skipped");
    }
    let mut page = parse_work_page(&html);
    if page.questions.is_empty() {
        return match matching::classify_empty_work_page(r.status, &html) {
            "submitted" => {
                info!("作业已经提交过: {}", hw.title);
                Ok("skipped")
            }
            "closed" => Err(TaskError::other("已截止或未到作答时间")),
            _ => Err(TaskError::other("页面上没有读到题目")),
        };
    }
    let title = format!("作业：{}", hw.title);
    event::work_preview(
        json!({"phase": "questions", "title": title, "cover_rate": 0, "submit": submit, "questions": preview_questions(&page.questions, &[], &[])}),
    );
    let (found, sources, origins) = cx.fill_answers(&mut page.questions, cx.opts.query_delay, &[]);
    let total = page.questions.len();
    let cover = if total > 0 {
        (found as f64 * 100.0 / total as f64).round() as i64
    } else {
        0
    };
    info!("作业「{}」：{} 题，查到答案 {} 题（{}%）", hw.title, total, found, cover);
    event::work_preview(
        json!({"phase": "filled", "title": title, "cover_rate": cover, "submit": submit, "questions": preview_questions(&page.questions, &sources, &origins)}),
    );
    let form = build_form(&page, submit);
    let res = cx.post_work_form(&form)?;
    let data = res
        .json()
        .unwrap_or_else(|| json!({"status": false, "msg": format!("HTTP {}", res.status)}));
    let msg = data.get("msg").map(py_str).unwrap_or_default();
    if !data.get("status").is_some_and(crate::util::truthy) {
        event::work_preview(json!({"phase": "failed", "title": title, "msg": msg}));
        return Err(TaskError::other(format!(
            "{}作业失败：{}",
            if submit { "提交" } else { "保存" },
            msg
        )));
    }
    event::work_preview(json!({"phase": if submit { "submitted" } else { "saved" }, "title": title, "msg": msg}));
    info!("{}作业「{}」", if submit { "已提交" } else { "已保存（未提交）" }, hw.title);
    Ok(if submit { "submitted" } else { "saved" })
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Counts {
    pub submitted: u32,
    pub saved: u32,
    pub skipped: u32,
    pub failed: u32,
}

/// Every unfinished 作业 of one course. Never fails: one failing 作业 is reported and skipped.
pub fn run_homework(cx: &Chaoxing, course: &Obj, submit: bool) -> Counts {
    let mut counts = Counts::default();
    let items = match list_homework(course) {
        Ok(i) => i,
        Err(e) => {
            warn!("读取「{}」的作业列表失败，已跳过: {}", get_str(course, "title"), e);
            counts.failed += 1;
            return counts;
        }
    };
    let todo: Vec<&Homework> = items.iter().filter(|h| h.todo()).collect();
    if !items.is_empty() {
        info!(
            "「{}」共 {} 份作业，未完成 {} 份",
            get_str(course, "title"),
            items.len(),
            todo.len()
        );
    }
    for hw in todo {
        pause::wait_if_paused();
        if stop::requested() {
            break;
        }
        match do_homework(cx, hw, submit) {
            Ok("submitted") => counts.submitted += 1,
            Ok("saved") => counts.saved += 1,
            Ok(_) => counts.skipped += 1,
            Err(e) => {
                counts.failed += 1;
                warn!("作业「{}」未能自动完成：{}", hw.title, e);
                let job = manual::obj(
                    json!({"type": "other", "card_type": "homework", "jobid": hw.param("workId").unwrap_or(&hw.title), "name": hw.title}),
                );
                manual::report(course, &manual::obj(json!({"id": "homework", "title": "作业"})), &job, true);
            }
        }
        stop::sleep(1.0);
    }
    counts
}

/// Open 随堂练习 / 任务 in 课堂活动, announced at once. Returns how many.
pub fn watch_activities(course: &Obj) -> usize {
    let req = Request::get(ACTIVE_LIST)
        .query("fid", 0)
        .query("courseId", get_str(course, "courseId"))
        .query("classId", get_str(course, "clazzId"))
        .query("showNotStartedActive", 0);
    let active = match http::session().send(req) {
        Ok(r) => r
            .json()
            .and_then(|v| v["data"]["activeList"].as_array().cloned())
            .unwrap_or_default(),
        Err(e) => {
            debug!("读取课堂活动失败: {}", e);
            return 0;
        }
    };
    let mut found = 0;
    for item in active {
        let kind = item.get("activeType").and_then(Value::as_i64).unwrap_or(-1);
        if (kind != QUIZ_TYPE && kind != TASK_TYPE) || item.get("status").and_then(Value::as_i64) != Some(1) {
            continue;
        }
        found += 1;
        let label = if kind == QUIZ_TYPE { "quiz-open" } else { "task-open" };
        let mut name = item.get("nameOne").map(py_str).filter(|s| !s.is_empty()).unwrap_or_else(|| {
            if kind == QUIZ_TYPE {
                "随堂练习".into()
            } else {
                "任务".into()
            }
        });
        let left = item.get("nameFour").map(py_str).unwrap_or_default();
        if !left.is_empty() {
            name = format!("{name}（{left}）");
        }
        let job = manual::obj(
            json!({"type": "other", "card_type": label, "jobid": item.get("id").map(py_str).unwrap_or_default(), "name": name}),
        );
        manual::report(course, &manual::obj(json!({"id": "active", "title": "课堂活动"})), &job, true);
    }
    found
}
