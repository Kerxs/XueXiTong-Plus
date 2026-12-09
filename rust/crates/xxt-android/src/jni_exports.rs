//! JNI exports for io.github.kerxs.xxtplus.NativeBridge. Every function takes and returns
//! strings (JSON where structured), like the old Python bridge.

use crate::bridge;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::{jint, jstring};
use jni::{JNIEnv, JavaVM};
use std::sync::Arc;

fn s(env: &mut JNIEnv, v: &JString) -> String {
    if v.is_null() {
        return String::new();
    }
    env.get_string(v).map(|s| s.into()).unwrap_or_default()
}

fn out(env: &mut JNIEnv, v: impl AsRef<str>) -> jstring {
    env.new_string(v.as_ref()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}

/// A panic must never cross into the JVM (it would abort the app).
fn guard<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(fallback)
}

macro_rules! export_str {
    ($name:ident, |$env:ident $(, $arg:ident)*| $body:expr) => {
        #[no_mangle]
        #[allow(unused_mut, unused_variables)]
        pub extern "system" fn $name<'l>(mut $env: JNIEnv<'l>, _c: JClass<'l> $(, $arg: JString<'l>)*) -> jstring {
            $(let $arg = s(&mut $env, &$arg);)*
            let r: String = guard(String::new(), || $body);
            out(&mut $env, r)
        }
    };
}

macro_rules! export_void {
    ($name:ident, |$env:ident $(, $arg:ident)*| $body:expr) => {
        #[no_mangle]
        #[allow(unused_mut, unused_variables)]
        pub extern "system" fn $name<'l>(mut $env: JNIEnv<'l>, _c: JClass<'l> $(, $arg: JString<'l>)*) {
            $(let $arg = s(&mut $env, &$arg);)*
            guard((), || { $body; });
        }
    };
}

export_void!(
    Java_io_github_kerxs_xxtplus_NativeBridge_setup,
    |env, data_dir, data_key, ocr_model, version, os| bridge::setup(&data_dir, &data_key, &ocr_model, &version, &os)
);
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_settingsSchema, |env| {
    bridge::settings_schema()
});
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_loadSettings, |env, config, template| {
    bridge::load_settings(&config, &template)
});
export_str!(
    Java_io_github_kerxs_xxtplus_NativeBridge_saveSettings,
    |env, config, template, values| bridge::save_settings(&config, &template, &values).err().unwrap_or_default()
);
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_setupProblem, |env, values| {
    bridge::setup_problem(&values)
});
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_guideProblem, |env, values| {
    bridge::guide_problem(&values)
});
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_resetConfig, |env, config, template| {
    bridge::reset_config(&config, &template).err().unwrap_or_default()
});
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_feedback, |env| bridge::feedback());
export_void!(Java_io_github_kerxs_xxtplus_NativeBridge_clearStats, |env| bridge::clear_stats());
export_str!(
    Java_io_github_kerxs_xxtplus_NativeBridge_addCustomProvider,
    |env, saved, name, endpoint| bridge::add_custom_provider(&saved, &name, &endpoint)
);
export_str!(
    Java_io_github_kerxs_xxtplus_NativeBridge_removeCustomProvider,
    |env, saved, endpoint| bridge::remove_custom_provider(&saved, &endpoint)
);
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_listModels, |env, endpoint, key, proxy| {
    bridge::list_models(&endpoint, &key, &proxy)
});
export_str!(
    Java_io_github_kerxs_xxtplus_NativeBridge_testAi,
    |env, endpoint, key, model, proxy| bridge::test_ai(&endpoint, &key, &model, &proxy)
);
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_detectLanModels, |env, host| {
    bridge::detect_lan_models(&host)
});
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_listCourses, |env, config| {
    bridge::list_courses(&config)
});
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_dataStats, |env| bridge::data_stats());
export_str!(Java_io_github_kerxs_xxtplus_NativeBridge_exportLogs, |env, out_dir| {
    bridge::export_logs(&out_dir)
});
export_void!(Java_io_github_kerxs_xxtplus_NativeBridge_clearAccountData, |env, config| {
    bridge::clear_account_data(&config)
});
export_void!(Java_io_github_kerxs_xxtplus_NativeBridge_answer, |env, text| bridge::answer(&text));
export_void!(Java_io_github_kerxs_xxtplus_NativeBridge_networkChanged, |env| {
    bridge::network_changed()
});
export_void!(Java_io_github_kerxs_xxtplus_NativeBridge_stop, |env| bridge::stop());

/// 验证码识别 (the same model and preprocessing as the desktop); "" when it cannot read it.
#[no_mangle]
pub extern "system" fn Java_io_github_kerxs_xxtplus_NativeBridge_readCaptcha<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    png: jni::objects::JByteArray<'l>,
) -> jstring {
    let data = env.convert_byte_array(&png).unwrap_or_default();
    let text = guard(String::new(), || xxt_core::ocr::classify(&data).unwrap_or_default());
    out(&mut env, text)
}

#[no_mangle]
pub extern "system" fn Java_io_github_kerxs_xxtplus_NativeBridge_clearLogs<'l>(_env: JNIEnv<'l>, _c: JClass<'l>) -> jint {
    guard(0, bridge::clear_logs)
}

/// TaskService.Sink: `fun emit(json: String)`, called from the run's threads.
struct KotlinSink {
    vm: JavaVM,
    sink: GlobalRef,
}

impl bridge::JsonSink for KotlinSink {
    fn emit(&self, json: &str) {
        let Ok(mut env) = self.vm.attach_current_thread_permanently() else {
            return;
        };
        if let Ok(text) = env.new_string(json) {
            let _ = env.call_method(self.sink.as_obj(), "emit", "(Ljava/lang/String;)V", &[JValue::Object(&text)]);
            let _ = env.delete_local_ref(text);
        }
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_github_kerxs_xxtplus_NativeBridge_run<'l>(
    mut env: JNIEnv<'l>,
    _c: JClass<'l>,
    config: JString<'l>,
    data_dir: JString<'l>,
    pause_file: JString<'l>,
    sink: JObject<'l>,
) -> jint {
    let (config, data_dir, pause_file) = (s(&mut env, &config), s(&mut env, &data_dir), s(&mut env, &pause_file));
    let (Ok(vm), Ok(sink)) = (env.get_java_vm(), env.new_global_ref(sink)) else {
        return 1;
    };
    let sink: Arc<dyn bridge::JsonSink> = Arc::new(KotlinSink { vm, sink });
    guard(1, || bridge::run(&config, &data_dir, &pause_file, sink))
}
