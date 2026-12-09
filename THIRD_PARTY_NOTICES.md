# 第三方软件声明

学习通 PLUS 以 GPL-3.0 发布（见 `LICENSE`），基于开源项目 [Samueli924/chaoxing](https://github.com/Samueli924/chaoxing)（GPL-3.0）。发行包里包含下列第三方软件，它们各自的许可证都允许与 GPL-3.0 的程序一起分发。

## 1.3.6 起（Rust 版）

电脑版和手机版的程序都由 Rust 编译，第三方代码静态链接进程序文件。依赖的完整清单和版本在 `rust/Cargo.lock`；`cargo deny check licenses`（`rust/deny.toml`，CI 每次都检查）确认每个依赖的许可证都在允许的列表里，且都可以与 GPL-3.0 的程序一起分发。各依赖的完整许可证文本在其源码包里（crates.io）。`cd rust; cargo deny list -l license` 可以列出每个依赖的许可证。

### 主要组件

| 软件 | 版本 | 许可证 | 用途 |
|---|---|---|---|
| Slint | 1.19 | GPL-3.0-only（本项目选用；另有 Slint 免版税 / 商业许可） | 电脑版界面、安装程序 |
| wry、webview2-com | 0.58 / 0.39 | MIT 或 Apache-2.0 | 电脑版视频预览（嵌入 WebView2） |
| Microsoft Edge WebView2 运行时 | — | 微软许可，系统组件，不随发行包分发（缺少时安装程序从微软下载） | 视频预览 |
| ddddocr 文字识别模型 `common_old.onnx` | 1.6.1 | MIT | 验证码识别（发行包 `ocr\` 目录 / APK assets，xz 压缩；由本项目的 `xxt-onnx` 运行） |
| ureq、rustls、ring、webpki-roots | 3 / 0.23 / 0.17 / 1 | MIT 或 Apache-2.0；ring 另含 ISC；webpki-roots 的证书数据为 CDLA-Permissive-2.0 | HTTPS |
| scraper、html5ever、selectors、cssparser | 0.24 等 | ISC / MIT 或 Apache-2.0 / MPL-2.0（selectors、cssparser、dtoa-short） | 解析学习通页面 |
| ttf-parser | 0.25 | MIT 或 Apache-2.0 | 识别学习通的字体反爬 |
| ed25519-dalek、curve25519-dalek | 2 / 4 | BSD-3-Clause | 规则包签名校验 |
| liblzma（含 xz） | 0.4 | MIT 或 Apache-2.0；xz 为 0BSD | 安装程序的安装内容、解压验证码模型 |
| tar、zip | 0.4 / 9 | MIT 或 Apache-2.0 / MIT | 安装内容、免安装 zip、手机分享日志 |
| ICU4X 组件（icu_*、zerovec 等） | 2.x | Unicode-3.0 | 界面文字排版 |
| parley、parley_engine | 0.12 | MIT 或 Apache-2.0；parley_engine 有本项目的修改（`rust/patches/README.md`） | 界面文字排版 |
| zopfli | 0.8 | Apache-2.0 | 构建时压缩免安装 zip（不随程序分发） |
| tiny-skia、femtovg | 0.12 / 0.28 | BSD-3-Clause / MIT 或 Apache-2.0 | 界面绘制 |
| jni | 0.21 | MIT 或 Apache-2.0 | 手机版 Kotlin 与 Rust 的接口 |

其余依赖（约 500 个，含构建时才用的）都是 MIT、Apache-2.0、BSD、ISC、Zlib、BSL-1.0、Unicode-3.0、MPL-2.0、CC0 等宽松许可证。MPL-2.0 的 selectors / cssparser / dtoa-short 未经修改，源码见 crates.io。

### Android 版另外包含

| 软件 | 许可证 | 用途 |
|---|---|---|
| Kotlin 标准库、kotlinx.coroutines | Apache-2.0 | 应用代码 |
| AndroidX、Jetpack Compose、Material 3、Material Icons | Apache-2.0 | 界面 |

1.3.6 起手机版不再包含 Chaquopy / Python 和 ONNX Runtime。

### 开发工具（不随发行包分发）

Rust 工具链（MIT 或 Apache-2.0）、cargo-deny、cargo-ndk（MIT 或 Apache-2.0）。

## 1.3.5 及以前（Python 版）

下面是 1.3.0 构建时的版本，1.3.5 及以前的发行包包含这些软件。各软件的完整许可证文本随其安装包提供（发行目录 `_internal` 里各包的 `*.dist-info`）。

### Windows 版

#### 运行库

| 软件 | 版本 | 许可证 | 用途 |
|---|---|---|---|
| Python | 3.13 | PSF-2.0 | 运行环境 |
| Qt（PySide6 Essentials / Addons、shiboken6） | 6.12.0 | LGPL-3.0 | 界面 |
| OpenSSL（随 Python） | 3.x | Apache-2.0 | HTTPS |
| Microsoft Visual C++ 运行库 | — | 微软再分发许可 | Python 和 Qt 的运行库 |

Qt 以 LGPL-3.0 使用：发行包里的 Qt 库是未经修改的动态库，可以用同版本的 Qt 6.12 库替换。Qt 源码见 <https://download.qt.io/official_releases/qt/>。

#### Python 包

| 软件 | 版本 | 许可证 |
|---|---|---|
| requests | 2.34.2 | Apache-2.0 |
| urllib3 | 2.8.0 | MIT |
| certifi | 2026.10.23 | MPL-2.0 |
| charset-normalizer | 3.5.2 | MIT |
| idna | 3.20 | BSD-3-Clause |
| httpx / httpx2 | 0.28.1 / 2.16.0 | BSD-3-Clause |
| httpcore / httpcore2 | 1.0.9 / 2.16.0 | BSD-3-Clause |
| h11 | 0.16.0 | MIT |
| anyio | 4.16.0 | MIT |
| sniffio | 1.3.1 | MIT 或 Apache-2.0 |
| socksio | 1.0.0 | MIT |
| truststore | 0.10.5 | MIT |
| beautifulsoup4 | 4.15.0 | MIT |
| soupsieve | 3.0.4 | MIT |
| lxml | 6.1.3 | BSD-3-Clause |
| loguru | 0.7.3 | MIT |
| colorama | 0.4.6 | BSD-3-Clause |
| win32_setctime | 1.2.1 | MIT |
| fonttools | 4.68.0 | MIT |
| pyaes | 1.6.1 | MIT |
| tqdm | 4.70.1 | MPL-2.0 和 MIT |
| tenacity | 9.2.1 | Apache-2.0 |
| typing_extensions | 4.16.0 | PSF-2.0 |
| ddddocr（含文字识别模型 `common_old.onnx`） | 1.6.1 | MIT |
| onnxruntime | 1.31.1 | MIT |
| numpy（含 OpenBLAS） | 2.5.4 | BSD-3-Clause 等 |
| flatbuffers | 25.12.19 | Apache-2.0 |
| protobuf | 7.36.2 | BSD-3-Clause |
| packaging | 26.3 | Apache-2.0 或 BSD-2-Clause |
| Pillow | 13.0.0 | MIT-CMU |

构建时安装但**不随发行包分发**的：openai、pydantic、pydantic_core、jiter、annotated-types、typing-inspection（1.3.0 起打包版改用项目自带的精简客户端）、opencv-python（用占位模块代替）、pip、setuptools、wheel。

#### 打包工具

| 软件 | 版本 | 许可证 | 说明 |
|---|---|---|---|
| PyInstaller | 6.22.3 | GPL-2.0，带引导程序例外 | 只在构建时使用。发行包里的启动器（引导程序）适用它的例外条款，可以随任何许可证的程序分发 |
| pyinstaller-hooks-contrib、altgraph、pefile、pywin32-ctypes | — | Apache-2.0 / GPL-2.0 / MIT / BSD | 只在构建时使用，不随发行包分发 |

### Android 版

| 软件 | 许可证 | 用途 |
|---|---|---|
| Chaquopy（含 Python 3.13、OpenSSL、SQLite） | MIT（Chaquopy）；PSF-2.0、Apache-2.0、公有领域 | 在手机上运行 Python |
| Kotlin 标准库、kotlinx.coroutines | Apache-2.0 | 应用代码 |
| AndroidX、Jetpack Compose、Material 3、Material Icons | Apache-2.0 | 界面 |
| requests、urllib3、certifi、charset-normalizer、idna、httpx、httpcore、h11、anyio、sniffio、socksio、beautifulsoup4、soupsieve、lxml、loguru、fonttools、pyaes、tqdm、tenacity、typing_extensions | 同上表 | 与 Windows 版相同的任务逻辑 |

手机版没有验证码识别（onnxruntime 没有 Android 版本），也没有官方 openai 包。

### 开发工具（不随任何发行包分发）

Ruff（MIT）、pip-audit（Apache-2.0）、pytest（MIT）、Node.js 自带的测试运行器。

## 统计后台

`server/telemetry/` 是本项目自己的代码，没有第三方依赖；运行在 Cloudflare Workers 和 D1 上。

## 商标和图标

“超星”“学习通”及其图标是其权利人的商标或作品。本项目与超星、学习通官方没有任何关联。应用图标是在学习通官方图标上加了“PLUS”字样得到的（`assets/render_icon.py`），**这不是一份许可**：权利人提出要求时应当更换图标。这一点在安全审计报告里列为未解决的风险。
