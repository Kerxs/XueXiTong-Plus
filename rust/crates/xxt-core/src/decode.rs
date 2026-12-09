//! Parsing of 学习通 pages (api/decode.py): courses, chapters, task cards, question forms.
//!
//! Task points stay JSON objects (as the Python dicts were): later code adds keys to them
//! (card_num, knowledgeid, _work_err …) and they travel to the window as JSON.

use crate::error::Result;
use crate::font::FontDecoder;
use crate::util::{get_str, py_str};
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{ElementRef, Html, Node, Selector};
use serde_json::{json, Map, Value};

pub type Obj = Map<String, Value>;

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("selector")
}

macro_rules! selector {
    ($name:ident, $s:expr) => {
        static $name: Lazy<Selector> = Lazy::new(|| sel($s));
    };
}

selector!(S_COURSE, "div.course");
selector!(S_NOT_OPEN, "a.not-open-tip, div.not-open-tip");
selector!(S_CLAZZ, "input.clazzId");
selector!(S_COURSEID, "input.courseId");
selector!(S_A, "a");
selector!(S_COURSE_NAME, "span.course-name");
selector!(S_DESC, "p.margint10");
selector!(S_TEACHER, "p.color3");
selector!(S_FOLDER, "ul.file-list>li");
selector!(S_RENAME, "input.rename-input");
selector!(S_CHAPTER_UNIT, "div.chapter_unit");
selector!(S_LI, "li");
selector!(S_DIV, "div");
selector!(S_CLICKTITLE, "a.clicktitle");
selector!(S_JOBCOUNT, "input.knowledgeJobCount");
selector!(S_HOVER, "span.bntHoverTips");
selector!(S_FORM, "form");
selector!(S_INPUT, "input");
selector!(S_SECRET_STYLE, "style#cxSecretStyle");
selector!(S_QUESTION, "div.singleQuesId");
selector!(S_TIMU, "div.TiMu");
selector!(S_TITLE, "div.Zy_TItle");
selector!(S_UL, "ul");
selector!(S_IMG, "img");

pub fn text_of(el: ElementRef) -> String {
    el.text().collect()
}

fn attr(el: ElementRef, name: &str) -> String {
    el.value().attr(name).unwrap_or("").to_string()
}

// ------------------------------------------------------------------ courses

pub fn decode_course_list(html: &str) -> Vec<Obj> {
    trace!("开始解码课程列表...");
    static CPI: Lazy<Regex> = Lazy::new(|| Regex::new(r"cpi=(.*?)&").unwrap());
    let doc = Html::parse_document(html);
    let mut out = Vec::new();
    for c in doc.select(&S_COURSE) {
        if c.select(&S_NOT_OPEN).next().is_some() {
            continue;
        }
        let one = |s: &Selector, a: &str| c.select(s).next().map(|e| attr(e, a));
        let (Some(clazz), Some(course_id)) = (one(&S_CLAZZ, "value"), one(&S_COURSEID, "value")) else {
            continue;
        };
        let href = one(&S_A, "href").unwrap_or_default();
        let Some(cpi) = CPI.captures(&href).map(|m| m[1].to_string()) else {
            continue;
        };
        let mut o = Obj::new();
        o.insert("id".into(), json!(attr(c, "id")));
        o.insert("info".into(), json!(attr(c, "info")));
        o.insert("roleid".into(), json!(attr(c, "roleid")));
        o.insert("clazzId".into(), json!(clazz));
        o.insert("courseId".into(), json!(course_id));
        o.insert("cpi".into(), json!(cpi));
        o.insert("title".into(), json!(one(&S_COURSE_NAME, "title").unwrap_or_default()));
        o.insert("desc".into(), json!(one(&S_DESC, "title").unwrap_or_default()));
        o.insert("teacher".into(), json!(one(&S_TEACHER, "title").unwrap_or_default()));
        out.push(o);
    }
    out
}

