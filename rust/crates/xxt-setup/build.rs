fn main() {
    slint_build::compile_with_config(
        "ui/setup.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent".into()),
    )
    .expect("slint");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../../assets/learning_plus.ico")
            .set("FileDescription", "学习通 PLUS 安装程序")
            .set("ProductName", "学习通 PLUS")
            .set("LegalCopyright", "GPL-3.0")
            // asInvoker: a program named "*Setup*" without it gets an administrator prompt
            // (Windows installer detection); this one installs per user.
            .set_manifest(include_str!("setup.manifest"));
        res.compile().expect("windows resources");
    }
}
