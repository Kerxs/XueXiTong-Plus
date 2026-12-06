# -*- coding: utf-8 -*-
"""1.3.4: from upstream Samueli924/chaoxing issues and the statistics — one video at a time, network
errors that ended runs, disguised characters in options, relative image addresses, content-filter
refusals."""
import io
import threading
import time
import unittest
from unittest import mock

import httpx
import openai
import requests

import main
from api import images, manual, net
from api.answer import AI
from api.base import StudyResult, best_option_by_similarity, is_subsequence, normalize_text


class OneVideoAtATimeTest(unittest.TestCase):
    def run_two(self, parallel):
        playing, peak, lock = [0], [0], threading.Lock()

        def study_video(*a, **k):
            with lock:
                playing[0] += 1
                peak[0] = max(peak[0], playing[0])
            time.sleep(0.15)
            with lock:
                playing[0] -= 1
            return StudyResult.SUCCESS

        cx = mock.Mock()
        cx.study_video.side_effect = study_video
        job = {"type": "video", "jobid": "v", "name": "v", "media": "Video"}
        with mock.patch.object(main, "PARALLEL_MEDIA", parallel), mock.patch.object(main.manual, "resolve"):
            threads = [threading.Thread(target=main.process_job, args=(cx, {"title": "c"}, dict(job), {}, 1.0, {}))
                       for _ in range(2)]
            for t in threads:
                t.start()
            for t in threads:
                t.join()
        return peak[0]

    def test_only_one_video_plays(self):
        self.assertEqual(self.run_two(parallel=False), 1)

    def test_the_setting_lets_them_play_together(self):
        self.assertEqual(self.run_two(parallel=True), 2)

    def test_a_chapter_does_its_other_work_first(self):
        order = []
        cx = mock.Mock()
        cx.get_job_list.return_value = ([{"type": "video", "jobid": "v"}, {"type": "workid", "jobid": "w"},
                                         {"type": "document", "jobid": "d"}], {})
        with mock.patch.object(main, "PARALLEL_MEDIA", False), \
                mock.patch.object(main, "process_job", side_effect=lambda c, co, job, *a: order.append(job["type"]) or StudyResult.SUCCESS), \
                mock.patch.object(main, "logger"):
            main.process_chapter(cx, {"title": "c"}, {"title": "1.1", "id": "p", "has_finished": False}, 1.0)
        self.assertEqual(order, ["workid", "document", "video"])

    def test_the_setting_exists_and_is_off(self):
        from ui import advanced
        field = next(f for g in advanced.GROUPS for f in g["fields"] if f["id"] == "common.parallel_media")
        self.assertEqual(field["default"], "false")


class NetworkRetryTest(unittest.TestCase):
    def test_retries_after_a_network_error(self):
        calls = iter([requests.ReadTimeout("slow"), "ok"])

        def fn():
            value = next(calls)
            if isinstance(value, Exception):
                raise value
            return value

        with mock.patch.object(net, "logger"), mock.patch.object(net.time, "sleep"):
            self.assertEqual(net.retry(fn, "读取课程列表", wait=lambda: 0), "ok")

    def test_other_errors_are_raised(self):
        with self.assertRaises(KeyError):
            net.retry(lambda: (_ for _ in ()).throw(KeyError("x")), wait=lambda: 0)

    def test_gives_up_after_the_attempts(self):
        with mock.patch.object(net, "logger"), mock.patch.object(net.time, "sleep"), self.assertRaises(requests.ConnectionError):
            net.retry(lambda: (_ for _ in ()).throw(requests.ConnectionError("down")), attempts=3, wait=lambda: 0)

    def test_broken_chunked_answer_is_a_network_error(self):
        self.assertTrue(net.is_network_error(requests.exceptions.ChunkedEncodingError("Connection broken")))


class BrokenPipeTest(unittest.TestCase):
    def test_emit_survives_an_invalid_stdout(self):
        with mock.patch("builtins.print", side_effect=OSError(22, "Invalid argument")):
            manual._emit({"course": "c", "chapter": "1", "kind": "阅读", "name": "n"})      # no exception

    def test_worker_streams_swallow_os_errors(self):
        import worker

        class Bad(io.StringIO):
            def write(self, s):
                raise OSError(22, "Invalid argument")

            def flush(self):
                raise OSError(22, "Invalid argument")

        quiet = worker._QuietStream(Bad())
        self.assertEqual(quiet.write("abc"), 3)
        quiet.flush()