pub fn decode_course_folder(html: &str) -> Vec<(String, String)> {
    trace!("开始解码二级课程列表...");
    let doc = Html::parse_document(html);
    let mut out = Vec::new();
    for li in doc.select(&S_FOLDER) {
        let id = attr(li, "fileid");
        if id.is_empty() {
            continue;
        }
        let rename = li.select(&S_RENAME).next().map(|e| attr(e, "value")).unwrap_or_default();
        out.push((id, rename));
    }
    out
}

// ------------------------------------------------------------------ chapters

pub struct CoursePoints {
    pub has_locked: bool,
    pub points: Vec<Obj>,
}

pub fn decode_course_point(html: &str) -> CoursePoints {
    trace!("开始解码章节列表...");
    static CUR: Lazy<Regex> = Lazy::new(|| Regex::new(r"^cur(\d{1,20})$").unwrap());
    let doc = Html::parse_document(html);
    let mut cp = CoursePoints {
        has_locked: false,
        points: Vec::new(),
    };
    for unit in doc.select(&S_CHAPTER_UNIT) {
        for li in unit.select(&S_LI) {
            let Some(point) = li.select(&S_DIV).next() else { continue };
            let Some(id_attr) = point.value().attr("id") else { continue };
            let Some(id) = CUR.captures(id_attr).map(|m| m[1].to_string()) else {
                continue;
            };
            let Some(title_el) = point.select(&S_CLICKTITLE).next() else {
                continue;
            };
            let title = text_of(title_el).replace('\n', "").trim().to_string();
            let hover = point.select(&S_HOVER).next().map(text_of);
            let mut job_count = json!(1);
            let mut need_unlock = false;
            if let Some(jc) = point.select(&S_JOBCOUNT).next() {
                job_count = json!(attr(jc, "value"));
            } else if hover.as_deref().is_some_and(|h| h.contains("解锁")) {
                need_unlock = true;
            }
            let finished = hover.as_deref().is_some_and(|h| h.contains("已完成"));
            if need_unlock {
                cp.has_locked = true;
            }
            let mut o = Obj::new();
            o.insert("id".into(), json!(id));
            o.insert("title".into(), json!(title));
            o.insert("jobCount".into(), job_count);
            o.insert("has_finished".into(), json!(finished));
            o.insert("need_unlock".into(), json!(need_unlock));
            cp.points.push(o);
        }
    }
    cp
}

// ------------------------------------------------------------------ task cards

#[derive(Debug, Default, Clone)]
pub struct CardResult {
    pub jobs: Vec<Obj>,
    pub info: Obj,
}

pub fn decode_course_card(html: &str) -> CardResult {
    trace!("开始解码任务点列表...");
    if html.contains("章节未开放") {
        let mut info = Obj::new();
        info.insert("notOpen".into(), json!(true));
        return CardResult { jobs: vec![], info };
    }
    static MARG: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?s)mArg=\{(.*?)\};").unwrap());
    let compact = html.replace(' ', "");
    let Some(m) = MARG.captures(&compact) else {
        return CardResult::default();
    };
    let Ok(Value::Object(data)) = serde_json::from_str::<Value>(&format!("{{{}}}", &m[1])) else {
        return CardResult::default();
    };
    if data.is_empty() {
        return CardResult::default();
    }
    let info = extract_job_info(&data);
    let cards = data.get("attachments").and_then(Value::as_array).cloned().unwrap_or_default();
    CardResult {
        jobs: process_attachment_cards(cards),
        info,
    }
}

fn extract_job_info(data: &Obj) -> Obj {
    let Some(Value::Object(d)) = data.get("defaults") else {
        return Obj::new();
    };
    if d.is_empty() {
        return Obj::new();
    }
    let mut o = Obj::new();
    for (k, default) in [
        ("ktoken", json!("")),
        ("mtEnc", json!("")),
        ("reportTimeInterval", json!(60)),
        ("defenc", json!("")),
        ("cardid", json!("")),
        ("cpi", json!("")),
        ("qnenc", json!("")),
        ("knowledgeid", json!("")),
    ] {
        o.insert(k.into(), d.get(k).cloned().unwrap_or(default));
    }
    o
}

fn prop(card: &Obj) -> Obj {
    match card.get("property") {
        Some(Value::Object(p)) => p.clone(),
        _ => Obj::new(),
    }
}

