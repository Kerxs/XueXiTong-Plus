"""Feed the Rust worker's protocol lines (examples/protocol_sample.rs) to the Python parser."""
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from ui.output_parser import OutputParser  # noqa: E402

out = subprocess.run(["cargo", "run", "-q", "-p", "xxt-core", "--example", "protocol_sample"],
                     cwd=ROOT / "rust", capture_output=True, check=True).stdout.decode("utf-8")
events = OutputParser().feed(out)
for e in events:
    print(type(e).__name__, e)
kinds = [type(e).__name__ for e in events]
want = ["LogEvent", "ActivityEvent", "LogEvent", "ActivityEvent", "LogEvent", "ProgressEvent", "VideoPreviewEvent",
        "WorkPreviewEvent", "ManualTaskEvent", "CourseListEvent", "PromptEvent"]
assert kinds == want, kinds
assert events[0].level == "INFO" and events[1].value == "第一课.mp4" and events[3].kind == "task_pending"
assert events[4].level == "WARNING" and events[4].message == "续行"
assert events[5].percent == 42 and events[5].done == "01:15"
assert len(events[6].sources) == 2 and events[8].checking
assert events[9].courses == [{"courseId": "1", "clazzId": "2", "title": "高等 数学"}]
print("OK")
