"""Record what the Python decoders return for a set of pages, for the Rust port to match.

Run from the repository root with the project venv:
    .venv\\Scripts\\python rust\\tools\\gen_decode_fixtures.py
Writes rust/crates/xxt-core/tests/fixtures/decode.json (and font.json, font.ttf).
"""
import base64
import json
import os
import sys

sys.path.insert(0, os.getcwd())
from api import decode  # noqa: E402
from api import cxsecret_font  # noqa: E402

OUT = os.path.join("rust", "crates", "xxt-core", "tests", "fixtures")

COURSE_LIST = """
<div class="course" id="c1" info="i1" roleid="3">
  <input class="clazzId" value="111"><input class="courseId" value="222">
  <a href="https://x/visit?courseid=222&clazzid=111&cpi=999&ut=s">x</a>
  <span class="course-name" title="高等数学">高等数学</span>
  <p class="margint10" title="描述"></p><p class="color3" title="张老师"></p>
</div>
<div class="course" id="c2" info="i2" roleid="3"><a class="not-open-tip"></a>
  <input class="clazzId" value="1"><input class="courseId" value="2"><a href="?cpi=1&">x</a>
  <span class="course-name" title="未开放"></span><p class="color3" title="t"></p></div>
<div class="course" id="c3" info="i3" roleid="3">
  <input class="clazzId" value="333"><input class="courseId" value="444">
  <a href="https://x/visit?cpi=7&x=1">x</a>
  <span class="course-name" title="大学英语 &amp; 写作">大学英语</span><p class="color3" title="李"></p>
</div>
"""

FOLDERS = """<ul class="file-list"><li fileid="5"><input class="rename-input" value="文件夹A"></li>
<li><input class="rename-input" value="no"></li><li fileid="6"><input class="rename-input" value="B"></li></ul>"""

CHAPTERS = """
<div class="chapter_unit"><ul>
 <li><div id="cur101"><a class="clicktitle">
   1.1 第一节 </a><input class="knowledgeJobCount" value="3"></div></li>
 <li><div id="cur102"><a class="clicktitle">1.2 已完成</a><span class="bntHoverTips">已完成</span></div></li>
 <li><div id="cur103"><a class="clicktitle">1.3 锁</a><span class="bntHoverTips">完成上一章后解锁</span></div></li>
 <li><div class="noid"><a class="clicktitle">x</a></div></li>
</ul></div>
<div class="chapter_unit"><ul><li><div id="cur201"><a class="clicktitle">2.1</a></div></li></ul></div>
"""


def cards_page(cards, defaults=None):
    data = {"attachments": cards}
    if defaults is not None:
        data["defaults"] = defaults
    return "<script>var mArg = " + json.dumps(data, ensure_ascii=False) + ";</script>"


CARDS = [
    {"jobid": "v1", "isPassed": True, "job": True, "type": "video", "mid": "m"},
    {"jobid": "v2", "job": True, "type": "video", "mid": "m2", "objectId": "o2", "otherInfo": "nodeId_1-cpi_2&courseId=3",
     "property": {"name": "第一讲.mp4", "module": "insertvideo", "rt": "0.9"}, "playTime": 12000, "attDuration": "100"},
    {"jobid": "v3", "job": True, "type": "video", "property": {"name": "坏.mp4"}},
    {"jobid": "a1", "job": True, "type": "video", "mid": "m3", "property": {"name": "听力.MP3"}},
    {"jobid": "d1", "job": True, "type": "document", "jtoken": "jt", "property": {"name": "讲义.pdf", "objectid": "od"}},
    {"jobid": "w1", "job": True, "type": "workid", "enc": "e", "property": {"title": "章节测验"}},
    {"jobid": "l1", "job": True, "type": "live", "property": {"title": "直播课", "liveId": 77, "streamName": "s"}},
    {"id": 991, "job": True, "type": "", "property": {"liveId": 1}},
    {"jobid": "f1", "job": True, "type": "attachment", "property": {"name": "课件.pptx", "module": "insertdoc"}},
    {"jobid": "f2", "job": True, "type": "attachment", "mid": "mm", "property": {"title": "音频", "suffix": "mp3"}},
    {"jobid": "q1", "job": True, "type": "questionnaire", "property": {"title": "问卷"}},
    {"id": 5, "job": True, "type": "attachment", "property": {"module": "insertbook", "name": "书"}},
    {"type": "read", "jobid": "r1", "property": {"title": "阅读", "id": "rid", "read": False}},
    {"type": "read", "jobid": "r2", "property": {"read": True}},
    {"jobid": "x", "job": None, "type": "video"},
]

