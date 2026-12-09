fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    // promo/record.py finds elements by their text: that needs Slint's element debug info
    let config = config.with_debug_info(std::env::var_os("CARGO_FEATURE_PROMO").is_some());
    slint_build::compile_with_config("ui/setup.slint", config).expect("slint");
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