fn get_or(card: &Obj, key: &str, default: Value) -> Value {
    card.get(key).cloned().unwrap_or(default)
}

fn truthy(v: Option<&Value>) -> bool {
    crate::util::truthy(v.unwrap_or(&Value::Null))
}

pub fn process_attachment_cards(cards: Vec<Value>) -> Vec<Obj> {
    let mut out = Vec::new();
    for card in cards {
        let Value::Object(mut card) = card else { continue };
        if truthy(card.get("isPassed")) {
            continue;
        }
        if card.get("job").is_none_or(Value::is_null) {
            if let Some(r) = process_read_task(&card) {
                out.push(r);
            }
            continue;
        }
        if let Some(Value::String(oi)) = card.get("otherInfo") {
            let fixed = oi.split('&').next().unwrap_or("").to_string();
            card.insert("otherInfo".into(), json!(fixed));
        }
        let p = prop(&card);
        let card_type = get_str(&card, "type").to_lowercase();
        let prop_type = get_str(&p, "type").to_lowercase();
        let resource_type = get_str(&p, "resourceType").to_lowercase();
        let present = |k: &str| p.get(k).is_some_and(|v| !v.is_null());
        let is_live = card_type.contains("live")
            || prop_type.contains("live")
            || resource_type.contains("live")
            || present("liveId")
            || present("streamName")
            || present("vdoid");
        if is_live {
            out.push(process_live_task(&card));
        } else if card_type == "video" {
            if let Some(j) = process_video_task(&card) {
                out.push(j);
            }
        } else if card_type == "document" {
            out.push(process_document_task(&card));
        } else if card_type == "workid" {
            out.push(process_work_task(&card));
        } else if file_kind(&card) == "document" {
            out.push(process_document_task(&card));
        } else if matches!(file_kind(&card), "audio" | "video") && truthy(card.get("mid")) {
            if let Some(j) = process_video_task(&card) {
                out.push(j);
            }
        } else {
            debug!("Unknown card type: {}", card_type);
            out.push(process_other_task(&card, &card_type));
        }
    }
    out
}

fn card_title(card: &Obj) -> String {
    let p = prop(card);
    for v in [p.get("title"), p.get("name"), card.get("name")].into_iter().flatten() {
        if crate::util::truthy(v) {
            return py_str(v).trim().to_string();
        }
    }
    String::new()
}

fn content_kind(card: &Obj, card_type: &str) -> String {
    let p = prop(card);
    let candidates = [
        Some(json!(card_type)),
        p.get("module").cloned(),
        p.get("type").cloned(),
        p.get("resourceType").cloned(),
        card.get("module").cloned(),
    ];
    for v in candidates.into_iter().flatten() {
        let s = if crate::util::truthy(&v) {
            py_str(&v).trim().to_lowercase()
        } else {
            String::new()
        };
        if !s.is_empty() && !["other", "attachment", "insertinfo"].contains(&s.as_str()) {
            return s;
        }
    }
    card_type.to_string()
}

fn card_jobid(card: &Obj) -> Value {
    card.get("jobid")
        .cloned()
        .unwrap_or_else(|| json!(card.get("id").map(py_str).unwrap_or_default()))
}

fn process_other_task(card: &Obj, card_type: &str) -> Obj {
    let mut o = Obj::new();
    o.insert("type".into(), json!("other"));
    o.insert("card_type".into(), json!(content_kind(card, card_type)));
    o.insert("jobid".into(), card_jobid(card));
    o.insert("name".into(), json!(card_title(card)));
    o.insert("otherinfo".into(), get_or(card, "otherInfo", json!("")));
    o
}

