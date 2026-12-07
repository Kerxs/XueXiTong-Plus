# -*- coding: utf-8 -*-
import argparse
import configparser
import enum
import os
import sys
import threading
import time
import traceback
import warnings
from dataclasses import dataclass
from typing import Any
from tqdm import tqdm
from api import manual, net, pause, telemetry
from api.answer import Tiku
from api.base import Chaoxing, Account, StudyResult
from api.exceptions import CaptchaBlocked, LoginError, InputFormatError
from api.logger import logger
from api.notification import Notification
from api.live import Live
from api.live_process import LiveProcessor
from api.process import increase_learning_count_for_course
from core import hotfix

# The phone's Python prints ResourceWarning (unclosed connections) to the run log, in the middle
# of the progress line. They are of no use to users: keep them out on both apps.
warnings.filterwarnings("ignore", category=ResourceWarning)

try:
    from queue import PriorityQueue, ShutDown
except ImportError:
    from queue import PriorityQueue


    class ShutDown(Exception):
        pass


# Exit code for a run that ended on purpose with an explanation (login failed, chapter still failing
# after the re-login): the desktop app must not restart it. Other non-zero codes are unexpected.
EXIT_STOPPED = 2


class RunStopped(Exception):
    """A chapter still failed after the retries, the re-login and the retries after it: stop the run."""


class UserCancelled(Exception):
    """The user chose not to continue at a prompt; exit quietly, it is not an error."""


class ChapterResult(enum.Enum):
    SUCCESS = 0,
    ERROR = 1,
    NOT_OPEN = 2,
    PENDING = 3


def log_error(func):
    def wrapper(*args, **kwargs):
        try:
            func(*args, **kwargs)
        except BaseException as e:
            logger.error(f"Error in thread {threading.current_thread().name}: {e}")
            traceback.print_exception(type(e), e, e.__traceback__)
            raise

    return wrapper


def str_to_bool(value):
    if isinstance(value, bool):
        return value
    return str(value).strip().lower() in {"1", "true", "yes", "y", "on"}


def parse_args():
    """解析命令行参数"""
    parser = argparse.ArgumentParser(
        description="Samueli924/chaoxing",
        formatter_class=argparse.ArgumentDefaultsHelpFormatter,
    )

    parser.add_argument("--use-cookies", action="store_true", help="使用cookies登录")

    parser.add_argument(
        "-c", "--config", type=str, default=None, help="使用配置文件运行程序"
    )
    parser.add_argument("-u", "--username", type=str, default=None, help="手机号账号")
    parser.add_argument("-p", "--password", type=str, default=None, help="登录密码")
    parser.add_argument(
        "-l", "--list", type=str, default=None, help="要学习的课程ID列表, 以 , 分隔"
    )
    parser.add_argument(
        "-s", "--speed", type=float, default=1.0, help="视频播放倍速 (默认1, 最大2)"
    )
    parser.add_argument(
        "-j", "--jobs", type=int, default=4, help="同时进行的章节数 (默认4, 如果一个章节有多个任务点，不会限制同时处理任务点的数量)"
    )

    parser.add_argument(
        "-v",
        "--verbose",
        "--debug",
        action="store_true",
        help="启用调试模式, 输出DEBUG级别日志",
    )
    parser.add_argument(
        "-a", "--notopen-action", type=str, default="retry",
        choices=["retry", "ask", "continue"],
        help="遇到关闭任务点时的行为: retry-重试, ask-询问, continue-继续"
    )

    parser.add_argument("--auto-sign", action="store_true", help="自动签到")
    parser.add_argument(
        "--retry-interval", type=float, default=1.0, help="重试等待时间, 单位秒 (默认1.0)"
    )

    parser.add_argument(
        "-lc",
        "--add-learning-count",
        action="store_true",
        help="开启章节学习次数增加模式",
    )
    parser.add_argument(
        "-tc",
        "--target-count",
        type=int,
        default=100,
        help="章节学习次数目标总次数 (默认100)",
    )

    # 在解析之前捕获 -h 的行为
    if len(sys.argv) == 2 and sys.argv[1] in {"-h", "--help"}:
        parser.print_help()
        sys.exit(0)

    return parser.parse_args()


def load_config_from_file(config_path):
    """从配置文件加载设置"""
    from core import secret

    # 账号、密码、TOKEN、API Key 等加密保存（core/secret.py）；读取时解密，旧版明文顺带加密
    try:
        secret.migrate(config_path)
    except OSError:
        pass
    config = secret.read_config(config_path)

    common_config: dict[str, Any] = {}
    tiku_config: dict[str, Any] = {}
    notification_config: dict[str, Any] = {}

    # 检查并读取common节
    if config.has_section("common"):
        common_config = dict(config.items("common"))
        # 处理course_list，将字符串转换为列表
        if "course_list" in common_config and common_config["course_list"]:
            common_config["course_list"] = [item.strip() for item in common_config["course_list"].split(",") if
                                            item.strip()]
        # 处理speed，将字符串转换为浮点数
        if "speed" in common_config:
            common_config["speed"] = float(common_config["speed"])
        if "jobs" in common_config:
            common_config["jobs"] = int(common_config["jobs"])
        # 处理notopen_action，设置默认值为retry
        if "notopen_action" not in common_config:
            common_config["notopen_action"] = "retry"
        if "retry_interval" in common_config:
            common_config["retry_interval"] = float(common_config["retry_interval"])
        else:
            common_config["retry_interval"] = 5.0
        if "work_max_retries" in common_config:
            try:
                common_config["work_max_retries"] = int(common_config["work_max_retries"])
            except ValueError:
                common_config["work_max_retries"] = 3
        else:
            common_config["work_max_retries"] = 3
        if "work_redo_enabled" in common_config:
            common_config["work_redo_enabled"] = str_to_bool(common_config["work_redo_enabled"])
        if "use_cookies" in common_config:
            common_config["use_cookies"] = str_to_bool(common_config["use_cookies"])
        if "add_learning_count" in common_config:
            common_config["add_learning_count"] = str_to_bool(common_config["add_learning_count"])
        if "target_count" in common_config:
            common_config["target_count"] = int(common_config["target_count"])
        if "username" in common_config and common_config["username"] is not None:
            common_config["username"] = common_config["username"].strip()
        if "password" in common_config and common_config["password"] is not None:
            common_config["password"] = common_config["password"].strip()

    # 检查并读取tiku节
    if config.has_section("tiku"):
        tiku_config = dict(config.items("tiku"))
        # 处理数值类型转换
        for key in ["delay", "cover_rate"]:
            if key in tiku_config:
                tiku_config[key] = float(tiku_config[key])

    # 检查并读取notification节
    if config.has_section("notification"):
        notification_config = dict(config.items("notification"))

    return common_config, tiku_config, notification_config


