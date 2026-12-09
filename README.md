<p align="center">
  <img src="assets/learning_plus.png" width="112" alt="学习通 PLUS 图标">
</p>

<h1 align="center">学习通 PLUS</h1>

<p align="center">
  <b>网课，交给它。</b><br>
  超星学习通的 Windows 和 Android 应用：视频、章节检测、课件、直播、作业，自动完成。开源、免费、无广告。
</p>

<p align="center">
  <a href="https://github.com/Kerxs/XueXiTong-Plus/releases/latest"><img src="https://img.shields.io/github/v/release/Kerxs/XueXiTong-Plus?label=release&color=f97316" alt="最新版本"></a>
  <a href="https://github.com/Kerxs/XueXiTong-Plus/releases"><img src="https://img.shields.io/github/downloads/Kerxs/XueXiTong-Plus/total?label=downloads&color=22c55e&logo=github" alt="下载量"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-f97316" alt="GPL-3.0"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20%C2%B7%20Android%207%2B-2563eb" alt="Windows 10/11 · Android 7+">
</p>

<p align="center">
  <a href="https://github.com/Kerxs/XueXiTong-Plus/releases/latest"><b>下载</b></a> ·
  <a href="https://kerxs.github.io/XueXiTong-Plus/">网站</a> ·
  <a href="https://kerxs.github.io/XueXiTong-Plus/media/intro.mp4">介绍视频</a> ·
  <a href="https://kerxs.github.io/XueXiTong-Plus/media/tutorial.mp4">电脑教程</a> ·
  <a href="https://kerxs.github.io/XueXiTong-Plus/media/tutorial-phone.mp4">手机教程</a> ·
  <a href="https://github.com/Kerxs/XueXiTong-Plus/releases">更新说明</a> ·
  <a href="PRIVACY.md">隐私说明</a>
</p>

<p align="center">
  <a href="https://kerxs.github.io/XueXiTong-Plus/media/intro.mp4"><img src="docs/media/video-poster.png" alt="观看介绍视频（1 分钟）" width="900"></a>
</p>

### 1.3.6 新在哪里

<table>
  <tr>
    <td width="33%" valign="top"><b>整个应用用 Rust 重写</b><br>电脑版界面、任务进程、安装程序和手机版任务核心都换成了 Rust。任务处理规则和 1.3.5 逐条一致。</td>
    <td width="33%" valign="top"><b>下载体积大幅缩小</b><br>安装程序 73.0 → 12.3 MB，免安装 zip 85.5 → 13.4 MB，手机 APK 47.9 → 14.6 MB，功能一样不少。</td>
    <td width="33%" valign="top"><b>手机版正式发布</b><br>Windows 和 Android 用同一套任务核心，验证码用同一个模型识别；手机也能用局域网里的模型。</td>
  </tr>
</table>

已经装了 1.3.5：应用内更新会直接装上 1.3.6，账号和设置都保留；手机 APK 可以直接覆盖安装。

## 功能

| | |
| --- | --- |
| **自动完成** | 视频和音频、章节检测、课件和文档、直播、作业。阅读、问卷、讨论等会提醒你自己完成。 |
| **答题来源** | 题库（言溪、LIKE 知识库、GO 题、TikuAdapter）、AI 大模型，或先题库后 AI。AI 支持 DeepSeek、通义千问、Kimi、智谱等云端服务（可加备用服务商）和本机模型（llama.cpp、Ollama、LM Studio；手机可以用局域网里的）；题目里的图片也能识别。 |
| **看得见** | 运行面板显示课程、章节、每个任务的进度和日志；可视化面板显示正在看的视频和正在答的题，多个视频可以切换或平铺。 |
| **不容易卡住** | 断网等网络恢复再继续；章节出错自动重试；任务进程意外退出自动重新开始；可以暂停和继续。同一个章节检测反复因同样的原因失败时提醒你手动完成，不拖住其他章节。 |
| **验证码** | 自动识别，电脑和手机用同一个模型；过不去时提醒你手动播放那个视频。 |
| **保护进度** | 视频默认一次只看一个，避免学习通判定异常、清掉已看的进度（设置里可以改成同时看多个）。 |
| **任务规则自动更新** | 学习通接口的参数变化时，下次开始运行会自动下载新的任务规则，不用重装；只接受开发者签名过的规则包，出问题自动退回内置规则（设置里可以关闭）。 |
| **后台运行** | 关闭窗口后留在系统托盘继续运行；任务结束或出错时可以推送到手机。 |
| **手机版** | 用系统通知提醒，带后台保活的权限引导；遇到问题可以在设置里一键分享运行日志。 |
| **数据在本机** | 账号、密码、Key 加密保存在本机；匿名统计只有数字，可以关闭，见 [隐私说明](PRIVACY.md)。 |

> 自动化不能保证 100% 成功：视频可能遇到验证码或平台限制，章节检测和作业可能答错。

## 下载