fn process_live_task(card: &Obj) -> Obj {
    let p = prop(card);
    let name = p
        .get("title")
        .cloned()
        .unwrap_or_else(|| p.get("name").cloned().unwrap_or(json!("未知直播")));
    let mut o = Obj::new();
    o.insert("type".into(), json!("live"));
    o.insert("jobid".into(), card_jobid(card));
    o.insert("name".into(), name);
    o.insert("otherinfo".into(), get_or(card, "otherInfo", json!("")));
    o.insert("property".into(), Value::Object(p.clone()));
    o.insert("mid".into(), get_or(card, "mid", json!("")));
    o.insert("objectid".into(), get_or(card, "objectId", json!("")));
    o.insert("aid".into(), get_or(card, "aid", json!("")));
    o.insert("liveId".into(), p.get("liveId").cloned().unwrap_or(Value::Null));
    o.insert("streamName".into(), p.get("streamName").cloned().unwrap_or(Value::Null));
    o
}

fn process_read_task(card: &Obj) -> Option<Obj> {
    let p = prop(card);
    if !(card.get("type").and_then(Value::as_str) == Some("read") && !truthy(p.get("read"))) {
        return None;
    }
    let mut o = Obj::new();
    o.insert("title".into(), get_or(&p, "title", json!("")));
    o.insert("type".into(), json!("read"));
    o.insert("id".into(), get_or(&p, "id", json!("")));
    for (k, src) in [
        ("jobid", "jobid"),
        ("jtoken", "jtoken"),
        ("mid", "mid"),
        ("otherinfo", "otherInfo"),
        ("enc", "enc"),
        ("aid", "aid"),
    ] {
        o.insert(k.into(), get_or(card, src, json!("")));
    }
    Some(o)
}

pub const AUDIO_EXTENSIONS: &[&str] = &[
    ".mp3", ".m4a", ".aac", ".wav", ".flac", ".ogg", ".oga", ".opus", ".wma", ".amr", ".ape",
];
pub const VIDEO_EXTENSIONS: &[&str] = &[
    ".mp4", ".m4v", ".flv", ".f4v", ".mkv", ".mov", ".avi", ".wmv", ".webm", ".ts", ".mpg", ".mpeg", ".3gp", ".rmvb", ".rm", ".vob",
];
pub const DOCUMENT_EXTENSIONS: &[&str] = &[
    ".doc", ".docx", ".dot", ".wps", ".rtf", ".odt", ".ppt", ".pptx", ".pps", ".ppsx", ".pot", ".potx", ".dps", ".odp", ".pdf", ".caj",
    ".txt", ".md", ".xls", ".xlsx", ".csv", ".et", ".ods", ".epub",
];
pub const DOCUMENT_MODULES: &[&str] = &[
    "insertdoc",
    "insertpdf",
    "insertppt",
    "insertword",
    "insertexcel",
    "inserttxt",
    "insertfile",
    "insertattach",
];

fn file_label_for(ext: &str) -> Option<&'static str> {
    Some(match ext {
        ".doc" | ".docx" | ".dot" => "Word 文档",
        ".wps" => "WPS 文档",
        ".rtf" | ".odt" => "文档",
        ".ppt" | ".pptx" | ".pps" | ".ppsx" | ".pot" | ".potx" => "PPT 课件",
        ".dps" => "WPS 演示",
        ".odp" => "演示文稿",
        ".pdf" => "PDF",
        ".caj" => "CAJ 文献",
        ".txt" | ".md" => "文本文件",
        ".xls" | ".xlsx" => "Excel 表格",
        ".csv" | ".ods" => "表格",
        ".et" => "WPS 表格",
        ".epub" => "电子书",
        _ => return None,
    })
}

fn pstr(p: &Obj, k: &str) -> String {
    p.get(k).filter(|v| crate::util::truthy(v)).map(py_str).unwrap_or_default()
}

fn file_name(card: &Obj) -> String {
    let p = prop(card);
    for k in ["name", "title", "fileName", "filename"] {
        let v = pstr(&p, k).trim().to_string();
        if v.contains('.') {
            return v;
        }
    }
    let n = pstr(&p, "name");
    let n = if n.is_empty() { pstr(&p, "title") } else { n };
    n.trim().to_string()
}