def build_config_from_args(args):
    """从命令行参数构建配置"""
    common_config = {
        "use_cookies": args.use_cookies,
        "username": args.username,
        "password": args.password,
        "course_list": [item.strip() for item in args.list.split(",") if item.strip()] if args.list else None,
        "speed": args.speed or 1.0,
        "jobs": args.jobs,
        "notopen_action": args.notopen_action or "retry",
        "retry_interval": args.retry_interval or 1.0,
        "add_learning_count": args.add_learning_count,
        "target_count": args.target_count,
    }
    return common_config, {}, {}


def init_config():
    """初始化配置"""
    args = parse_args()

    if args.config:
        common_config, tiku_config, notification_config = load_config_from_file(args.config)
    else:
        common_config, tiku_config, notification_config = build_config_from_args(args)
    register_config_secrets(common_config, tiku_config, notification_config)
    return common_config, tiku_config, notification_config, args.config


def register_config_secrets(common_config, tiku_config, notification_config) -> None:
    """Account, keys, tokens and push addresses never appear in logs or push messages (api/logger.redact)."""
    from api.logger import register_secret

    register_secret(common_config.get("username"))
    register_secret(common_config.get("password"))
    for key in ("tokens", "key", "siliconflow_key", "go_authorization"):
        for part in str(tiku_config.get(key) or "").split(","):
            register_secret(part)
    from core import aiproviders

    for backup in aiproviders.parse(tiku_config.get(aiproviders.CONFIG_KEY, "")):
        register_secret(backup["key"])
    register_secret(notification_config.get("url"))


def init_chaoxing(common_config, tiku_config, config_path=None):
    """初始化超星实例"""
    username = common_config.get("username", "")
    password = common_config.get("password", "")
    use_cookies = common_config.get("use_cookies", False)

    # 如果没有提供用户名密码，从命令行获取
    if (not username or not password) and not use_cookies:
        username = input("请输入你的手机号, 按回车确认\n手机号:")
        password = input("请输入你的密码, 按回车确认\n密码:")

    account = Account(username, password)

    # 设置题库
    tiku = Tiku.get_tiku_from_config(tiku_config, config_path=config_path)  # 载入题库
    tiku.init_tiku()  # 初始化题库

    # 获取查询延迟设置

    # 检查大模型连接（如果使用的是大模型题库）
    # 根据配置文件中的 provider 判断是否为大模型题库
    provider = tiku_config.get('provider', '')
    provider_list = [name.strip() for name in provider.split(',') if name.strip()]
    if any(name in ['AI', 'SiliconFlow'] for name in provider_list):
        check_connection = tiku_config.get('check_llm_connection', 'true').lower() == 'true'
        if check_connection:
            logger.info(f'正在验证大模型配置 (provider={provider})...')
            if not tiku.check_llm_connection():
                logger.error('大模型连接检查失败')
                choice = input('大模型连接检查失败，无法准确答题，是否继续运行？(Y/n): ').strip().lower()
                # 直接回车默认继续运行
                if choice not in ('', 'y', 'yes'):
                    raise UserCancelled('大模型连接检查未通过，已按你的选择停止运行。请在 设置 → 高级选项 → 答题来源 中检查接口地址、API Key 和模型名称')
                logger.info('用户选择继续运行...')

    query_delay = tiku_config.get("delay", 0)

    # 章节检测答错后允许的最大重做次数（答错时反馈给AI并重新提交，直到全部正确）
    work_max_retries = common_config.get("work_max_retries", 3)

    # 是否允许自动重做(默认false: 仅检查并记录成绩, 适用于只允许作答一次的课程)
    work_redo_enabled = common_config.get("work_redo_enabled", True)

    # 实例化超星API
    chaoxing = Chaoxing(
        account=account,
        tiku=tiku,
        query_delay=query_delay,
        work_max_retries=work_max_retries,
        work_redo_enabled=work_redo_enabled,
    )

    return chaoxing


AUTOMATED_JOB_TYPES = ("video", "workid")
# 课件 / 文档 (设置 → 自动完成): opened once so 学习通 records them; main() sets it from the config.
AUTO_DOCUMENTS = True
# 直播 (设置 → 自动完成): the watch time is reported minute by minute for the stream's length.
AUTO_LIVE = True
# Videos, audio and live streams are watched one at a time across all chapters (设置 → 自动完成 →
# 同时看多个视频 turns it off). Several people report 学习通 resetting the watched progress ("回溯")
# after videos were played side by side (upstream Samueli924/chaoxing #588 / #641); quizzes,
# documents and the rest still run in parallel.
PARALLEL_MEDIA = False
MEDIA_TYPES = ("video", "live")
MEDIA_LOCK = threading.Lock()


def _automated(job: dict) -> bool:
    kind = job.get("type")
    return (kind in AUTOMATED_JOB_TYPES or (kind == "document" and AUTO_DOCUMENTS)
            or (kind == "live" and AUTO_LIVE))


def process_job(chaoxing: Chaoxing, course: dict, job: dict, job_info: dict, speed: float,
                point: dict | None = None) -> StudyResult:
    """One task point. Videos / audio / live streams wait for their turn (MEDIA_LOCK) unless
    PARALLEL_MEDIA: only one plays at a time."""
    if job.get("type") in MEDIA_TYPES and not PARALLEL_MEDIA and _automated(job):
        with MEDIA_LOCK:
            return _process_job(chaoxing, course, job, job_info, speed, point)
    return _process_job(chaoxing, course, job, job_info, speed, point)


