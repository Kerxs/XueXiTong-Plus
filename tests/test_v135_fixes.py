# -*- coding: utf-8 -*-
"""1.3.5: what the statistics showed (12-02 … 12-07).

* a 章节检测 failing the same way on every try is left to the user instead of "5 tries -> log in
  again -> 5 more" on every chapter (one course did that 448 times in two days);
* why a 章节检测 failed is counted (workid.err_*);
* captcha skips beyond the cap are counted as skips, not restarts;
* an SSL error at login is a clear message and a normal stop, not a crash;
* the phone registers its own captcha recognizer (api/captcha.set_ocr_handler).
"""
import ssl
import unittest
from unittest import mock

import requests

import main
from api import captcha, manual, telemetry
from api.base import StudyResult, _work_error
from api.exceptions import CaptchaBlocked, LoginError
from main import ChapterResult, ChapterTask, JobProcessor, RunStopped

COURSE = {"title": "高等数学", "courseId": "c", "clazzId": "z", "cpi": "i"}


def _processor(login=({"status": True, "msg": "ok"},)):
    cx = mock.Mock()
    cx.login.side_effect = list(login) * 5
    cx.get_course_point.return_value = {"points": [{"id": "p1", "title": "1.1", "has_finished": False}]}
    task = ChapterTask(index=0, point={"id": "p1", "title": "1.1", "has_finished": False}, course=dict(COURSE))
    config = {"speed": 1.0, "jobs": 1, "notopen_action": "retry", "retry_interval": 0, "use_cookies": "false"}
    return JobProcessor(cx, [task], config), cx, task


def _counted(fn):
    counts = []
    with mock.patch.object(telemetry, "count", lambda key, n=1: counts.append(key)):
        result = fn()
    return result, counts


class SameQuizFailureTest(unittest.TestCase):
    def _run(self, errors):
        """process_chapter really runs; each call of study_work fails with the next reason."""
        processor, cx, task = _processor()
        cx.get_job_list.return_value = ([{"type": "workid", "jobid": "work-1", "name": "第一章检测",
                                          "enc": "e"}], {"knowledgeid": 1, "ktoken": "k", "cpi": "i"})
        calls = []

        def study_work(_course, job, _info):
            reason = errors[min(len(calls), len(errors) - 1)]
            calls.append(reason)
            return _work_error(job, *reason.split(":", 1))

        cx.study_work.side_effect = study_work
        reported = []
        with mock.patch.object(main.time, "sleep"), \
                mock.patch.object(manual, "report", lambda *a, **k: reported.append((a, k))), \
                mock.patch.object(telemetry, "count"):
            try:
                processor.run()
                stopped = None
            except RunStopped as e:
                stopped = str(e)
        return stopped, calls, cx, reported

    def test_same_reason_five_times_goes_to_the_user_and_the_run_goes_on(self):
        stopped, calls, cx, reported = self._run(["submit:作答时间已结束"])
        self.assertIsNone(stopped)                   # the run is not stopped
        self.assertEqual(len(calls), 5)              # no relogin, no 5 more tries
        self.assertEqual(cx.login.call_count, 0)
        self.assertEqual(len(reported), 1)
        (course, point, job), kwargs = reported[0]
        self.assertEqual(job["card_type"], "workid-error")
        self.assertTrue(kwargs.get("urgent"))
        self.assertEqual(manual.kind_label(job), "章节检测（程序做不了，请手动完成）")

    def test_different_reasons_keep_the_old_relogin(self):
        errors = ["submit:a", "submit:b", "submit:a", "submit:b", "submit:a"] + ["submit:c"] * 10
        stopped, calls, cx, reported = self._run(errors)
        self.assertEqual(cx.login.call_count, 1)     # logged in again as before
        self.assertGreater(len(calls), 5)

    def test_exception_attempts_are_not_the_same_failure(self):
        processor, _cx, task = _processor()
        task.point["_attempts"] = [("exception|RuntimeError",)] * 5
        self.assertFalse(processor._same_work_failure(task))
        task.point["_attempts"] = [("video|v1|",)] * 5
        self.assertFalse(processor._same_work_failure(task))
        task.point["_attempts"] = [("workid|w1|submit:x",)] * 5
        self.assertTrue(processor._same_work_failure(task))
        task.point["_attempts"] = [("workid|w1|submit:x",)] * 4
        self.assertFalse(processor._same_work_failure(task))


class WorkErrorReasonTest(unittest.TestCase):
    def test_reason_is_counted_and_remembered(self):
        job = {}
        result, counts = _counted(lambda: _work_error(job, "submit", "作答时间已结束"))
        self.assertEqual(result, StudyResult.ERROR)
        self.assertEqual(counts, ["workid.err_submit"])
        self.assertEqual(job["_work_err"], "submit:作答时间已结束")
        for key in ("workid.err_fetch", "workid.err_answer", "workid.err_submit", "workid.err_result",
                    "workid.err_other", "workid.stuck", "captcha.skipped", "run.login_ssl"):
            self.assertTrue(telemetry._KEY.match(key), key)

    def test_unknown_reason_is_other(self):
        _, counts = _counted(lambda: _work_error({}, "weird"))
        self.assertEqual(counts, ["workid.err_other"])


