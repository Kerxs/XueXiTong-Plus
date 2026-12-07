"""A stand-in task process for the promo screenshots (CHAOXING_DESKTOP_FAKE_WORKER).

Prints what a real run prints (loguru lines, tqdm bars, __CX_WORK_PREVIEW__), with made-up
courses: no network, no account. Runs until the app stops it.
"""
import json
import os
import sys
import time
from datetime import datetime

T0 = time.time()


def log(level: str, source: str, message: str) -> None:
    now = datetime.now().strftime("%Y-%m-%d %H:%M:%S.%f")[:-3]
    print(f"{now} | {level:<8} | {source} - {message}", flush=True)


def bar(name: str, done: float, total: float) -> None:
    pct = int(done * 100 / total)
    filled = "█" * (pct // 10) + " " * (10 - pct // 10)
    clock = lambda s: f"{int(s) // 60:02d}:{int(s) % 60:02d}"
    print(f"{name}: {pct:3d}%|{filled}| {clock(done)}/{clock(total)}", flush=True)


QUESTIONS = [
    {"index": 1, "type": "single", "title": "静电平衡状态下的导体，其内部场强为",
     "options": "A. 处处为零\nB. 处处相等且不为零\nC. 由表面电荷分布决定\nD. 与外电场方向相同",
     "answer": "A", "source": "cover", "origin": "tiku"},
    {"index": 2, "type": "judgement", "title": "导体处于静电平衡时，导体是一个等势体。",
     "options": "", "answer": "true", "source": "cover", "origin": "tiku"},
    {"index": 3, "type": "multiple", "title": "关于静电屏蔽，下列说法正确的是",
     "options": "A. 空腔导体可以屏蔽外电场\nB. 接地的空腔导体可以屏蔽内部电荷的电场\nC. 屏蔽效果与导体厚度成正比\nD. 高压带电作业服利用了静电屏蔽",
     "answer": "ABD", "source": "cover", "origin": "ai"},
    {"index": 4, "type": "single", "title": "孤立导体球带电后，电荷分布在",
     "options": "A. 球心附近\nB. 整个球体内均匀分布\nC. 导体球的外表面\nD. 球体内部靠近表面处",
     "answer": "C", "source": "cover", "origin": "ai"},
]


def preview(name: str, clip: str) -> None:
    base = os.environ.get("PROMO_LECTURE_URL", "")   # the capture script's local file server
    if base:
        url = f"{base}/{clip}.mp4"
        print("__CX_VIDEO_PREVIEW__" + json.dumps({"source": url, "sources": [url], "title": name},
                                                  ensure_ascii=False), flush=True)


def work(phase: str) -> None:
    data = {"phase": phase, "title": "3.2 章节检测"}
    if phase == "filled":
        data.update(cover_rate=100, submit=True, questions=QUESTIONS)
    print("__CX_WORK_PREVIEW__" + json.dumps(data, ensure_ascii=False), flush=True)


def main() -> None:
    log("INFO", "api.base:login:212", "登录成功：张**")
    log("INFO", "main:main:1107", "任务代码：自带版本 1.3.5")
    log("INFO", "main:main:1150", "开始学习课程: 大学物理（上）")
    log("INFO", "main:main:1160", "3 门课程，18 个未完成章节已开放；视频一次播放一个")
    log("INFO", "main:process_chapter:620", "当前章节: 2.4 高斯定理的应用")
    done = "2.4 高斯定理的应用.mp4"
    log("INFO", "api.base:study_video:880", f"开始任务: {done}, 总时长: 612s, 已进行: 540s")
    preview(done, "gauss")
    bar(done, 612, 612)
    log("SUCCESS", "api.base:study_video:930", f"任务完成: {done}")
    log("INFO", "main:process_chapter:620", "当前章节: 3.2 静电场中的导体")
    log("INFO", "api.base:study_document:1302", "开始任务: 3.1 课件《静电场》.pdf")
    log("SUCCESS", "api.base:study_document:1320", "任务完成: 3.1 课件《静电场》.pdf")
    work("filled")
    log("INFO", "api.base:study_work:1680", "章节检测 3.2：4 题全部找到答案（题库 2 题，AI 2 题），正在提交")
    log("SUCCESS", "api.base:study_work:1700", "任务完成: 3.2 章节检测（成绩 100 分）")
    name, total = "3.2 导体的静电平衡.mp4", 754
    log("INFO", "api.base:study_video:880", f"开始任务: {name}, 总时长: {total}s, 已进行: 0s")
    preview(name, "conductor")
    tick = 0
    while True:
        tick += 1
        bar(name, min(total, 286 + tick * 2.0), total)
        if tick == 4:
            work("submitted")
        if tick == 6:
            log("INFO", "api.base:video_progress_log:960", f"视频进度已同步：{name}")
        time.sleep(0.5)


def work_questions() -> None:
    blank = [dict(q, answer="", origin="") for q in QUESTIONS]
    print("__CX_WORK_PREVIEW__" + json.dumps({"phase": "questions", "title": "3.2 章节检测", "cover_rate": 0,
                                              "submit": True, "questions": blank}, ensure_ascii=False), flush=True)


def paced() -> None:
    """PROMO_PACED=1: the same story at screen-recording speed (record.py), about 40 s."""
    s = float(os.environ.get("PROMO_PACE", "1"))
    nap = lambda sec: time.sleep(sec * s)
    log("INFO", "api.base:login:212", "登录成功：张**")
    nap(0.5)
    log("INFO", "main:main:1150", "开始学习课程: 大学物理（上）")
    log("INFO", "main:main:1160", "3 门课程，18 个未完成章节已开放；视频一次播放一个")
    nap(0.6)
    log("INFO", "main:process_chapter:620", "当前章节: 2.4 高斯定理的应用")
    done, total = "2.4 高斯定理的应用.mp4", 612
    log("INFO", "api.base:study_video:880", f"开始任务: {done}, 总时长: {total}s, 已进行: 548s")
    preview(done, "gauss")
    for k in range(17):
        bar(done, 548 + k * 4, total)
        nap(0.25)
    bar(done, total, total)
    log("SUCCESS", "api.base:study_video:930", f"任务完成: {done}")
    nap(0.7)
    log("INFO", "main:process_chapter:620", "当前章节: 3.2 静电场中的导体")
    log("INFO", "api.base:study_document:1302", "开始任务: 3.1 课件《静电场》.pdf")
    nap(0.9)
    log("SUCCESS", "api.base:study_document:1320", "任务完成: 3.1 课件《静电场》.pdf")
    nap(0.4)
    log("INFO", "api.base:study_work:1600", "开始任务: 3.2 章节检测，共 4 题")
    work_questions()
    nap(2.2)
    work("filled")
    log("INFO", "api.base:study_work:1680", "章节检测 3.2：4 题全部找到答案（题库 2 题，AI 2 题），正在提交")
    nap(1.6)
    print("__CX_WORK_PREVIEW__" + json.dumps({"phase": "submitted", "title": "3.2 章节检测"},
                                             ensure_ascii=False), flush=True)
    log("SUCCESS", "api.base:study_work:1700", "任务完成: 3.2 章节检测（成绩 100 分）")
    nap(0.8)
    name, total = "3.2 导体的静电平衡.mp4", 754
    log("INFO", "api.base:study_video:880", f"开始任务: {name}, 总时长: {total}s, 已进行: 0s")
    preview(name, "conductor")
    pos, tick = 0.0, 0
    while True:
        tick += 1
        offline = 14 <= tick < 30          # 网络断开的那一段：进度不动
        if not offline:
            pos = min(total, pos + 2.0)
        bar(name, pos, total)
        if tick == 8:
            log("INFO", "api.base:video_progress_log:960", f"视频进度已同步：{name}")
        if tick == 14:
            log("WARNING", "api.net:wait_for_network:88", "网络连接中断，等待网络恢复后继续…")
        if tick == 24:
            log("WARNING", "api.net:wait_for_network:96", "仍在等待网络恢复（已等待约 2 分钟）")
        if tick == 30:
            log("INFO", "api.net:wait_for_network:104", "网络已恢复（中断约 162 秒），继续任务")
        nap(0.5)


if __name__ == "__main__":
    try:
        paced() if os.environ.get("PROMO_PACED") else main()
    except (KeyboardInterrupt, BrokenPipeError, OSError):
        sys.exit(0)