QUESTIONS = """
<form id="f"><input name="courseId" value="1"><input name="answer9" value="x"><input name="workRelationId" value="77">
<input value="noname"><input name="pyFlag" value="">
<div class="TiMu singleQuesId" data="100"><div class="TiMu" data="0"></div>
 <div class="Zy_TItle"><span>【单选题】</span>
 1+1=?<img src="https://p.ananas.chaoxing.com/a.png"><!-- c --></div>
 <ul><li aria-label="B 2选择">B</li><li>A
 1</li><li><img src="/x.png"></li></ul></div>
<div class="singleQuesId" data="101"><div class="TiMu" data="3"></div><div class="Zy_TItle">判断\t对吗</div>
 <ul><li aria-label="对"></li><li aria-label="错"></li></ul></div>
<div class="singleQuesId" data="102"><div class="TiMu" data="9"></div><div class="Zy_TItle">怪题</div></div>
</form>
"""


def dump_card(html):
    jobs, info = decode.decode_course_card(html)
    return {"jobs": jobs, "info": info}


def dump_q(html):
    r = decode.decode_questions_info(html)
    qs = r.pop("questions")
    wq = r.pop("answerwqbid")
    return {"fields": r, "questions": qs, "answerwqbid": wq}


cases = [
    {"fn": "course_list", "input": COURSE_LIST, "expected": decode.decode_course_list(COURSE_LIST)},
    {"fn": "course_folder", "input": FOLDERS, "expected": decode.decode_course_folder(FOLDERS)},
    {"fn": "course_point", "input": CHAPTERS, "expected": decode.decode_course_point(CHAPTERS)},
    {"fn": "course_card", "input": cards_page(CARDS, {"ktoken": "k", "cpi": 5, "knowledgeid": 9}),
     "expected": dump_card(cards_page(CARDS, {"ktoken": "k", "cpi": 5, "knowledgeid": 9}))},
    {"fn": "course_card", "input": "<p>章节未开放</p>", "expected": dump_card("<p>章节未开放</p>")},
    {"fn": "course_card", "input": "<p>nothing</p>", "expected": dump_card("<p>nothing</p>")},
    {"fn": "questions", "input": QUESTIONS, "expected": dump_q(QUESTIONS)},
    {"fn": "questions", "input": "<p>closed</p>", "expected": dump_q("<p>closed</p>")},
]
for path in ("tests/test_work_marks.py",):
    pass

os.makedirs(OUT, exist_ok=True)
with open(os.path.join(OUT, "decode.json"), "w", encoding="utf-8", newline="\n") as f:
    json.dump(cases, f, ensure_ascii=False, indent=1)

# ---- encrypted font: a font whose "uni4E00" glyph is the real "uni4E8C" etc.
from fontTools.fontBuilder import FontBuilder  # noqa: E402
from fontTools.pens.ttGlyphPen import TTGlyphPen  # noqa: E402

table = cxsecret_font.fonthash_dao.char_map


def glyph_from_points(pts):
    pen = TTGlyphPen(None)
    pen.moveTo(pts[0])
    for p in pts[1:]:
        pen.lineTo(p)
    pen.closePath()
    return pen.glyph()


names = [".notdef", "uni5B66", "uni4E60", "uni9053"]
glyphs = {".notdef": glyph_from_points([(0, 0), (10, 0), (10, 10)]),
          "uni5B66": glyph_from_points([(0, 0), (100, 0), (100, 700), (0, 700)]),
          "uni4E60": glyph_from_points([(10, 10), (300, 20), (150, 600)]),
          "uni9053": glyph_from_points([(5, 5), (500, -30), (260, 800), (130, 129), (-200, 40)])}
fb = FontBuilder(1000, isTTF=True)
fb.setupGlyphOrder(names)
fb.setupCharacterMap({0x5B66: "uni5B66", 0x4E60: "uni4E60", 0x9053: "uni9053"})
fb.setupGlyf(glyphs)
fb.setupHorizontalMetrics({n: (600, 0) for n in names})
fb.setupHorizontalHeader(ascent=800, descent=-200)
fb.setupNameTable({"familyName": "T", "styleName": "R"})
fb.setupOS2()
fb.setupPost(keepGlyphNames=True)
ttf_path = os.path.join(OUT, "font.ttf")
fb.save(ttf_path)
with open(ttf_path, "rb") as f:
    data = f.read()
fmap = cxsecret_font.font2map("data:application/font-ttf;charset=utf-8;base64," + base64.b64encode(data).decode())
with open(os.path.join(OUT, "font.json"), "w", encoding="utf-8", newline="\n") as f:
    json.dump({"map": fmap, "kx": cxsecret_font.decrypt({}, "⼈⼝⻢abc")}, f, ensure_ascii=False, indent=1)
print("ok", len(cases), fmap)