class CaptchaCountTest(unittest.TestCase):
    def test_skip_beyond_the_cap_is_not_a_restart(self):
        processor, _cx, task = _processor()
        processor._captcha_restarts = main.MAX_CAPTCHA_RESTARTS
        processor._active[processor._course_key(task)] = 1
        processor.task_queue.put(task)
        processor.task_queue.get()
        with mock.patch.object(manual, "report"):
            _, counts = _counted(lambda: processor._captcha_restart(task, CaptchaBlocked("视频1")))
        self.assertIn("captcha.skipped", counts)
        self.assertNotIn("captcha.restart", counts)

    def test_a_real_restart_is_counted(self):
        processor, _cx, task = _processor()
        with mock.patch.object(main.time, "sleep"), mock.patch.object(main, "CAPTCHA_COOLDOWN", 0):
            _, counts = _counted(lambda: processor._captcha_restart(task, CaptchaBlocked("视频1")))
        self.assertEqual(counts.count("captcha.restart"), 1)
        self.assertNotIn("captcha.skipped", counts)


class SslLoginTest(unittest.TestCase):
    def test_ssl_error_detection(self):
        self.assertTrue(main.is_ssl_error(requests.exceptions.SSLError("bad handshake")))
        try:
            try:
                raise ssl.SSLError("EOF occurred in violation of protocol")
            except ssl.SSLError as inner:
                raise requests.exceptions.ConnectionError("wrapped") from inner
        except requests.exceptions.ConnectionError as outer:
            self.assertTrue(main.is_ssl_error(outer))
        self.assertFalse(main.is_ssl_error(requests.exceptions.ConnectionError("refused")))

    def test_ssl_error_at_login_is_a_login_error_without_waiting_for_the_network(self):
        cx = mock.Mock()
        cx.login.side_effect = requests.exceptions.SSLError("bad handshake")
        with mock.patch.object(main.net, "wait_for_network") as wait, mock.patch.object(main.time, "sleep"):
            with self.assertRaises(LoginError) as err:
                main.login_at_start(cx, False)
        self.assertEqual(str(err.exception), main.SSL_LOGIN_HINT)
        self.assertEqual(cx.login.call_count, 3)
        wait.assert_not_called()

    def test_ssl_then_success(self):
        cx = mock.Mock()
        cx.login.side_effect = [requests.exceptions.SSLError("x"), {"status": True, "msg": "ok"}]
        with mock.patch.object(main.time, "sleep"):
            main.login_at_start(cx, False)
        self.assertEqual(cx.login.call_count, 2)

    def test_main_stops_normally_with_the_hint(self):
        logged = []
        with mock.patch.object(main, "init_config", side_effect=LoginError(main.SSL_LOGIN_HINT)), \
                mock.patch.object(main.logger, "error", lambda msg, *a: logged.append(msg)), \
                mock.patch.object(telemetry, "record_crash") as crash, mock.patch.object(telemetry, "count"):
            with self.assertRaises(SystemExit) as exit_:
                main.main()
        self.assertEqual(exit_.exception.code, main.EXIT_STOPPED)   # not restarted, not a crash
        crash.assert_not_called()
        self.assertTrue(any("加密连接" in m and "账号密码" not in m for m in logged), logged)


class OcrHandlerTest(unittest.TestCase):
    def tearDown(self):
        captcha.set_ocr_handler(None)

    def test_handler_is_used_without_ddddocr(self):
        captcha.set_ocr_handler(lambda png: "ab12" if png == b"png" else "")
        with mock.patch.object(captcha, "HAS_DDDDOCR", False):
            ocr = captcha.ocr_init()
        self.assertIsNotNone(ocr)
        self.assertEqual(ocr.classification(b"png"), "ab12")

    def test_ddddocr_wins_when_installed(self):
        captcha.set_ocr_handler(lambda png: "x")
        with mock.patch.object(captcha, "HAS_DDDDOCR", True), \
                mock.patch.object(captcha, "DdddOcr", return_value="ddddocr"):
            self.assertEqual(captcha.ocr_init(), "ddddocr")

    def test_no_handler_no_ddddocr_is_none(self):
        with mock.patch.object(captcha, "HAS_DDDDOCR", False):
            self.assertIsNone(captcha.ocr_init())


class ShareLogsTest(unittest.TestCase):
    def test_newest_three_logs_zipped_and_old_zip_replaced(self):
        import os
        import tempfile
        import time
        import zipfile
        from pathlib import Path

        from tests.test_android_bridge import load_bridge

        bridge = load_bridge()
        with tempfile.TemporaryDirectory() as tmp:
            data, out = Path(tmp, "data"), Path(tmp, "share")
            data.mkdir()
            with mock.patch.object(bridge, "_data_dir", str(data)):
                self.assertEqual(bridge.export_logs(str(out)), "")          # no logs yet
                now = time.time()
                for i in range(5):
                    p = data / f"chaoxing_{i}.log"
                    p.write_text(f"log {i}", encoding="utf-8")
                    os.utime(p, (now + i, now + i))
                (data / "config.ini").write_text("secret", encoding="utf-8")
                out.mkdir()
                (out / "old.zip").write_bytes(b"x")
                path = bridge.export_logs(str(out))
            self.assertTrue(path.endswith(".zip"))
            self.assertEqual(os.listdir(out), [os.path.basename(path)])      # the old export is gone
            with zipfile.ZipFile(path) as z:
                self.assertEqual(sorted(z.namelist()), ["chaoxing_2.log", "chaoxing_3.log", "chaoxing_4.log"])


if __name__ == "__main__":
    unittest.main()
