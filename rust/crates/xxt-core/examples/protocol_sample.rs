//! Prints one protocol line of each kind (checked by rust/tools/check_protocol.py against the
//! Python parser ui/output_parser.py).
use serde_json::json;
use xxt_core::event::Event;
use xxt_core::protocol::to_line;

fn main() {
    let events = [
        Event::Log {
            level: "INFO".into(),
            message: "开始任务: 第一课.mp4, 总时长: 180s, 已进行: 0s".into(),
            time: "10:00:00".into(),
        },
        Event::Log {
            level: "WARNING".into(),
            message: "任务待确认: 第一课.mp4".into(),
            time: "10:00:01".into(),
        },
        Event::Log {
            level: "ERROR".into(),
            message: "续行".into(),
            time: String::new(),
        },
        Event::Progress {
            name: "第一课.mp4".into(),
            percent: 42,
            done: "01:15".into(),
            total: "03:00".into(),
        },
        Event::VideoPreview {
            source: "https://s1.cldisk.com/a.mp4".into(),
            title: "第一课".into(),
            sources: vec!["https://s1.cldisk.com/a.mp4".into(), "https://s2.cldisk.com/a.mp4".into()],
            message: String::new(),
        },
        Event::WorkPreview {
            phase: "filled".into(),
            data: json!({"phase": "filled", "title": "检测", "questions": []}),
        },
        Event::ManualTask {
            course: "高数".into(),
            chapter: "1.1".into(),
            kind: "问卷".into(),
            name: "调查".into(),
            resolved: false,
            checking: true,
        },
        Event::CourseList {
            courses: vec![json!({"courseId": "1", "clazzId": "2", "title": "高等 数学"})],
        },
    ];
    for e in &events {
        print!("{}", to_line(e).unwrap());
    }
    println!("请输入想要学习的课程列表,以逗号分隔,例: 2151141,189191,198198");
    print!("大模型连接检查失败，无法准确答题，是否继续运行？(Y/n): ");
}