def _process_job(chaoxing: Chaoxing, course: dict, job: dict, job_info: dict, speed: float,
                 point: dict | None = None) -> StudyResult:
    """处理单个任务点：自动完成视频（含音频）和章节检测，其他内容提醒用户手动完成"""
    # 桌面版暂停时，不开始新的任务点
    pause.wait_if_paused()
    if not _automated(job):
        # 阅读、直播、问卷、讨论等（以及关闭了自动完成的课件）：通知 / 界面提示用户手动完成，不重试
        manual.report(course, point or {}, job)
        return StudyResult.SUCCESS
    # 视频任务
    if job["type"] == "video":
        logger.trace(f"识别到视频任务, 任务章节: {course['title']} 任务ID: {job['jobid']}")
        # 音频和视频的任务点类型都是 video：按任务卡片（播放模块 / 文件名）判断是哪一种。
        # 判断得出时只按这一种处理，不再“视频失败就当音频再报一遍”（视频按音频上报平台不会确认，
        # 还可能触发验证码）；卡片看不出来时才沿用原来的先视频、再音频。
        media = job.get("media", "")
        if media in ("Video", "Audio"):
            video_result = chaoxing.study_video(course, job, job_info, _speed=speed, _type=media)
        else:
            video_result = chaoxing.study_video(
                course, job, job_info, _speed=speed, _type="Video"
            )
            if video_result.is_failure():
                logger.warning("无法从任务卡片判断是视频还是音频，视频方式失败，正在尝试按音频处理")
                video_result = chaoxing.study_video(
                    course, job, job_info, _speed=speed, _type="Audio")
        if video_result.is_failure():
            logger.warning(
                f"出现异常任务 -> 任务章节: {course['title']} 任务ID: {job['jobid']}, 已跳过"
            )
        else:
            manual.resolve(course, job.get("name", ""))     # a "needs a captcha" reminder is taken back
        return video_result
    # 文档任务
    elif job["type"] == "document":
        logger.trace(f"识别到文档任务, 任务章节: {course['title']} 任务ID: {job['jobid']}")
        result = chaoxing.study_document(course, job)
        if result.is_failure():
            # 打开失败也不让章节一直重试：提醒用户自己点开
            logger.warning(f"课件「{job.get('name', '')}」未能自动完成，已加入需要手动完成的列表")
            manual.report(course, point or {}, job)
            return StudyResult.SUCCESS
        logger.info(f"已完成{job.get('file_label') or '课件'}: {job.get('name', '')}")
        return result
    # 测验任务
    elif job["type"] == "workid":
        logger.trace(f"识别到章节检测任务, 任务章节: {course['title']}")
        result = chaoxing.study_work(course, job, job_info)
        if result == StudyResult.NEEDS_USER:
            # 没有题目 / 已截止：提醒用户去看一下，不算失败，不重试（以前会一直重试直到停止运行）
            manual.report(course, point or {}, {**job, "card_type": f"workid-{job.get('work_problem', 'empty')}"})
            return StudyResult.SUCCESS
        return result
    # 阅读任务
    elif job["type"] == "read":
        logger.trace(f"识别到阅读任务, 任务章节: {course['title']}")
        return chaoxing.study_read(course, job, job_info)
    # 直播任务
    elif job["type"] == "live":
        logger.trace(f"识别到直播任务, 任务章节: {course['title']} 任务ID: {job['jobid']}")
        from api.live_process import LiveResult

        name = job.get("name") or "直播"
        outcome = "任务未完成"
        live = None
        try:
            live = Live(attachment=job, course_id=course.get("courseId"), defaults={
                "userid": chaoxing.get_uid(), "clazzId": course.get("clazzId"),
                "knowledgeid": job_info.get("knowledgeid")})
            result = LiveProcessor.run_live(live, passed=lambda: chaoxing._card_passed(course, job))
            if result == LiveResult.DONE:
                outcome = "任务完成" if live_confirmed(chaoxing, course, job, live) else "任务待确认"
                return StudyResult.SUCCESS
            # not started yet / ended without a replay / reports refused: the user has to look
            manual.report(course, point or {}, job)
            return StudyResult.SUCCESS
        except Exception as e:
            logger.error(f"处理直播任务时出错: {type(e).__name__}: {e}")
            return StudyResult.ERROR
        finally:
            # the progress row opened by "开始任务" is closed, however the stream ended
            if getattr(live, "started", False):
                logger.info("{}: {}", outcome, name)

    logger.error(f"未知任务类型: {job['type']}")
    return StudyResult.ERROR


LIVE_CONFIRM_WAITS = (0, 5, 10)      # seconds before each look at the task point after a live stream


def live_confirmed(chaoxing, course, job, live, sleep=time.sleep) -> bool:
    """Whether a live stream that was watched to its length counts as finished. 学习通 showing the
    task point as passed settles it. When the task point cannot be read or found on the page, the
    watch time decides: finished when every report was accepted. Only a task point that is there
    and still not passed after a few looks is left as 待确认."""
    state = None
    for wait in LIVE_CONFIRM_WAITS:
        if wait:
            sleep(wait)
        state = chaoxing._card_state(course, job)
        if state is not False:
            break
    if state is True:
        return True
    if state is None and getattr(live, "all_accepted", False):
        logger.info("直播观看时长已全部提交: {}", job.get("name") or "直播")
        return True
    return False


SSL_LOGIN_HINT = ("无法建立到学习通的加密连接（SSL 错误）。常见原因是代理、VPN、抓包工具，"
                  "或杀毒软件的“HTTPS 扫描 / 网页防护”拦截了连接，请关闭后再试；"
                  "也请检查电脑的日期和时间是否正确。")


def is_ssl_error(e: BaseException) -> bool:
    """requests' SSLError, or an ssl.SSLError anywhere in the exception's cause chain."""
    import ssl

    import requests

    seen = 0
    while e is not None and seen < 10:
        if isinstance(e, (ssl.SSLError, requests.exceptions.SSLError)):
            return True
        e = e.__cause__ or e.__context__
        seen += 1
    return False


def login_at_start(chaoxing, use_cookies) -> None:
    """Log in before the run, 3 tries. No network: wait for it. An SSL error (the network is there
    but the encrypted connection is broken: proxy, packet capture, antivirus HTTPS scanning) is not
    waited for, and ends as a LoginError with a hint instead of a crash (9 crash records)."""
    state = None
    for attempt in range(3):
        try:
            state = chaoxing.login(login_with_cookies=use_cookies)
            break
        except Exception as e:
            if is_ssl_error(e):
                if attempt == 2:
                    raise LoginError(SSL_LOGIN_HINT) from e
                logger.warning("连接学习通时加密连接出错，稍后重试: {}", type(e).__name__)
                time.sleep(5)
                continue
            if attempt == 2 or not net.is_network_error(e):
                raise
            net.wait_for_network()
    if not state["status"]:
        raise LoginError(state["msg"])


# 验证码过不去时：等多久再重新登录、每次运行最多重新开始几次（之后提醒用户手动处理这个视频）
CAPTCHA_COOLDOWN = 30
MAX_CAPTCHA_RESTARTS = 3


@dataclass
class ChapterTask:
    index: int
    point: dict[str, Any]
    course: dict[str, Any]
    result: ChapterResult = ChapterResult.PENDING
    tries: int = 0
    relogged: bool = False      # already retried after logging in again
    last_error: str = ""

    def __lt__(self, other):
        """比较两个任务的索引大小，用于优先级队列排序."""
        if not isinstance(other, ChapterTask):
            return NotImplemented
        return self.index < other.index