fn extension(card: &Obj) -> String {
    let p = prop(card);
    let name = file_name(card).to_lowercase();
    if name.contains('.') {
        let ext = format!(".{}", name.rsplit('.').next().unwrap_or(""));
        let n = ext.chars().count();
        if (2..=6).contains(&n) {
            return ext;
        }
    }
    for k in ["suffix", "fileType", "filetype", "extension"] {
        let v = pstr(&p, k).trim().to_lowercase();
        let v = v.trim_start_matches('.');
        if !v.is_empty() && v.chars().all(char::is_alphanumeric) && v.chars().count() <= 5 {
            return format!(".{v}");
        }
    }
    String::new()
}

fn module_of(card: &Obj) -> String {
    let p = prop(card);
    let m = pstr(&p, "module");
    let m = if m.is_empty() {
        card.get("module")
            .filter(|v| crate::util::truthy(v))
            .map(py_str)
            .unwrap_or_default()
    } else {
        m
    };
    m.to_lowercase()
}

pub fn file_kind(card: &Obj) -> &'static str {
    let module = module_of(card);
    let ext = extension(card);
    let e = ext.as_str();
    if DOCUMENT_MODULES.contains(&module.as_str()) || DOCUMENT_EXTENSIONS.contains(&e) {
        "document"
    } else if module.contains("audio") || AUDIO_EXTENSIONS.contains(&e) {
        "audio"
    } else if module.contains("video") || VIDEO_EXTENSIONS.contains(&e) {
        "video"
    } else {
        ""
    }
}

pub fn file_label(card: &Obj) -> String {
    let ext = extension(card);
    if let Some(l) = file_label_for(&ext) {
        return l.into();
    }
    if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        return format!("{} 音频", ext[1..].to_uppercase());
    }
    if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        return format!("{} 视频", ext[1..].to_uppercase());
    }
    String::new()
}

pub fn media_type(card: &Obj) -> &'static str {
    let module = module_of(card);
    if module.contains("audio") {
        return "Audio";
    }
    if module.contains("video") {
        return "Video";
    }
    let p = prop(card);
    let n = pstr(&p, "name");
    let name = if n.is_empty() { pstr(&p, "title") } else { n }.trim().to_lowercase();
    if AUDIO_EXTENSIONS.iter().any(|e| name.ends_with(e)) {
        return "Audio";
    }
    if VIDEO_EXTENSIONS.iter().any(|e| name.ends_with(e)) {
        return "Video";
    }
    ""
}

fn process_video_task(card: &Obj) -> Option<Obj> {
    let Some(mid) = card.get("mid").cloned() else {
        warn!("出现转码失败视频，已跳过...");
        return None;
    };
    let p = prop(card);
    let mut o = Obj::new();
    o.insert("type".into(), json!("video"));
    o.insert("media".into(), json!(media_type(card)));
    o.insert("jobid".into(), get_or(card, "jobid", json!("")));
    o.insert("name".into(), get_or(&p, "name", json!("")));
    o.insert("otherinfo".into(), get_or(card, "otherInfo", json!("")));
    o.insert("mid".into(), mid);
    o.insert("objectid".into(), get_or(card, "objectId", json!("")));
    o.insert("aid".into(), get_or(card, "aid", json!("")));
    o.insert("playTime".into(), get_or(card, "playTime", json!(0)));
    o.insert("rt".into(), get_or(&p, "rt", json!("")));
    for k in ["attDuration", "attDurationEnc", "videoFaceCaptureEnc"] {
        o.insert(k.into(), get_or(card, k, json!("")));
    }
    Some(o)
}

fn process_document_task(card: &Obj) -> Obj {
    let p = prop(card);
    let mut o = Obj::new();
    o.insert("type".into(), json!("document"));
    o.insert("name".into(), json!(card_title(card)));
    o.insert("jobid".into(), get_or(card, "jobid", json!("")));
    o.insert("otherinfo".into(), get_or(card, "otherInfo", json!("")));
    for k in ["jtoken", "mid", "enc", "aid"] {
        o.insert(k.into(), get_or(card, k, json!("")));
    }
    o.insert("objectid".into(), get_or(&p, "objectid", json!("")));
    o.insert("file_label".into(), json!(file_label(card)));
    o
}

