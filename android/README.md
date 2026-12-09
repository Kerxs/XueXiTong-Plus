# 学习通PLUS 安卓版

Kotlin + Jetpack Compose 界面。任务核心是与电脑版共用的 Rust 库 `libxxtplus.so`（`rust/crates/xxt-android`），Kotlin 经 JNI 调用（`TaskBridge.kt` / `NativeBridge`）。登录、课程、视频、章节检测、作业、直播、AI 答题、验证码识别、设置表单和开始前检查都在 Rust 里，两端行为一致。

## 结构

| 文件 | 作用 |
| --- | --- |
| `rust/crates/xxt-android/src/bridge.rs` | 手机需要的功能：读写 config.ini（加密字段与电脑版同一格式）、设置表单（电脑版 `schema` 加手机差异）、识别课程、局域网模型检测、运行任务并把事件转成 JSON、回答提示。纯 Rust，`cargo test -p xxt-android` 在电脑上测试 |
| `rust/crates/xxt-android/src/jni_exports.rs` | `Java_io_github_kerxs_xxtplus_NativeBridge_*` 导出函数，只做字符串转换；panic 不会传到 JVM |
| `TaskBridge.kt` | `NativeBridge` 的 `external` 声明；`TaskBridge.ready()` 每个进程准备一次（复制配置模板和验证码模型到 files 目录、传入数据密钥） |
| `TaskService.kt` | 前台服务（`specialUse`，独立进程 `:worker`）+ 唤醒锁；`NativeBridge.run` 阻塞到运行结束，事件经 `Sink.emit(json)` 回到 Kotlin。停止时结束 `:worker` 进程（与电脑版结束 worker 一致） |
| `RunState.kt` | 界面进程接收服务广播，维护运行状态、日志、进度、视频和答题预览 |
| `KeepAlive.kt` / `Watchdog.kt` | 电池优化、自启动引导；任务进程被杀后的拉起 |
| `RunScreen.kt` / `Screens.kt` / `Settings.kt` / `SettingsPages.kt` | 运行面板、开始引导、设置 |

与电脑版的差异（其余设置与电脑版共用同一份表单）：

- “自动检测本机模型”换成“检测局域网模型”：填同一 Wi-Fi 下电脑的地址，扫描常见端口（llama.cpp 8080、Ollama 11434、LM Studio 1234、vLLM 8000、5000/5001）。接口地址允许 `https://`，或局域网的 `http://`（192.168.x / 10.x / 172.16–31.x），不允许手机本机地址。
- 推送默认“系统通知”（手机通知栏）。
- 视频预览用系统播放器（`PreviewPlayer.kt`，MediaPlayer + TextureView），请求时带学习通播放页的 Referer。

## 构建

需要 JDK 17、Android SDK（compileSdk 35）、NDK，以及 Rust：

```powershell
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
```

NDK 从 `ANDROID_NDK_HOME` 或 `local.properties` 的 `sdk.dir` 下的 `ndk\<最新版本>` 查找。Gradle 的 `cargoBuild` 任务用 cargo-ndk 编出 arm64-v8a 和 x86_64 两份 `.so` 到 `app/build/generated/jniLibs`（不进仓库）。验证码模型取自仓库根目录 `.venv\Lib\site-packages\ddddocr\common_old.onnx`（先按 `requirements-desktop.txt` 建好 .venv），`syncSharedAssets` 把它压成 `assets/ocr/common_old.onnx.xz`（13 → 6.1 MB，构建时用 org.tukaani:xz），核心读取时在内存里解压。APK 里没有项目所在路径和用户名：`cargoBuild` 用 `--remap-path-prefix` 去掉了。

Android Gradle 插件拒绝含中文的项目路径（`学习通PLUS`），所以通过 ASCII 目录联接构建：

```powershell
cmd /c mklink /J D:\Claude\xxtplus D:\Claude\学习通PLUS   # 只需一次
cd D:\Claude\xxtplus\android
.\gradlew.bat assembleRelease
```

输出 `app/build/outputs/apk/release/app-release.apk`。

**发布签名**：密钥不在仓库里，在 `%USERPROFILE%\.gradle\gradle.properties` 中设置 `xxtplus.storeFile`、`xxtplus.storePassword`、`xxtplus.keyAlias`、`xxtplus.keyPassword`。每个版本都必须用同一个密钥签名，否则手机无法覆盖安装——请备份密钥文件和密码。**没有这些设置时 release 构建直接报错**，不会产出用调试密钥签名的包。

**发布包检查**：模拟器上对 R8 压缩后的发布包跑测试（验证码 12 个样本与电脑版 ddddocr 一致、设置读取、完整运行链路 `NativeBridge.run` → Rust → 事件回调 → 退出码）：

```powershell
.\gradlew.bat connectedReleaseAndroidTest "-Pxxtplus.testRelease=true"
```

`proguard-rules.pro` 只保留原生库按名字回调的 `TaskService$Sink.emit` 和 `NativeBridge` 的 native 方法；新增从 Rust 回调的 Kotlin 方法时要加进去。release 构建的 `minifyReleaseWithR8` 结束后会检查 `mapping.txt`：`TaskService$Sink.emit` 被改名或删掉就让构建失败。

**原生库构建目录**：NDK 的链接器打不开含中文的路径（项目文件夹是 `学习通PLUS`），`cargoBuild` 把 cargo 的输出放在 `%USERPROFILE%\.cache\xxtplus-cargo-android`（环境变量 `XXTPLUS_CARGO_ANDROID_DIR` 可改）。CI 用 `-Pxxtplus.ocrModel=<路径>` 指定验证码模型（从 ddddocr 1.6.1 的安装包里取，不安装）。

版本号与电脑版同步：`versionName` 与 `rust/Cargo.toml` 的 workspace 版本一致，`versionCode` = 主×10000 + 次×100 + 修订（1.3.6 → 10306）。

## 旧代码

`app/src/main/python/` 是 1.3.5 及以前（Chaquopy）的 Python 桥接，不再打进 APK；仓库里的 Python 测试（`tests/`）仍用它核对旧版行为，旧版的任务代码热更新也还依赖那份 Python 代码。