class JobProcessor:
    def __init__(self, chaoxing: Chaoxing, tasks: list[ChapterTask], config: dict[str, Any]):
        """初始化任务处理器."""
        if "jobs" not in config or not config["jobs"]:
            config["jobs"] = 4

        self.chaoxing = chaoxing
        self.speed = config["speed"]
        self.max_tries = 5
        self.tasks = tasks
        self.failed_tasks: list[ChapterTask] = []
        self.task_queue: PriorityQueue[ChapterTask] = PriorityQueue()
        self.retry_queue: PriorityQueue[ChapterTask] = PriorityQueue()
        self.wait_queue: PriorityQueue[ChapterTask] = PriorityQueue()
        self.threads: list[threading.Thread] = []
        self.worker_num = config["jobs"]
        self.config = config
        self.retry_interval = config.get("retry_interval", 1.0)
        # 重试 max_tries 次仍失败：重新登录、重新读取章节，再试 max_tries 次；还不行就停止运行
        self.stop_reason = ""
        self._relogin_lock = threading.Lock()
        self._last_relogin = 0.0
        self._captcha_restarts = 0
        self._captcha_lock = threading.Lock()
        # Chapters 学习通 has not opened yet (闯关: the next one opens when the one before is finished) wait
        # here instead of being handed to a worker that can only find them closed. Per course:
        # the waiting chapters in order, and how many of its chapters are queued or being worked on.
        self._sched_lock = threading.RLock()
        self._held: dict[str, list[ChapterTask]] = {}
        self._active: dict[str, int] = {}

    @staticmethod
    def _course_key(task: ChapterTask) -> str:
        return f"{task.course.get('courseId', '')}/{task.course.get('clazzId', '')}"

    def _enqueue(self, task: ChapterTask) -> None:
        self._active[self._course_key(task)] = self._active.get(self._course_key(task), 0) + 1
        self.task_queue.put(task)

    def _release(self, key: str) -> None:
        """Nothing of this course is in progress any more: read its chapter list again and queue the
        chapters that have opened. If none shows as open, the next one is tried anyway (the list does
        not mark every closed chapter); 学习通's answer for it decides about the rest."""
        with self._sched_lock:
            held = self._held.get(key) or []
            if not held or self._active.get(key, 0) > 0 or self.stop_reason:
                return
            try:
                course = held[0].course
                points = self.chaoxing.get_course_point(course["courseId"], course["clazzId"], course["cpi"])["points"]
                fresh = {pt.get("id"): pt for pt in points}
            except Exception as e:
                logger.debug(f"重新读取章节列表失败，按原来的章节信息继续: {type(e).__name__}: {e}")
                fresh = {}
            for task in held:
                if task.point.get("id") in fresh:
                    task.point = fresh[task.point.get("id")]
            ready = [t for t in held if not t.point.get("need_unlock")] or held[:1]
            for task in ready:
                held.remove(task)
                self._enqueue(task)

    def _hold(self, task: ChapterTask) -> None:
        """Not open yet while earlier chapters of the course are still being worked on: wait for them."""
        with self._sched_lock:
            key = self._course_key(task)
            self._held.setdefault(key, []).append(task)
            self._held[key].sort()
            self._active[key] = max(0, self._active.get(key, 0) - 1)
        self.task_queue.task_done()

    def _others_active(self, task: ChapterTask) -> bool:
        with self._sched_lock:
            return self._active.get(self._course_key(task), 0) > 1

    def _drop_locked(self, task: ChapterTask) -> None:
        """This chapter stayed closed with nothing before it left to do: the chapters after it that are
        still locked cannot open in this run. One line for all of them instead of five tries each."""
        with self._sched_lock:
            held = self._held.get(self._course_key(task)) or []
            locked = [t for t in held if t.point.get("need_unlock")]
            if not locked:
                return
            for t in locked:
                held.remove(t)
        logger.warning("{}：「{}」未开放，后面还有 {} 个章节要等它完成后才开放，本次不再逐个尝试",
                       task.course["title"], task.point["title"], len(locked))

    def _done(self, task: ChapterTask) -> None:
        """The chapter is finished for this run (done, skipped or given up). Chapters that were waiting
        for it are queued BEFORE the queue's count goes down, so the run does not end early."""
        with self._sched_lock:
            key = self._course_key(task)
            self._active[key] = max(0, self._active.get(key, 0) - 1)
            self._release(key)
        self.task_queue.task_done()

    def run(self):
        with self._sched_lock:
            waiting = 0
            for task in sorted(self.tasks):
                if task.point.get("need_unlock") and not task.point.get("has_finished"):
                    self._held.setdefault(self._course_key(task), []).append(task)
                    waiting += 1
                else:
                    self._enqueue(task)
            for key in list(self._held):
                self._release(key)          # a course with nothing open: try its first chapter
        if waiting:
            todo = sum(1 for t in self.tasks if not t.point.get("has_finished")) - waiting
            logger.info("同时进行最多 {} 个章节：{} 门课程，{} 个未完成章节已开放，{} 个章节等前面的完成后才开放",
                        self.worker_num, len({self._course_key(t) for t in self.tasks}), max(0, todo), waiting)

        for i in range(self.worker_num):
            thread = threading.Thread(target=self.worker_thread, daemon=True)
            self.threads.append(thread)
            thread.start()

        threading.Thread(target=self.retry_thread, daemon=True).start()

        # task_queue.join(), but give up waiting once the run has to stop
        while not self.stop_reason:
            with self.task_queue.all_tasks_done:
                if not self.task_queue.unfinished_tasks:
                    break
                self.task_queue.all_tasks_done.wait(timeout=0.5)
        time.sleep(0.5)
        if hasattr(self.task_queue, "shutdown"):
            self.task_queue.shutdown()
        if self.stop_reason:
            raise RunStopped(self.stop_reason)

    def _relogin(self, force: bool = False) -> str:
        """Log in again (once for all workers within a minute; ``force``: within 20 s).
        Returns why it failed, "" when it worked."""
        with self._relogin_lock:
            if time.time() - self._last_relogin < (20 if force else 60):
                return ""           # another chapter just did it
            logger.warning("多次重试失败，正在重新登录学习通…")
            state = None
            for attempt in range(3):
                try:
                    state = self.chaoxing.login(login_with_cookies=str_to_bool(self.config.get("use_cookies", False)))
                    break
                except Exception as e:
                    # A dropped connection is not a failed login: wait for the network and try again
                    # (the run used to stop here: "重新登录时出错：ConnectionError").
                    if net.is_network_error(e) and attempt < 2:
                        logger.warning("重新登录时网络出错，等网络恢复后再试: {}", type(e).__name__)
                        net.wait_for_network()
                        time.sleep(3)
                        continue
                    return f"重新登录时出错：{type(e).__name__}: {e}"
            if not state.get("status"):
                return f"重新登录失败：{state.get('msg') or '原因未知'}"
            self._last_relogin = time.time()
            telemetry.count("relogin")
            logger.info("已重新登录")
            return ""

    MANUAL_RELOGIN_EVERY = 600      # seconds: logging in again to confirm a reminder, at most this often
    _manual_relogin_at = 0.0

    def _manual_left(self, task: ChapterTask, waiting: dict) -> tuple[dict, dict, dict]:
        """Read the chapter again: reminders whose task point 学习通 no longer lists as unfinished are
        taken back. Returns (what is still there, its fresh jobs by key) and the chapter's job info."""
        jobs, info = self.chaoxing.get_job_list(task.course, task.point)
        if info.get("notOpen"):
            return waiting, {}, info
        fresh = {str(j.get("jobid")): j for j in jobs}
        left, found = {}, {}
        for key, entry in waiting.items():
            job = fresh.get(str(entry["job"].get("jobid")))
            if job is None:
                manual.dismiss(key)
            else:
                left[key], found[key] = entry, job
        return left, found, info

    def _settle_manual(self, task: ChapterTask) -> None:
        """The chapter's "可能需要手动" reminders are looked at again before they become popups: the
        chapter is reloaded; when they are still there, log in again (not more often than every ten
        minutes) and reload; what the program can do itself is tried once more. Only what is left
        after that is announced (api/manual.confirm)."""
        waiting = manual.pending(task.course, task.point)
        if not waiting:
            return
        try:
            waiting, found, info = self._manual_left(task, waiting)
            if waiting and time.time() - self._manual_relogin_at >= self.MANUAL_RELOGIN_EVERY:
                self._manual_relogin_at = time.time()
                logger.info("仍有 {} 项内容没有完成，重新登录后再确认一次", len(waiting))
                if not self._relogin(force=True):
                    waiting, found, info = self._manual_left(task, waiting)
            again = [key for key in waiting if key in found and _automated(found[key])]
            if again:
                for key in again:
                    process_job(self.chaoxing, task.course, found[key], info, self.speed, task.point)
                waiting, found, info = self._manual_left(task, waiting)
        except Exception as e:  # noqa: BLE001 - confirming must never fail the chapter
            logger.debug("确认手动内容时出错: {}: {}", type(e).__name__, e)
        for key in waiting:
            manual.confirm(key)

    def _refresh_point(self, task: ChapterTask) -> None:
        """Read the course's chapter list again after logging in, and use the fresh entry for this chapter."""
        try:
            points = self.chaoxing.get_course_point(
                task.course["courseId"], task.course["clazzId"], task.course["cpi"])["points"]
        except Exception as e:
            logger.warning("重新读取章节列表失败，沿用原来的章节信息: {}: {}", type(e).__name__, e)
            return
        fresh = next((p for p in points if p.get("id") == task.point.get("id")), None)
        if fresh:
            task.point = fresh

    def _stop(self, task: ChapterTask, why: str) -> None:
        telemetry.count("run.stopped")
        name = f"{task.course['title']} - {task.point['title']}"
        self.stop_reason = (
            f"章节“{name}”重试 {self.max_tries} 次失败，重新登录后又重试 {self.max_tries} 次仍然失败，已停止运行。"
            if not why else f"章节“{name}”重试 {self.max_tries} 次失败，{why}，已停止运行。"
        )
        if task.last_error:
            self.stop_reason += f"最后一次错误：{task.last_error}。"
        self.stop_reason += ("可能是学习通接口有变化、账号被限制，或这一章需要手动处理。"
                             "请先在学习通里打开这一章看看能否正常学习，稍后再开始运行。")

    def _captcha_restart(self, task: ChapterTask, exc: CaptchaBlocked) -> None:
        """A captcha that could not be passed: wait, log in again and start the chapter over
        (not counted as a try). After MAX_CAPTCHA_RESTARTS in a run the video is left for the user."""
        with self._captcha_lock:
            self._captcha_restarts += 1
            restarts = self._captcha_restarts
        name = f"{task.course['title']} - {task.point['title']}"
        if restarts > MAX_CAPTCHA_RESTARTS:
            # counted as a skip, not a restart (it used to be counted as a restart before this check)
            telemetry.count("captcha.skipped")
            logger.warning(f"本次运行已因验证码重新开始 {MAX_CAPTCHA_RESTARTS} 次，跳过「{exc.job_name}」，请到学习通打开播放一下")
            manual.report(task.course, task.point, {"type": "other", "card_type": "captcha",
                                                     "jobid": exc.job_name, "name": exc.job_name}, urgent=True)
            self._done(task)
            return
        telemetry.count("captcha.restart")
        logger.warning(f"遇到验证码且无法通过，{CAPTCHA_COOLDOWN} 秒后重新登录并重新开始本章: {name}"
                       f"（第 {restarts}/{MAX_CAPTCHA_RESTARTS} 次）")
        waited = 0
        while waited < CAPTCHA_COOLDOWN and not self.stop_reason:
            pause.wait_if_paused()
            time.sleep(1)
            waited += 1
        problem = self._relogin(force=True)
        if problem:
            self._count_failed(task)
            self.failed_tasks.append(task)
            self._stop(task, problem)
            self._done(task)
            return
        self.retry_queue.put(task)

    @staticmethod
    def _count_failed(task: ChapterTask) -> None:
        """The chapter is given up: what still failed in it counts as failed, once."""
        for kind in task.point.get("_failed_kinds") or ():
            telemetry.count(f"{kind}.fail")

    def _same_work_failure(self, task: ChapterTask) -> bool:
        """The last max_tries attempts all failed the same way, and only on 章节检测 with a known reason
        (not an exception, not a network error: those raise and are retried without a try). Logging in
        again and five more tries would fail the same way: 1.3.3 had one course do that on every
        chapter (448 retries and 27 re-logins in two days)."""
        attempts = task.point.get("_attempts") or []
        if len(attempts) < self.max_tries:
            return False
        last = attempts[-self.max_tries:]
        if any(a != last[0] for a in last):
            return False
        parts = [p.split("|", 2) for p in last[0]]
        return all(len(p) == 3 and p[0] == "workid" and p[2] for p in parts)

    def _leave_work_to_user(self, task: ChapterTask) -> None:
        """Stop retrying a 章节检测 that keeps failing for the same reason: remind the user, go on."""
        job = task.point.get("_failed_work") or {}
        reason = str(job.get("_work_err") or "").split(":", 1)
        detail = reason[1] if len(reason) > 1 and reason[1] else reason[0]
        logger.warning("章节检测「{}」连续 {} 次因同样原因失败（{}），程序做不了，请到学习通手动完成；其他章节继续",
                       job.get("name") or job.get("jobid") or task.point["title"], self.max_tries, detail)
        telemetry.count("workid.stuck")
        self._count_failed(task)
        manual.report(task.course, task.point, {**job, "card_type": "workid-error"}, urgent=True)
        self._done(task)

    def _give_up_or_relogin(self, task: ChapterTask) -> None:
        """task failed max_tries times: log in again and retry it, or stop the run."""
        if task.relogged:
            self._count_failed(task)
            self.failed_tasks.append(task)
            self._stop(task, "")
            self._done(task)
            return
        problem = self._relogin()
        if problem:
            self._count_failed(task)
            self.failed_tasks.append(task)
            self._stop(task, problem)
            self._done(task)
            return
        self._refresh_point(task)
        task.relogged = True
        task.tries = 0
        logger.info("重新登录后再试 {} 次: {} - {}", self.max_tries, task.course["title"], task.point["title"])
        self.retry_queue.put(task)

    @log_error
    def worker_thread(self):
        while True:
            try:
                task = self.task_queue.get()
            except ShutDown:
                logger.info("Queue shut down")
                return
            if self.stop_reason:        # the run is stopping: start nothing new
                self._done(task)
                return

            try:
                task.result = process_chapter(self.chaoxing, task.course, task.point, self.speed)
            except CaptchaBlocked as e:
                self._captcha_restart(task, e)
                continue
            except Exception as e:
                # An exception used to end this worker thread, leaving its chapter unfinished in the
                # queue: task_queue.join() then waited forever and the run hung.
                if net.is_network_error(e):
                    net.wait_for_network()
                    # A network outage is not the chapter's fault: retry it without using a try.
                    self.retry_queue.put(task)
                    continue
                logger.error("处理章节出错: {} - {}: {}: {}", task.course["title"], task.point["title"],
                             type(e).__name__, e)
                task.last_error = f"{type(e).__name__}: {e}"
                task.point.setdefault("_attempts", []).append((f"exception|{type(e).__name__}",))
                task.result = ChapterResult.ERROR

            match task.result:
                case ChapterResult.SUCCESS:
                    logger.debug("Task success: {} - {}", task.course["title"], task.point["title"])
                    self._settle_manual(task)
                    self._done(task)
                    logger.debug(f"unfinished task: {self.task_queue.unfinished_tasks}")

                case ChapterResult.NOT_OPEN:
                    if self._others_active(task):
                        # Earlier chapters of this course are still in progress: it may open when they
                        # are done. Wait for them (not a try, nothing logged per attempt).
                        logger.debug("章节未开启，等前面的章节完成后再试: {} - {}", task.course["title"], task.point["title"])
                        self._hold(task)
                        continue

                    if self.config["notopen_action"] == "continue":
                        logger.warning("章节未开启: {} - {}, 正在跳过", task.course["title"], task.point["title"])
                        self._drop_locked(task)
                        self._done(task)
                        continue

                    task.tries += 1
                    if task.tries >= self.max_tries:
                        logger.error(
                            "章节未开启: {} - {} 可能由于上一章节的章节检测未完成, 也可能由于该章节因为时效已关闭，"
                            "请手动检查完成并提交再重试。或者在配置中配置(自动跳过关闭章节/开启题库并启用提交)"
                            , task.course["title"], task.point["title"])
                        self._drop_locked(task)
                        self._done(task)
                        continue

                    # self.wait_queue.put(task)
                    self.retry_queue.put(task)

                case ChapterResult.ERROR:
                    task.tries += 1
                    telemetry.count("chapter.retry")
                    logger.warning("重试任务 {} - {} ({}/{} 次尝试)", task.course["title"], task.point["title"],
                                   task.tries,
                                   self.max_tries)
                    if task.tries >= self.max_tries:
                        logger.error("任务重试次数达到上限: {} - {}", task.course["title"], task.point["title"])
                        if self._same_work_failure(task):
                            self._leave_work_to_user(task)
                        else:
                            self._give_up_or_relogin(task)
                        continue
                    self.retry_queue.put(task)

                case _:
                    logger.error("任务 {} 的状态无效 {}", task.result, task.point["title"])
                    self._count_failed(task)
                    self.failed_tasks.append(task)
                    self._done(task)

    @log_error
    def retry_thread(self):
        try:
            while True:
                task = self.retry_queue.get()
                # 暂停时不把未开放 / 失败的章节放回队列，否则会一直重试刷日志
                pause.wait_if_paused()
                self.task_queue.put(task)
                # task_done is not called when a task failed and needs to be retried so if is reinserted into the queue,
                # the task num will increase by one and become more than the real task number
                self.task_queue.task_done()
                time.sleep(self.retry_interval)
        except ShutDown:
            pass


