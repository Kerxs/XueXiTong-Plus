//! libxxtplus.so: the task core for the Android app. `bridge` holds what the app asks for (plain
//! Rust, tested on the desktop); `jni` exports it to Kotlin (NativeBridge.kt).

pub mod bridge;
#[cfg(target_os = "android")]
mod jni_exports;