class DisguisedCharactersTest(unittest.TestCase):
    def test_radical_matches_the_ordinary_character(self):
        # upstream #655: the page shows "⻣干结构", the answer bank says "骨干结构"
        self.assertTrue(is_subsequence("骨干结构", "D ⻣干结构"))
        self.assertEqual(normalize_text("⻣干结构"), normalize_text("骨干结构"))
        self.assertEqual(normalize_text("⾦"), "金")                           # Kangxi radical (NFKC)

    def test_short_options_allow_one_different_character(self):
        self.assertEqual(best_option_by_similarity("段落层级", ["A 段落层次", "B 情绪布局"]), "A")

    def test_typo_in_the_answer_bank(self):
        # upstream #590: "着力与战争的人的刻画" for "着力于战争中的人的刻画"
        options = ["A 着力渲染悲壮的战斗氛围 ", "B 能够跳出真人真事的局限 ", "C 能够跳出战斗过程的局限 ", "D 着力于战争中的人的刻画 "]
        with mock.patch("api.base.logger"):
            self.assertEqual(best_option_by_similarity("着力与战争的人的刻画", options), "D")


class ImageAddressTest(unittest.TestCase):
    def test_relative_address_is_completed(self):
        q = {"title": '题目<img src="/ananas/ueditor/img/a.png">', "options": ""}
        self.assertEqual(images.image_urls(q), ["https://mooc1.chaoxing.com/ananas/ueditor/img/a.png"])

    def test_other_addresses_unchanged(self):
        q = {"title": '<img src="//p.ananas.chaoxing.com/b.png"><img src="https://x.chaoxing.com/c.png">', "options": ""}
        self.assertEqual(images.image_urls(q), ["https://p.ananas.chaoxing.com/b.png", "https://x.chaoxing.com/c.png"])


def bad_request(message):
    try:
        return openai.BadRequestError(message, response=httpx.Response(400, request=httpx.Request("POST", "https://x/v1")), body=None)
    except TypeError:
        return openai.BadRequestError(message, 400)


class ContentFilterTest(unittest.TestCase):
    PRIMARY = {"endpoint": "https://a.example/v1", "key": "ka", "model": "m-a"}
    BACKUP = {"endpoint": "https://b.example/v1", "key": "kb", "model": "m-b"}

    def setUp(self):
        AI._down.clear()
        self.ai = AI.__new__(AI)
        self.ai.name, self.ai.http_proxy = "AI", ""
        self.ai.profiles = [self.PRIMARY, self.BACKUP]
        self.ai._use(self.PRIMARY)
        patcher = mock.patch("api.answer.logger")
        patcher.start()
        self.addCleanup(patcher.stop)

    def run_with(self, outcomes):
        used = []

        def call():
            used.append(self.ai.model)
            value = outcomes[self.ai.model]
            if isinstance(value, Exception):
                raise value
            return value

        return self.ai._failover(call), used

    def test_refused_question_goes_to_the_backup_and_the_primary_stays(self):
        refusal = bad_request("Error code: 400 - data_inspection_failed: Input data may contain inappropriate content.")
        self.assertEqual(self.run_with({"m-a": refusal, "m-b": "B"}), ("B", ["m-a", "m-b"]))
        self.assertEqual(AI._down, {})                                     # not skipped for the next question
        self.assertEqual(self.run_with({"m-a": "A", "m-b": "B"}), ("A", ["m-a"]))

    def test_all_refuse_raises(self):
        refusal = bad_request("内容审核未通过：输入包含敏感信息")
        with self.assertRaises(openai.BadRequestError):
            self.run_with({"m-a": refusal, "m-b": refusal})

    def test_an_ordinary_bad_request_does_not_switch(self):
        with self.assertRaises(openai.BadRequestError):
            self.run_with({"m-a": bad_request("Error code: 400 - invalid max_tokens"), "m-b": "B"})


if __name__ == "__main__":
    unittest.main()