def unfinished_chapters(chaoxing: Chaoxing, courses: list[dict]) -> tuple[list[ChapterTask], dict[str, tuple[int, int]]]:
    """Read every course's chapter list again: chapters 学习通 does not show as finished, and per course
    (finished, total). A course whose list cannot be read is left out (no guess)."""
    left: list[ChapterTask] = []
    stats: dict[str, tuple[int, int]] = {}
    for course in courses:
        try:
            points = chaoxing.get_course_point(course["courseId"], course["clazzId"], course["cpi"])["points"]
        except Exception as e:
            logger.debug(f"重新读取章节列表失败: {course.get('title', '')}: {e}")
            continue
        done = sum(1 for p in points if p.get("has_finished"))
        name = course.get("title", "")
        if sum(1 for c in courses if c.get("title") == name) > 1:
            name = f"{name}（班级 {course.get('clazzId', '')}）"   # the same course in two classes
        stats[name] = (done, len(points))
        left += [ChapterTask(point=p, index=i, course=course) for i, p in enumerate(points) if not p.get("has_finished")]
    return left, stats


def completion_report(stats: dict[str, tuple[int, int]]) -> str:
    """"完成情况：高等数学 30/32 章、C语言 12/12 章（共 95%）" ("" when nothing was read)."""
    if not stats:
        return ""
    done = sum(d for d, _ in stats.values())
    total = sum(t for _, t in stats.values())
    parts = "、".join(f"{name} {d}/{t} 章" for name, (d, t) in stats.items())
    rate = f"（共 {done * 100 // total}%）" if total else ""
    return f"完成情况：{parts}{rate}"