fn process_work_task(card: &Obj) -> Obj {
    let mut o = Obj::new();
    o.insert("type".into(), json!("workid"));
    o.insert("name".into(), json!(card_title(card)));
    o.insert("jobid".into(), get_or(card, "jobid", json!("")));
    o.insert("otherinfo".into(), get_or(card, "otherInfo", json!("")));
    for k in ["mid", "enc", "aid"] {
        o.insert(k.into(), get_or(card, k, json!("")));
    }
    o
}

// ------------------------------------------------------------------ questions

#[derive(Debug, Clone, Default)]
pub struct Question {
    pub id: String,
    pub title: String,
    pub options: String,
    pub qtype: String,
    pub type_code: String,
    /// Filled by the answer step.
    pub answer: String,
    pub extra: Obj,
}

impl Question {
    pub fn to_json(&self) -> Value {
        let mut o = self.extra.clone();
        o.insert("id".into(), json!(self.id));
        o.insert("title".into(), json!(self.title));
        o.insert("options".into(), json!(self.options));
        o.insert("type".into(), json!(self.qtype));
        let mut af = Obj::new();
        af.insert(format!("answer{}", self.id), json!(self.answer));
        af.insert(format!("answertype{}", self.id), json!(self.type_code));
        o.insert("answerField".into(), Value::Object(af));
        Value::Object(o)
    }
}

#[derive(Debug, Clone, Default)]
pub struct QuestionForm {
    /// Every non-answer input of the form, in page order.
    pub fields: Vec<(String, String)>,
    pub questions: Vec<Question>,
}

impl QuestionForm {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
    pub fn set_field(&mut self, name: &str, value: &str) {
        if let Some(slot) = self.fields.iter_mut().find(|(k, _)| k == name) {
            slot.1 = value.to_string();
        } else {
            self.fields.push((name.to_string(), value.to_string()));
        }
    }
    pub fn answerwqbid(&self) -> String {
        let mut s: String = self.questions.iter().map(|q| q.id.as_str()).collect::<Vec<_>>().join(",");
        s.push(',');
        s
    }
}

pub fn decode_questions_info(html: &str) -> Result<QuestionForm> {
    let doc = Html::parse_document(html);
    let form_el = doc.select(&S_FORM).next();
    let mut form = QuestionForm::default();
    if let Some(f) = form_el {
        for input in f.select(&S_INPUT) {
            let Some(name) = input.value().attr("name") else { continue };
            if name.is_empty() || name.contains("answer") {
                continue;
            }
            let value = input.value().attr("value").unwrap_or("").to_string();
            form.set_field(name, &value);
        }
    }
    let decoder = match doc.select(&S_SECRET_STYLE).next() {
        Some(style) => Some(FontDecoder::from_style(&text_of(style))),
        None => {
            warn!("未找到字体文件，可能是未加密的题目不进行解密");
            None
        }
    };
    if let Some(f) = form_el {
        for div in f.select(&S_QUESTION) {
            if let Some(q) = process_question(div, decoder.as_ref())? {
                form.questions.push(q);
            }
        }
    }
    Ok(form)
}

fn process_question(div: ElementRef, decoder: Option<&FontDecoder>) -> Result<Option<Question>> {
    let id = attr(div, "data");
    let Some(timu) = div.select(&S_TIMU).next() else { return Ok(None) };
    let code = attr(timu, "data");
    let qtype = question_type(&code);
    let title = match div.select(&S_TITLE).next() {
        Some(t) => extract_title(t, decoder)?,
        None => String::new(),
    };
    let mut options = Vec::new();
    if let Some(ul) = div.select(&S_UL).next() {
        for li in ul.select(&S_LI) {
            options.push(extract_choice(li, decoder)?);
        }
    }
    options.sort();
    Ok(Some(Question {
        id,
        title,
        options: options.join("\n"),
        qtype: qtype.into(),
        type_code: code,
        ..Default::default()
    }))
}

pub fn question_type(code: &str) -> &'static str {
    match code {
        "0" => "single",
        "1" => "multiple",
        "2" => "completion",
        "3" => "judgement",
        "4" => "shortanswer",
        _ => {
            info!("未知题型代码 -> {}", code);
            "unknown"
        }
    }
}

