# 打过补丁的依赖

`rust/Cargo.toml` 的 `[patch.crates-io]` 用这里的副本替换 crates.io 上的同名同版本 crate。每个副本只做下面写明的改动，其余文件与 crates.io 发布的原样相同（`Cargo.toml.orig`、许可证文件都保留）。升级 Slint 时先看新版本是否还需要补丁：版本号对不上时 cargo 会忽略补丁并给出警告，构建仍会成功，但三个包会各大约 2 MiB。

## parley_engine 0.12.0（Slint 的文字排版）

- **改动**：`src/analysis.rs` 里五处 `feature = "complex-scripts"` 改成 `feature = "dictionary-segmentation"`；`Cargo.toml` 新增 `dictionary-segmentation = []` 这个特性，没有任何地方开启它。
- **原因**：i-slint-core 1.19 在所有非 wasm 平台上无条件开启 parley 的 `complex-scripts`。这会把 ICU4X 的中日文分词词典和泰、老、高棉、缅文的 LSTM 模型链接进程序，在 zip 和安装程序里各占约 2.2 MiB（1.3.6 的 15 MiB 体积目标）。
- **影响**：
  - 中文、英文的显示和换行不变。中文断行按 UAX #14 逐字进行，与浏览器一致。
  - 文本框里双击选词、Ctrl+方向键按词移动，中日文从“按词典分词”变为“逐字”。parley 自带这种情况的处理（UAX #29 WB999），wasm 版 Slint 一直是这样。
  - 泰、老、高棉、缅文（词之间没有空格）在长行里不会按词断行。本应用的界面没有这些文字。
- **验证**：在打包版里截图检查引导页长段声明、运行面板和设置页的中文换行。上游测试依赖 parley 仓库里的字体文件，副本里跑不了，所以 `rust/Cargo.toml` 用 `exclude` 把它排除在工作区之外。