def process_chapter(chaoxing: Chaoxing, course: dict[str, Any], point: dict[str, Any], speed: float) -> ChapterResult:
    """处理单个章节"""
    # 暂停时不再读取章节（读取任务点本身就是一次请求）
    pause.wait_if_paused()
    logger.info(f'当前章节: {point["title"]}')
    if point["has_finished"]:
        logger.info(f'章节：{point["title"]} 已完成所有任务点')
        return ChapterResult.SUCCESS

    # 随机等待，避免请求过快
    chaoxing.rate_limiter.limit_rate(random_time=True, random_min=0, random_max=0.2)

    # 获取当前章节的所有任务点
    job_info = None
    jobs, job_info = chaoxing.get_job_list(course, point)

    # 发现未开放章节, 根据配置处理
    if job_info.get("notOpen", False):
        return ChapterResult.NOT_OPEN

    # 已经默认处理空任务，此处不需要判断
    if not jobs:
        pass

    job_results: list[StudyResult] = []
    failures: list[str] = []            # what failed in this attempt (JobProcessor._same_work_failure)
    if not PARALLEL_MEDIA:
        # videos wait for their turn: do this chapter's quizzes, documents … first, so a chapter
        # does not sit idle in the queue for the video with work it could already be doing
        jobs = sorted(jobs, key=lambda j: j.get("type") in MEDIA_TYPES)
    for job in jobs:
        with telemetry.timed(f"task.{job.get('type') if _automated(job) else 'other'}"):
            result = process_job(chaoxing, course, job, job_info, speed, point)
        job_results.append(result)
        if not _automated(job):
            telemetry.count("other.manual")
        elif result.is_failure():
            # one failed attempt; the chapter may still get it done on a retry. The failure itself is
            # counted once, when the chapter is given up (JobProcessor._count_failed).
            telemetry.count(f"{job.get('type')}.retry")
            kinds = point.setdefault("_failed_kinds", [])
            if job.get("type") not in kinds:
                kinds.append(job.get("type"))
            failures.append(f"{job.get('type')}|{job.get('jobid')}|{job.get('_work_err', '')}")
            if job.get("type") == "workid":
                point["_failed_work"] = job
        else:
            telemetry.count(f"{job.get('type')}.ok")

    if failures:
        point.setdefault("_attempts", []).append(tuple(sorted(failures)))
        return ChapterResult.ERROR
    for result in job_results:
        if result.is_failure():
            return ChapterResult.ERROR

    return ChapterResult.SUCCESS


