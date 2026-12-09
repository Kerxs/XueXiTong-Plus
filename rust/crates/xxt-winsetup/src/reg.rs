//! The few registry calls install bookkeeping needs (HKCU writes, HKCU/HKLM reads).

#[derive(Clone, Copy)]
pub enum Root {
    User,
    Machine,
}

#[cfg(windows)]
mod imp {
    use super::Root;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn root(r: Root) -> HKEY {
        match r {
            Root::User => HKEY_CURRENT_USER,
            Root::Machine => HKEY_LOCAL_MACHINE,
        }
    }

    pub fn get_str(r: Root, path: &str, name: &str) -> Option<String> {
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root(r), wide(path).as_ptr(), 0, KEY_READ, &mut key) != ERROR_SUCCESS {
                return None;
            }
            let mut ty = 0u32;
            let mut size = 0u32;
            let n = wide(name);
            let mut out = None;
            if RegQueryValueExW(key, n.as_ptr(), std::ptr::null(), &mut ty, std::ptr::null_mut(), &mut size) == ERROR_SUCCESS
                && (ty == REG_SZ || ty == REG_EXPAND_SZ)
            {
                let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
                let mut size2 = (buf.len() * 2) as u32;
                if RegQueryValueExW(key, n.as_ptr(), std::ptr::null(), &mut ty, buf.as_mut_ptr() as *mut u8, &mut size2) == ERROR_SUCCESS {
                    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    out = Some(String::from_utf16_lossy(&buf[..len]));
                }
            }
            RegCloseKey(key);
            out
        }
    }

    fn with_key<T>(path: &str, f: impl FnOnce(HKEY) -> T) -> std::io::Result<T> {
        unsafe {
            let mut key: HKEY = std::ptr::null_mut();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            );
            if rc != ERROR_SUCCESS {
                return Err(std::io::Error::from_raw_os_error(rc as i32));
            }
            let out = f(key);
            RegCloseKey(key);
            Ok(out)
        }
    }

    pub fn set_str(path: &str, name: &str, value: &str) -> std::io::Result<()> {
        let rc = with_key(path, |key| unsafe {
            let data = wide(value);
            RegSetValueExW(
                key,
                wide(name).as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            )
        })?;
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(rc as i32))
        }
    }

    pub fn set_dword(path: &str, name: &str, value: u32) -> std::io::Result<()> {
        let rc = with_key(path, |key| unsafe {
            RegSetValueExW(key, wide(name).as_ptr(), 0, REG_DWORD, &value as *const u32 as *const u8, 4)
        })?;
        if rc == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(rc as i32))
        }
    }

    /// HKCU only.
    pub fn delete_tree(path: &str) {
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, wide(path).as_ptr());
            RegDeleteKeyW(HKEY_CURRENT_USER, wide(path).as_ptr());
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Root;
    pub fn get_str(_r: Root, _path: &str, _name: &str) -> Option<String> {
        None
    }
    pub fn set_str(_path: &str, _name: &str, _value: &str) -> std::io::Result<()> {
        Ok(())
    }
    pub fn set_dword(_path: &str, _name: &str, _value: u32) -> std::io::Result<()> {
        Ok(())
    }
    pub fn delete_tree(_path: &str) {}
}

pub use imp::*;
