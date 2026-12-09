# 更新记录

每次修改都在“未发布”下记一条（改了什么、为什么、有没有兼容影响）；发版时把它们移到新版本号下面。面向用户的发布说明另写（不重要的更新只写“解决了一些已知问题。”）。

## 未发布

## 1.3.7（2026-12-10）

### 修复
- 修复：从旧版本（如 1.3.2、1.3.5）应用内更新时，安装程序可能报“无法移除旧版本文件：拒绝访问。(os error 5)”而装不上。旧版本发起更新后可能还没退出完，或文件正被杀毒软件等短暂占用：安装程序现在先等旧程序退出（最多 20 秒），删除旧文件时逐个重试（最多 15 秒，只读文件也能删），仍删不掉的旧文件不再让安装失败（新版本用不到它们），由新版本下次启动时在后台删除。回归测试 `xxt-winsetup` 的 `locked_or_read_only_old_files_do_not_fail_the_upgrade`。检查“程序是否在运行”时只看从这个安装目录启动的进程，别处的另一份学习通 PLUS 不再挡住安装和卸载（回归测试 `only_processes_from_the_install_folder_count`）。已用 1.3.5 安装目录实测升级：旧程序 3 秒后才退出 + 旧文件被占用、旧文件一直被占用、升级后卸载，三种情况都成功。
- 修复：1.3.6 的直播任务点看不完：每场直播 1 秒后就被当成“已停止”，章节失败重试、重新登录后整次运行以退出码 2 结束（`live.rs` 把 `stop::sleep` 的返回值理解反了：它睡完返回 true、被停止才返回 false）。同样的写反让验证码只试 1 次而不是 3 次（`captcha.rs`），“增加章节学习次数”的等待也一样（`chaoxing.rs`，无实际影响）。回归测试：`live` 的 `watched_minute_by_minute`、`a_stop_while_waiting_stops`，`captcha` 的 `three_tries_before_giving_up`（本机假服务器 `testsrv.rs`）。

### 维护
- 测试（维护）：把 Python 测试里的行为移植成 Rust 测试，为以后删除 1.3.5 的 Python 代码做准备；对照表在 `docs/maintenance/python-tests-audit.md`。新增卡片解析（附件类型、音视频、不认识的卡片）、网络等待与重试、暂停、匿名统计（白名单、关闭即删除、队列上限、崩溃脱敏）、日志保留、题目图片地址、备用 AI 服务商（列表编辑、切换与跳过、内容审核）、AI 合并提问（用本机假模型服务测请求次数和内容）、空检测页分类、已批阅识别、卡片匹配、直播预览地址等测试；答案匹配的判断题别名、结果页变体、部首字、短选项、题库错字加进 `gen_matching_fixtures.py` 生成的对照数据。只加测试，程序行为没有变化。

## 1.3.6（2026-12-10，Rust 重写）

### 变更
- 整个应用用 Rust 重写：电脑版界面（Slint）、任务进程、安装 / 卸载程序，手机版任务核心（JNI，`libxxtplus.so`）。任务处理规则与 1.3.5 逐条一致（Python 代码保留为行为规格）。
- 手机版改为正式版：不再用 Chaquopy 和 ONNX Runtime，验证码由 Rust 识别，与电脑版同一模型、同一预处理；必须用正式签名构建。
- 手机新增“检测局域网模型”，接口地址允许局域网 http；设置与电脑版共用同一份表单。
- “自动更新任务代码”改为签名的“任务规则包”（`rules-manifest.json` / `xxtplus-rules-<id>.json`，同一渠道、同一把密钥）；1.3.5 及以前的代码热更新渠道不动。
- 体积（第一步，目标每个包 ≤ 30 MiB，内容不减）：release 编译改为体积优先（`opt-level = "s"` + 完整 LTO；任务核心和验证码推理仍按速度优化）；`卸载学习通PLUS.exe` 从主程序的完整副本改为一个小启动器（0.3 MiB，运行 `学习通PLUS.exe --uninstall` 并转发参数和退出码，卸载界面、`--quiet`、`--keep-account` 和注册表卸载命令不变）。结果：安装程序 73.0 → 29.1 MiB，免安装 zip 85.5 → 23.4 MiB，APK 47.9 → 24.7 MiB。
- 体积（第二步，目标每个包 ≤ 15 MiB，内容不减）：安装程序 29.1 → 12.3 MiB，免安装 zip 23.4 → 13.4 MiB，APK 24.7 → 14.6 MiB。
  - 验证码推理从 tract 换成自写的 `xxt-onnx`（只实现这个模型用到的 17 个算子），输出与 onnxruntime 逐位相同（400 个生成样本；tract 有 28 个不同），识别结果与 ddddocr 相同。
  - 任务进程并进主程序：`学习通PLUS.exe --worker / --list-courses / --selftest`，不再单独发 `chaoxing-worker.exe`（升级时删除旧文件）；任务行为、输出和退出码不变。
  - 模型以 xz 发行（`ocr/common_old.onnx.xz`，13 → 6.1 MB），读取时在内存里解压；手机升级后删除旧的未压缩模型。
  - 安装程序改为小启动器 + 一条整体压缩的数据（安装界面和应用共用代码只存一份），启动时把安装界面解到临时目录运行，结束后删除。
  - 编译改为 `opt-level = "z"`（验证码推理仍为 3）；字体反爬映射表从 1.5 MB JSON 改为 0.6 MB 二进制（测试核对两者完全一致）；zip 用 zopfli 压缩。
  - Slint 的排版库 parley_engine 打补丁，不链接 ICU4X 的中日文分词词典和东南亚文字的 LSTM 模型（约 2.2 MiB）：中文显示和换行不变；文本框里中日文双击选词改为逐字；泰、老、高棉、缅文长行不按词断行（界面没有这些文字）。见 `rust/patches/README.md`。
  - 程序里不再含有构建机器的用户路径（`--remap-path-prefix`）。