def process_course(chaoxing: Chaoxing, course: dict[str, Any], config: dict):
    """处理单个课程"""
    logger.info(f"开始学习课程: {course['title']}")

    # 获取当前课程的所有章节
    point_list = chaoxing.get_course_point(
        course["courseId"], course["clazzId"], course["cpi"]
    )

    # 为了支持课程任务回滚, 采用下标方式遍历任务点

    _old_format_sizeof = tqdm.format_sizeof
    tqdm.format_sizeof = format_time

    tasks = []

    for i, point in enumerate(point_list["points"]):
        task = ChapterTask(point=point, index=i, course=course)
        tasks.append(task)
    p = JobProcessor(chaoxing, tasks, config)
    p.run()

    tqdm.format_sizeof = _old_format_sizeof


def filter_courses(all_course, course_list):
    """过滤要学习的课程"""
    if not course_list:
        # 手动输入要学习的课程ID列表
        print("*" * 10 + "课程列表" + "*" * 10)
        for course in all_course:
            print(f"ID: {course['courseId']} 班级ID: {course['clazzId']} 课程名: {course['title']}")
        print("*" * 28)
        print("提示: 同一 courseId 下若存在多个班级, 将分别完成。")
        try:
            course_list = input(
                "请输入想要学习的课程列表,以逗号分隔,例: 2151141,189191,198198\n"
            ).split(",")
        except Exception as e:
            raise InputFormatError("输入格式错误") from e

    # 筛选需要学习的课程
    course_task = []
    seen_keys = set()
    for course in all_course:
        key = (course["courseId"], course["clazzId"])
        if course["courseId"] in course_list and key not in seen_keys:
            course_task.append(course)
            seen_keys.add(key)
    
    # 如果没有指定课程，则学习所有课程
    if not course_task:
        course_task = all_course

    return course_task


def format_time(num, suffix='', divisor=''):
    total_time = round(num)
    sec = total_time % 60
    mins = (total_time % 3600) // 60
    hrs = total_time // 3600

    if hrs > 0:
        return f"{hrs:02d}:{mins:02d}:{sec:02d}"

    return f"{mins:02d}:{sec:02d}"