| 系统 | 下载 | 说明 |
| --- | --- | --- |
| Windows 10 / 11 | [安装程序](https://github.com/Kerxs/XueXiTong-Plus/releases/latest)（`XueXiTong-Plus-Setup-*.exe`） | 推荐。按当前用户安装，不需要管理员权限；可以在应用内更新 |
| Windows 10 / 11 | [免安装版](https://github.com/Kerxs/XueXiTong-Plus/releases/latest)（`XueXiTong-Plus-Windows-*.zip`） | 解压后运行 `学习通PLUS.exe` |
| Android 7.0 及以上 | [APK](https://github.com/Kerxs/XueXiTong-Plus/releases/latest)（`XueXiTong-Plus-Android-*.apk`） | 正式版。需要允许“安装未知应用”；纯血鸿蒙不能安装 |

视频预览需要 Microsoft Edge WebView2 运行时：Windows 11 自带，缺少时安装程序会从微软官网下载安装。

## 截图

| 运行面板 | 深色模式 |
| --- | --- |
| ![运行面板：任务进度、日志、视频预览和答题](docs/media/dashboard-quiz-light.png) | ![深色模式的运行面板](docs/media/dashboard-quiz-dark.png) |

| 设置 · 自动完成 |
| --- |
| ![设置：自动完成，包括“自动更新任务规则”](docs/media/settings-menu.png) |

| 手机 · 运行 | 手机 · 答题 | 手机 · 设置 |
| --- | --- | --- |
| ![手机运行面板](docs/media/phone-run.png) | ![手机答题页](docs/media/phone-quiz.png) | ![手机设置](docs/media/phone-settings.png) |

截图和视频用模拟数据录制（假账号、示例课程），不对应任何真实账号或课程。

## 快速开始

不想看文字，可以看视频教程：[电脑版](https://kerxs.github.io/XueXiTong-Plus/media/tutorial.mp4)（约 1 分半，从安装开始）、[手机版](https://kerxs.github.io/XueXiTong-Plus/media/tutorial-phone.mp4)（约 1 分钟）。

1. **安装并打开**。第一次打开有四步引导：欢迎与声明 → 账号 → 答题来源 → 开始使用（手机最后一步是权限设置）。免责声明需要照着完整输入一遍。
2. **选课程**。在运行面板点“识别课程”，勾选要刷的课；不选就全部运行。
3. **开始运行**。左边看进度和日志，右边看当前视频和答题。可以暂停、继续、停止。
4. **按需调整**。设置里左边选分类、右边改，改完自动保存。答题来源、自动完成的范围、通知推送都在这里。

答题来源怎么配：

- **题库**：选一个题库，填它的 TOKEN 或服务地址。
- **云端 AI**：选服务商，填 API Key，模型列表会自动获取；可以再加几个备用服务商，首选不可用时自动换。
- **本机模型**（仅电脑版）：先启动模型服务，点“自动检测本机模型”。

应用会自动检查新版本，下载后校验再安装，配置不受影响。卸载在 Windows“设置 → 应用”里，或运行安装目录里的 `卸载学习通PLUS.exe`。

命令行用法和 `config.ini` 各项的含义见 [docs/CLI.md](docs/CLI.md)。

## 反馈问题

到 [Issues](https://github.com/Kerxs/XueXiTong-Plus/issues) 描述遇到的问题，最好附上运行日志：

- **电脑**：日志在 `%APPDATA%\ChaoxingDesktop`（`chaoxing*.log`）。
- **手机**：设置 → 数据与隐私 → 分享日志，会把最近 3 份日志打包分享。

日志里账号已打码、密码和 Key 已替换成 `***`，但可能包含课程和章节名称，发出前可以看一下。

## 从源码构建

Windows 10 / 11 x64，PowerShell：

```powershell
pwsh -NoProfile -ExecutionPolicy Bypass -File .\build_windows.ps1
```

需要 Rust（stable，MSVC）。生成 `dist\XueXiTong-Plus-Setup-<版本>.exe`、`dist\XueXiTong-Plus-Windows-<版本>.zip` 和 `dist\学习通PLUS\`。源码在 [`rust/`](rust/)（1.3.6 起；仓库里的 Python 代码是 1.3.5 及以前的版本，保留作行为对照）。提交前跑：

```powershell
pwsh rust\check.ps1
```

- 安卓版：见 [android/README.md](android/README.md)。
- 统计后台（自建服务器，华为云；也可部署为 Cloudflare Worker）：见 [server/telemetry/README.md](server/telemetry/README.md)。
- 网站：[`site/`](site/)（GitHub Pages）；介绍视频、教程和截图的录制与剪辑：[`promo/`](promo/)。
- 开发说明：[CLAUDE.md](CLAUDE.md)；开发工具和检查命令：[requirements-dev.txt](requirements-dev.txt)。

## 致谢

学习通 PLUS 基于 [Samueli924/chaoxing](https://github.com/Samueli924/chaoxing) 开发，登录、任务处理和题库对接的核心逻辑来自原仓库及其[贡献者](https://github.com/Samueli924/chaoxing/graphs/contributors)。本项目在此基础上增加了桌面和手机界面、预览面板、安装程序等。用到的第三方软件见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 许可与免责声明

- 本项目遵循 [GPL-3.0](LICENSE)：可以免费使用、修改和分发，衍生版本必须同样以 GPL-3.0 开源；**禁止作为闭源商业软件发布或销售，禁止用于盈利**。
- 本软件与超星、学习通官方没有任何关联。程序图标以学习通官方图标为底图制作，相关商标归其权利人所有。
- 使用自动化工具可能违反学习通用户协议和学校的课程或学术诚信规定，可能导致账号受限、封禁或成绩作废，后果由使用者自行承担。
- 本代码仅用于学习讨论，他人或组织使用本代码进行的任何违法违规行为与作者无关。
