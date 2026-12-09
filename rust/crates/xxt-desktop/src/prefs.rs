//! Interface preferences in the registry where Qt's QSettings kept them:
//! `HKCU\Software\<org>\学习通PLUS`, a key such as "ui/theme" being subkey `ui`, value `theme`.
//! Qt wrote bools as the strings "true" / "false" and some ints as REG_DWORD; both are read.
//! `CHAOXING_DESKTOP_SETTINGS_ORG` replaces the organisation (tests never touch the real one).

pub const APP_NAME: &str = "学习通PLUS";

pub fn org() -> String {
    std::env::var("CHAOXING_DESKTOP_SETTINGS_ORG")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "ChaoxingDesktop".into())
}

pub fn root_path() -> String {
    format!("Software\\{}\\{}", org(), APP_NAME)
}

fn split(key: &str) -> (String, String) {
    match key.rsplit_once('/') {
        Some((dir, name)) => (format!("{}\\{}", root_path(), dir.replace('/', "\\")), name.to_string()),
        None => (root_path(), key.to_string()),
    }
}

#[cfg(windows)]
mod reg {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn get(path: &str, name: &str) -> Option<String> {
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, KEY_READ, &mut key) != ERROR_SUCCESS {
                return None;
            }
            let n = wide(name);
            let mut kind = 0u32;
            let mut size = 0u32;
            let mut out = None;
            if RegQueryValueExW(key, n.as_ptr(), std::ptr::null(), &mut kind, std::ptr::null_mut(), &mut size) == ERROR_SUCCESS {
                let mut buf = vec![0u8; size as usize + 2];
                let mut size2 = size;
                if RegQueryValueExW(key, n.as_ptr(), std::ptr::null(), &mut kind, buf.as_mut_ptr(), &mut size2) == ERROR_SUCCESS {
                    out = match kind {
                        REG_DWORD if size2 >= 4 => Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]).to_string()),
                        REG_QWORD if size2 >= 8 => Some(u64::from_le_bytes(buf[..8].try_into().unwrap()).to_string()),
                        REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ => {
                            let w: Vec<u16> = buf[..size2 as usize]
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                                .collect();
                            let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
                            Some(String::from_utf16_lossy(&w[..end]))
                        }
                        _ => None,
                    };
                }
            }
            RegCloseKey(key);
            out
        }
    }

    pub fn set(path: &str, name: &str, value: &str) -> bool {
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            ) != ERROR_SUCCESS
            {
                return false;
            }
            let data = wide(value);
            let ok = RegSetValueExW(
                key,
                wide(name).as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            ) == ERROR_SUCCESS;
            RegCloseKey(key);
            ok
        }
    }

    pub fn delete_tree(path: &str) {
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, wide(path).as_ptr());
            RegDeleteKeyW(HKEY_CURRENT_USER, wide(path).as_ptr());
        }
    }
}

#[cfg(not(windows))]
mod reg {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static MEM: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    pub fn get(path: &str, name: &str) -> Option<String> {
        MEM.lock().unwrap().as_ref()?.get(&format!("{path}/{name}")).cloned()
    }
    pub fn set(path: &str, name: &str, value: &str) -> bool {
        MEM.lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(format!("{path}/{name}"), value.into());
        true
    }
    pub fn delete_tree(_path: &str) {
        *MEM.lock().unwrap() = None;
    }
}

pub fn get(key: &str) -> Option<String> {
    let (path, name) = split(key);
    reg::get(&path, &name)
}

pub fn get_or(key: &str, default: &str) -> String {
    get(key).unwrap_or_else(|| default.to_string())
}

pub fn get_bool(key: &str, default: bool) -> bool {
    match get(key).map(|v| v.trim().to_lowercase()) {
        Some(v) if v == "true" || v == "1" => true,
        Some(v) if v == "false" || v == "0" => false,
        _ => default,
    }
}

pub fn get_i64(key: &str, default: i64) -> i64 {
    get(key)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|v| v as i64)
        .unwrap_or(default)
}

pub fn set(key: &str, value: &str) {
    let (path, name) = split(key);
    reg::set(&path, &name, value);
}

pub fn set_bool(key: &str, value: bool) {
    set(key, if value { "true" } else { "false" });
}

/// The whole settings tree (卸载 → 删除全部数据): `Software\<org>`, like 1.3.5.
pub fn clear_all() {
    reg::delete_tree(&format!("Software\\{}", org()));
}

/// Windows apps in dark mode (Settings → Personalization → Colors)?
pub fn system_dark() -> bool {
    reg::get(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme").is_some_and(|v| v.trim() == "0")
}