- 修复：`Setup.exe --extract` 不带目录时会把文件解到当前文件夹；现在提示用法并返回 2。

### 维护基线
- 新增 `rust/check.ps1`（`cargo fmt --check`、clippy `-D warnings`、`cargo test`、`cargo deny check`），CI 每次推送都跑；CI 的安卓任务改为 cargo-ndk 构建。
- 去掉不用的依赖 `anyhow`、`tract-onnx`（连带 RUSTSEC-2026-0217 的那条依赖链）。
- 依赖审计：`time` 升级（RUSTSEC-2026-0009），`tract-onnx` 0.21 → 0.22（RUSTSEC-2026-0217，验证码 12 个样本仍与 ddddocr 一致），`zip` 2 → 9（RUSTSEC-2026-0367 等）。`deny.toml` 写明理由后忽略三条：curve25519-dalek 的 AVX-512 后端问题（只在 nightly 编译器上启用）、ttf-parser 和 chrono 不再维护（无已知漏洞，计划替换）。
- 新增手机运行链路测试 `runReportsEventsAndEnds`（调试包和发布包都跑）；release 构建检查 R8 没有改掉 `TaskService$Sink.emit`。
- 修复 Python 测试 `test_android_bridge` 在 Windows 上因日志文件未关闭而失败。
- 手机原生库的 cargo 输出放到 ASCII 路径（NDK 链接器打不开含中文的路径）。
- `THIRD_PARTY_NOTICES.md` 改为 1.3.6 实际分发的组件。

### 修复与宣传素材
- 修复：设置页和开始引导里，文本输入框打一个字就失去焦点（API Key 最明显：它一变就重新获取模型列表）。原因是每次改值都整个替换表单行的模型，所有行（包括正在输入的那个）都被重建。现在两张表单各用一个常驻模型，按字段 id 原地更新（`fields::sync`）：正在输入的行只更新数据，模型列表等行只插入 / 删除，其他字段的值从外部改变时（例如点模型按钮）那一行重建以显示新值。回归测试在 `fields.rs`。
- 修复：开始引导的“账号”一步里，两个输入框被拉伸占满整张卡片（卡片按最长一页的高度排版，这一页没有顶部对齐）。`onboarding.slint` 的 `AccountPage` 加 `alignment: start`。
- 宣传素材改为录制 1.3.6 的真实界面（以前是 1.3.5 的 Qt 界面）：cargo 特性 `promo`（默认关闭，发行构建和 CI 都不开）给 `xxt-core` 一份虚构的运行剧情和课程列表，给电脑版和安装程序一个从标准输入接收鼠标 / 键盘 / 录屏命令的控制通道（`xxt-desktop/src/promo.rs`）；手机用仪器测试 `PromoScript`（只有传 `-e promo true` 才运行，平时跳过）。构建配置 `[profile.promo]`（release + debug-assertions），gradle `-Pxxtplus.promo=true` 只用于调试包。录制脚本 `promo/record.py`、`promo/phone_record.py`，剪辑 `promo/edit.py`；删除只适用于旧界面的 `capture.py`、`fake_run_worker.py`、`render.py`、`timeline.py`、`audio.py`。对发行包没有影响。
- 首页（README）和网站改为介绍 1.3.6（Rust 重写、体积、手机正式版、签名的任务规则、从 1.3.5 升级）；介绍视频、竖屏视频、电脑教程重新录制，新增手机教程；两个教程都包括“识别课程”。截图换成 1.3.6 界面。两个介绍视频改成一屏一句话的产品片风格（“网课，交给它。”，结尾“持续迭代与改进”），画面里不出现版本号，也不和旧版本对比（安装程序画面里的版本号遮掉，欢迎页剪掉）。预览窗里的示例网课（`promo/lecture.py`）重做：排版公式、按物理公式计算的电场线、讲师笔迹批注、激光笔、翻页，2 倍超采样；角落保留“示例课程”。

### 兼容性
- 安装位置、注册表项、`%APPDATA%\ChaoxingDesktop`、`config.ini`（含 `enc:v1:` 加密值）、QSettings 位置、发行文件名都与 1.3.5 相同。
- 1.3.5 的应用内更新会直接下载并运行 1.3.6 安装程序，原地升级（删除旧的 `_internal`），账号、设置、界面偏好保留。
- 手机：同一签名、`versionCode` 10306，可覆盖安装；首次启动删除旧的 Python 资源目录。

## 更早的版本

1.3.5 及以前见 [GitHub Releases](https://github.com/Kerxs/XueXiTong-Plus/releases)。
