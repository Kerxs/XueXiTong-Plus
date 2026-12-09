"""Python results of the answer-matching helpers, for the Rust port (tests/matching_parity.rs)."""
import json
import os
import sys
from difflib import SequenceMatcher

sys.path.insert(0, os.getcwd())
from api import base  # noqa: E402
from api.answer_check import cut, check_answer  # noqa: E402

OUT = os.path.join("rust", "crates", "xxt-core", "tests", "fixtures", "matching.json")

pairs = [("中华人民共和国", "中华民国"), ("abcd", "abce"), ("骨干结构", "⻣干结构"), ("", "x"),
         ("马克思主义基本原理", "马克思主义原理概论"), ("a" * 250 + "b", "b" + "a" * 260), ("正确", "错误"),
         ("社会主义核心价值观", "社会主义核心价值体系"), ("ＡＢＣ１２３", "abc123")]
options = ["A. 马克思主义", "B. 毛泽东思想", "C、邓小平理论", "D 三个代表"]
targets = ["马克思主义", "毛泽东", "邓小平理论体系", "三个代表重要思想", "科学发展观", "A", "⻢克思主义"]
texts = ["A. 骨干（结构）", "  B、Hello World!  ", "⻣干", "Ｆｕｌｌ　ｗｉｄｔｈ", "c) 选项【一】"]
cuts = ["A,B,C", "A\nB", "甲、乙、丙", "single", "  ", "a|b#c", "x - y", "1.5"]

class T:
    true_list = ["yes!"]
    false_list = ["nope"]

checks = [("A", "single"), ("A\nB", "single"), ("对", "single"), ("A,B", "multiple"), ("正确", "judgement"),
          ("nope", "judgement"), ("maybe", "judgement"), ("", "completion"), ("x", "shortanswer")]

record_list = '<span class="viewNum">第1次</span><span class="viewScore">80分</span>' \
              '<span class="viewNum">第2次</span><span class="viewScore">100.0分</span>'
with open(os.path.join("tests", "test_work_marks.py"), encoding="utf-8") as f:
    marks_src = f.read()
ns = {}
exec(compile(marks_src.split("class ")[0], "marks", "exec"), ns)  # RIGHT / WRONG page snippets
detail_pages = [v for k, v in ns.items() if k.isupper() and isinstance(v, str)]
detail_pages.append('<div class="TiMu newTiMu singleQuesId" data="7"><div class="Zy_TItle"><span class="newZy_TItle">【判断题】</span>地球是 <b>圆</b> 的</div>'
                    '<span>我的答案：</span><span class="x">对</span><span>正确答案：</span><span>错</span></div>'
                    '<div class="TiMu singleQuesId" data="8"><p>nothing</p></div>')

out = {
    "ratio": [[a, b, SequenceMatcher(None, a, b).ratio()] for a, b in pairs],
    "best": [[t, base.best_option_by_similarity(t, options)] for t in targets],
    "options": options,
    "normalize_text": [[t, base.normalize_text(t)] for t in texts],
    "normalize_chars": [[t, base.normalize_chars(t)] for t in texts],
    "subseq": [[a, o, base.is_subsequence(a, o)] for a in ["马克思", "毛思想", "xyz", "⻣干"] for o in options + ["骨干结构"]],
    "cut": [[c, cut(c)] for c in cuts],
    "clean": [[c, base.clean_res(c)] for c in ["A. 马克思主义", "B", "c、答案。", "Hello, world!"]],
    "check": [[a, t, check_answer(a, t, T())] for a, t in checks],
    "norm_answer": [[a, base.normalize_answer_text(a)] for a in ["对", " a b ", "A、马克思。", "x", "√", "ABC"]],
    "record_list": base._parse_work_record_list(record_list),
    "record_list_html": record_list,
    "detail": [[p, base._parse_work_record_detail(p)] for p in detail_pages],
}
with open(OUT, "w", encoding="utf-8", newline="\n") as f:
    json.dump(out, f, ensure_ascii=False, indent=1)
print("ok", len(detail_pages))