def main():
    """主程序入口"""
    try:
        # 初始化配置
        common_config, tiku_config, notification_config, config_path = init_config()

        # 倍速已失效：视频统一按 1 倍速观看（配置里的 speed 不再生效）
        if float(common_config.get("speed", 1.0) or 1.0) != 1.0:
            logger.warning("视频倍速设置已失效，统一按 1 倍速观看")
        common_config["speed"] = 1.0
        common_config["notopen_action"] = common_config.get("notopen_action", "retry")
        
        # 匿名统计默认开启（引导里有说明，设置 → 数据与隐私 可关闭）；关闭时什么都不记、不传
        telemetry.configure(str_to_bool(common_config.get("telemetry", True)), os.getcwd())
        telemetry.flush()                      # reports a previous run could not send
        telemetry.gauge("cfg.jobs", int(common_config.get("jobs", 1) or 1))
        # 任务代码热更新（core/hotfix.py，任务进程启动时已处理）：记一行用的是哪份代码
        logger.info(hotfix.describe())
        telemetry.gauge("cfg.hotfix_id", int(hotfix.status().get("id") or 0))
        if hotfix.status().get("last_fallback"):
            telemetry.count("app.hotfix_bad")
            hotfix.fallback_reported()
        global AUTO_DOCUMENTS, AUTO_LIVE, PARALLEL_MEDIA
        PARALLEL_MEDIA = str_to_bool(common_config.get("parallel_media", False))
        telemetry.gauge("cfg.parallel_media", 1 if PARALLEL_MEDIA else 0)
        if not PARALLEL_MEDIA and int(common_config.get("jobs", 1) or 1) > 1:
            logger.info("视频一次只看一个（避免学习通判定异常、清掉已看的进度），章节检测等其他任务照常并行")
        AUTO_DOCUMENTS = str_to_bool(common_config.get("auto_documents", True))
        AUTO_LIVE = str_to_bool(common_config.get("auto_live", True))
        auto_homework = str_to_bool(common_config.get("auto_homework", True))
        homework_submit = str_to_bool(common_config.get("homework_submit", True))
        watch_activities = str_to_bool(common_config.get("watch_activities", True))

        # 初始化增加章节学习次数配置
        add_learning_count = str_to_bool(common_config.get("add_learning_count", False))
        target_count = int(common_config.get("target_count", 100))
        
        # 初始化超星实例
        chaoxing = init_chaoxing(common_config, tiku_config, config_path=config_path)

        # 设置外部通知
        notification = Notification()
        notification.config_set(notification_config)
        notification = notification.get_notification_from_config()
        notification.init_notification()
        manual.reset()
        manual.set_notifier(notification)

        # 检查当前登录状态（启动时没有网络：等网络恢复后重试，而不是直接退出）
        login_at_start(chaoxing, common_config.get("use_cookies", False))

        # 获取所有的课程列表（断网 / 超时：等网络恢复再读，不让整次运行退出）
        all_course = net.retry(chaoxing.get_course_list, "读取课程列表")
        hotfix.mark_healthy()          # a hot-updated task code that gets this far works

        # 过滤要学习的课程
        course_task = filter_courses(all_course, common_config.get("course_list"))

        # 开始学习
        logger.info(f"课程列表过滤完毕, 当前课程任务数量: {len(course_task)}")

        _old_format_sizeof = tqdm.format_sizeof
        tqdm.format_sizeof = format_time

        tasks = []
        for course in course_task:
            logger.info(f"正在读取课程章节: {course['title']}")
            point_list = net.retry(lambda c=course: chaoxing.get_course_point(c["courseId"], c["clazzId"], c["cpi"]),
                                   f"读取课程章节 {course['title']}")
            for i, point in enumerate(point_list["points"]):
                task = ChapterTask(point=point, index=i, course=course)
                tasks.append(task)

        # 全局并发执行所有课程的任务点
        p = JobProcessor(chaoxing, tasks, common_config)
        p.run()

        # 补漏：重新读取章节列表，学习通仍未显示完成的章节再处理一遍
        # （平台确认得晚、偶发失败、上一轮漏掉的任务点）。只有文字、问卷、讨论等需要手动的章节
        # 会一直显示未完成，再处理一遍也只是重复提醒，不会出错。
        leftover, _ = unfinished_chapters(chaoxing, course_task)
        if leftover:
            logger.info(f"补漏：还有 {len(leftover)} 个章节没有显示完成，再处理一遍")
            # 还没开放的章节这一遍直接跳过（第一遍已经按设置等待和重试过）
            JobProcessor(chaoxing, leftover, {**common_config, "notopen_action": "continue"}).run()

        tqdm.format_sizeof = _old_format_sizeof

        # 作业和课堂活动不在章节里：章节处理完后逐门课程查看
        if auto_homework or watch_activities:
            from api import homework

            totals = {"submitted": 0, "saved": 0, "skipped": 0, "failed": 0}
            for course in course_task:
                pause.wait_if_paused()
                if auto_homework:
                    for key, value in homework.run_homework(chaoxing, course, homework_submit).items():
                        totals[key] += value
                        telemetry.count(f"homework.{key}", value)
                if watch_activities:
                    homework.watch_activities(chaoxing, course)
            if auto_homework and any(totals.values()):
                logger.info(f"作业：提交 {totals['submitted']} 份，只保存 {totals['saved']} 份，"
                            f"已交过 {totals['skipped']} 份，未能完成 {totals['failed']} 份")

        # 完成率：最后再读一次章节列表（每门课一次请求）
        _, stats = unfinished_chapters(chaoxing, course_task)
        telemetry.count("chapters.done", sum(d for d, _ in stats.values()))
        telemetry.count("chapters.total", sum(t for _, t in stats.values()))
        report = completion_report(stats)
        if report:
            logger.info(report)
        manual.confirm_all()            # nothing stays "正在确认" when the run ends
        pending = manual.summary()
        tail = f"\n{report}" if report else ""
        if pending:
            logger.warning(f"自动任务已处理完；{pending}")
            notification.send(f"chaoxing : 自动任务已处理完；{pending}{tail}")
        else:
            logger.info("所有课程学习任务已完成")
            notification.send(f"chaoxing : 所有课程学习任务已完成{tail}")

        # 刷课完成后，如果开启了增加章节学习次数，则执行
        if add_learning_count:
            logger.info("刷课完成，开始增加章节学习次数...")
            common_config["target_count"] = target_count
            for course in course_task:
                try:
                    increase_learning_count_for_course(chaoxing, course, common_config)
                except Exception as e:  # one course's network trouble does not end the run
                    if not net.is_network_error(e):
                        raise
                    logger.warning(f"课程 [{course['title']}] 增加章节学习次数时网络出错，已跳过: {type(e).__name__}")
            logger.info("所有课程章节学习次数增加完成")
            notification.send("chaoxing : 所有课程章节学习次数增加完成")
        
    except UserCancelled as e:
        logger.warning(str(e))
        sys.exit(0)
    except RunStopped as e:
        # Expected: one clear explanation, no traceback.
        logger.error(str(e))
        try:
            notification.send(f"chaoxing : {e}")
        except Exception:
            pass
        sys.exit(EXIT_STOPPED)
    except LoginError as e:
        # Expected (wrong password, expired cookies): one clear line, no traceback.
        if str(e) == SSL_LOGIN_HINT:
            telemetry.count("run.login_ssl")
            logger.error(f"登录失败：{e}")
        else:
            logger.error(f"登录失败：{e}。请检查账号密码，或重新导入 cookies 后再试")
        try:
            notification.send(f"chaoxing : 登录失败：{e}")
        except Exception:
            pass
        sys.exit(EXIT_STOPPED)
    except SystemExit as e:
        if e.code != 0:
            logger.error(f"错误: 程序异常退出, 返回码: {e.code}")
        sys.exit(e.code)
    except KeyboardInterrupt as e:
        logger.error(f"错误: 程序被用户手动中断, {e}")
    except BaseException as e:
        logger.error(f"错误: {type(e).__name__}: {e}")
        logger.error(traceback.format_exc())
        telemetry.record_crash(e, "worker.crash")       # type and code location only, scrubbed
        try:
            notification.send(f"chaoxing : 出现错误 {type(e).__name__}: {e}\n{traceback.format_exc()}")
        except Exception:
            pass  # 如果通知发送失败，忽略异常
        raise e
    finally:
        telemetry.save()
        telemetry.flush(wait=6)                # a few seconds to send; what is left waits for next time


if __name__ == "__main__":
    main()