/// All text (comments included, like BeautifulSoup's descendants) with images kept as tags.
pub fn content_with_images(el: ElementRef) -> String {
    let mut out = String::new();
    for node in el.descendants() {
        match node.value() {
            Node::Text(t) => out.push_str(t),
            Node::Comment(c) => out.push_str(c),
            Node::Element(e) if e.name() == "img" => {
                out.push_str(&format!("<img src=\"{}\">", e.attr("src").unwrap_or("")));
            }
            _ => {}
        }
    }
    out
}

pub fn extract_title(el: ElementRef, decoder: Option<&FontDecoder>) -> Result<String> {
    let cleaned = content_with_images(el).replace(['\r', '\t', '\n'], "");
    match decoder {
        Some(d) => d.decode(&cleaned),
        None => Ok(cleaned),
    }
}

pub fn extract_choice(el: ElementRef, decoder: Option<&FontDecoder>) -> Result<String> {
    let label = el
        .value()
        .attr("aria-label")
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| text_of(el));
    if label.is_empty() {
        return Ok(String::new());
    }
    let mut c: String = label.chars().filter(|ch| !matches!(ch, '\r' | '\t' | '\n')).collect();
    if let Some(d) = decoder {
        c = d.decode(&c)?;
    }
    let mut c = c.trim().to_string();
    if let Some(stripped) = c.strip_suffix("选择") {
        c = stripped.trim_end().to_string();
    }
    for img in el.select(&S_IMG) {
        let src = img.value().attr("src").unwrap_or("");
        if !src.is_empty() && !c.contains(src) {
            c.push_str(&format!(" <img src=\"{src}\">"));
        }
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    //! Ported from tests/test_media_type.py, test_file_types.py, test_chapter_content.py
    //! (kind_from_card_fields) and test_manual_tasks.py (unknown cards, labels).
    use super::*;
    use crate::manual::kind_label;

    fn o(v: Value) -> Obj {
        match v {
            Value::Object(m) => m,
            _ => unreachable!(),
        }
    }

    fn card(card_type: &str, name: &str, module: &str, extra: Value) -> Value {
        let mut p = o(json!({"name": name, "module": module}));
        p.extend(o(extra));
        json!({"type": card_type, "job": true, "jobid": "j1", "mid": "m1",
               "otherInfo": "nodeId_1-x", "jtoken": "t", "property": p})
    }

    fn c(name: &str, module: &str) -> Obj {
        o(card("", name, module, json!({})))
    }

    #[test]
    fn media_type_player_module_wins_then_file_name() {
        assert_eq!(
            media_type(&o(json!({"property": {"module": "insertaudio", "name": "a.mp4"}}))),
            "Audio"
        );
        assert_eq!(
            media_type(&o(json!({"property": {"module": "insertvideo", "name": "a.mp3"}}))),
            "Video"
        );
        assert_eq!(media_type(&o(json!({"property": {"name": "民俗资源与旅游3.5.mp4"}}))), "Video");
        assert_eq!(media_type(&o(json!({"property": {"name": "第一讲 导论.MP3"}}))), "Audio");
        assert_eq!(media_type(&o(json!({"property": {"name": "听力.m4a"}}))), "Audio");
        assert_eq!(media_type(&o(json!({"property": {"name": "第一讲"}}))), "");
        assert_eq!(media_type(&Obj::new()), "");
    }

    #[test]
    fn video_job_carries_its_media_type() {
        let job = process_video_task(&o(json!({"mid": "m", "jobid": "j", "property": {"name": "1.1.mp4"}}))).unwrap();
        assert_eq!(job["media"], "Video");
        // no mid = transcoding failed, skipped
        assert!(process_video_task(&o(json!({"jobid": "j", "property": {"name": "1.1.mp4"}}))).is_none());
    }

    #[test]
    fn file_kinds() {
        for name in [
            "第一章.docx",
            "教案.doc",
            "课件.PPTX",
            "讲义.pdf",
            "说明.txt",
            "成绩.xlsx",
            "资料.wps",
        ] {
            assert_eq!(file_kind(&c(name, "")), "document", "{name}");
        }
        assert_eq!(file_kind(&c("第一章", "insertdoc")), "document");
        assert_eq!(file_kind(&o(card("", "第一章", "", json!({"suffix": "pdf"})))), "document");
        assert_eq!(file_kind(&c("听力练习.mp3", "")), "audio");
        assert_eq!(file_kind(&c("第二讲", "insertaudio")), "audio");
        assert_eq!(file_kind(&c("实验演示.mp4", "")), "video");
        assert_eq!(file_kind(&c("讨论", "insertbbs")), "");
    }

    #[test]
    fn file_labels() {
        assert_eq!(file_label(&c("课件.pptx", "")), "PPT 课件");
        assert_eq!(file_label(&c("讲义.PDF", "")), "PDF");
        assert_eq!(file_label(&c("教案.docx", "")), "Word 文档");
        assert_eq!(file_label(&c("听力.mp3", "")), "MP3 音频");
    }

    #[test]
    fn files_with_unusual_card_types_are_handled() {
        let jobs = process_attachment_cards(vec![
            card("insertdoc", "第一章教案.docx", "", json!({})),
            card("attachment", "期末复习.pdf", "", json!({})),
            card("insertaudio", "英语听力.mp3", "insertaudio", json!({})),
            card("insertbbs", "讨论一", "", json!({})),
        ]);
        let types: Vec<_> = jobs.iter().map(|j| j["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["document", "document", "video", "other"]);
        assert_eq!(jobs[0]["file_label"], "Word 文档");
        assert_eq!(jobs[2]["media"], "Audio");
        let jobs = process_attachment_cards(vec![card("document", "第三章.pptx", "", json!({}))]);
        assert_eq!(
            (jobs[0]["type"].as_str(), jobs[0]["file_label"].as_str()),
            (Some("document"), Some("PPT 课件"))
        );
    }

    #[test]
    fn unknown_card_types_are_kept_not_dropped() {
        let jobs = process_attachment_cards(vec![
            json!({"type": "questionnaire", "job": true, "jobid": "q1", "property": {"title": "课程满意度调查"}}),
            json!({"type": "insertbbs", "job": true, "jobid": "b1", "property": {"name": "第一章讨论"}}),
            json!({"type": "document", "job": true, "jobid": "d1", "property": {"name": "第一章课件.pptx"}}),
        ]);
        let types: Vec<_> = jobs.iter().map(|j| j["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["other", "other", "document"]);
        assert_eq!(jobs[0]["name"], "课程满意度调查");
        assert_eq!(jobs[1]["card_type"], "insertbbs");
        assert_eq!(jobs[2]["name"], "第一章课件.pptx");
    }

    #[test]
    fn kind_comes_from_the_card_fields() {
        let kind = |card: Value, t: &str| kind_label(&process_other_task(&o(card), t));
        assert_eq!(
            kind(json!({"type": "", "property": {"module": "insertsurvey", "title": "课程反馈"}}), ""),
            "问卷"
        );
        assert_eq!(
            kind(json!({"type": "insertbbs", "property": {"title": "讨论一"}}), "insertbbs"),
            "讨论"
        );
        assert_eq!(kind(json!({"type": "inserttext", "property": {}}), "inserttext"), "文字内容");
        assert_eq!(kind(json!({"type": "mystery", "property": {}}), "mystery"), "其他内容（mystery）");
    }

    #[test]
    fn page_without_a_form_has_no_questions() {
        let form = decode_questions_info("<html><body>已截止</body></html>").unwrap();
        assert!(form.questions.is_empty());
    }

    #[test]
    fn manual_list_labels() {
        assert_eq!(kind_label(&o(json!({"type": "document", "file_label": "PDF"}))), "PDF");
        assert_eq!(kind_label(&o(json!({"type": "document"}))), "文档 / 课件");
        assert_eq!(kind_label(&o(json!({"type": "live"}))), "直播");
        assert_eq!(kind_label(&o(json!({"type": "other", "card_type": "insertsurvey"}))), "问卷");
        assert_eq!(kind_label(&o(json!({"type": "other", "card_type": "zzz"}))), "其他内容（zzz）");
    }
}
