fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    // promo/record.py finds elements by their text: that needs Slint's element debug info
    let config = config.with_debug_info(std::env::var_os("CARGO_FEATURE_PROMO").is_some());
    slint_build::compile_with_config("ui/app.slint", config).expect("slint");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../../assets/learning_plus.ico")
            .set("FileDescription", "学习通 PLUS")
            .set("ProductName", "学习通 PLUS")
            .set("OriginalFilename", "学习通PLUS.exe")
            .set("LegalCopyright", "GPL-3.0")
            .set_manifest(MANIFEST);
        res.compile().expect("windows resources");
    }
}

/// Runs as the user (never asks for administrator rights), per-monitor DPI aware, UTF-8 code page.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
  </windowsSettings></application>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>
"#;
