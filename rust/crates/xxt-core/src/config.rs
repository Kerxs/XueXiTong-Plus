//! `config.ini`, read and written like Python's `ConfigParser(interpolation=None)`:
//! option names are lower-cased, `=` or `:` separates, `#` / `;` lines are comments, indented
//! lines continue the previous value, and writing produces `key = value` lines (so files stay
//! interchangeable with the 1.3.x versions).

use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ini {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl Ini {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn parse(text: &str) -> Self {
        let mut ini = Ini::new();
        let mut current: Option<usize> = None;
        let mut last_key: Option<(usize, usize, usize)> = None; // (section, option, indent)
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for raw in text.lines() {
            let indent = raw.len() - raw.trim_start().len();
            let line = raw.trim();
            if line.is_empty() {
                // an empty line ends a multi-line value (empty_lines_in_values keeps it, but values
                // never end with blank lines once stripped)
                if let Some((s, o, _)) = last_key {
                    let v = &mut ini.sections[s].1[o].1;
                    if !v.is_empty() {
                        v.push('\n');
                    }
                }
                continue;
            }
            if line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some((s, o, key_indent)) = last_key {
                if indent > key_indent && !line.starts_with('[') {
                    let v = &mut ini.sections[s].1[o].1;
                    if !v.is_empty() && !v.ends_with('\n') {
                        v.push('\n');
                    }
                    v.push_str(line);
                    continue;
                }
            }
            if line.starts_with('[') && line.ends_with(']') {
                let name = line[1..line.len() - 1].to_string();
                current = Some(ini.ensure_section(&name));
                last_key = None;
                continue;
            }
            let Some(sec) = current else { continue };
            let cut = match (line.find('='), line.find(':')) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let (key, value) = match cut {
                Some(at) => (line[..at].trim().to_lowercase(), line[at + 1..].trim().to_string()),
                None => (line.to_lowercase(), String::new()),
            };
            let opts = &mut ini.sections[sec].1;
            let idx = match opts.iter().position(|(k, _)| *k == key) {
                Some(i) => {
                    opts[i].1 = value;
                    i
                }
                None => {
                    opts.push((key, value));
                    opts.len() - 1
                }
            };
            last_key = Some((sec, idx, indent));
        }
        for (_, opts) in ini.sections.iter_mut() {
            for (_, v) in opts.iter_mut() {
                while v.ends_with('\n') {
                    v.pop();
                }
            }
        }
        ini
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        Ok(Self::parse(&fs::read_to_string(path)?))
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_default()
    }

    fn ensure_section(&mut self, name: &str) -> usize {
        if let Some(i) = self.sections.iter().position(|(n, _)| n == name) {
            return i;
        }
        self.sections.push((name.to_string(), Vec::new()));
        self.sections.len() - 1
    }

    pub fn has_section(&self, name: &str) -> bool {
        self.sections.iter().any(|(n, _)| n == name)
    }

    pub fn add_section(&mut self, name: &str) {
        self.ensure_section(name);
    }

    pub fn sections(&self) -> impl Iterator<Item = &str> {
        self.sections.iter().map(|(n, _)| n.as_str())
    }

    pub fn items(&self, section: &str) -> Vec<(String, String)> {
        self.sections
            .iter()
            .find(|(n, _)| n == section)
            .map(|(_, o)| o.clone())
            .unwrap_or_default()
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        let key = key.to_lowercase();
        self.sections
            .iter()
            .find(|(n, _)| n == section)
            .and_then(|(_, opts)| opts.iter().find(|(k, _)| *k == key))
            .map(|(_, v)| v.as_str())
    }

    pub fn get_or(&self, section: &str, key: &str, fallback: &str) -> String {
        self.get(section, key).unwrap_or(fallback).to_string()
    }

    pub fn has_option(&self, section: &str, key: &str) -> bool {
        self.get(section, key).is_some()
    }

    /// Python ConfigParser.getboolean: 1/yes/true/on and 0/no/false/off.
    pub fn get_bool(&self, section: &str, key: &str, fallback: bool) -> bool {
        match self.get(section, key).map(|v| v.trim().to_lowercase()) {
            Some(v) if ["1", "yes", "true", "on"].contains(&v.as_str()) => true,
            Some(v) if ["0", "no", "false", "off"].contains(&v.as_str()) => false,
            _ => fallback,
        }
    }

    pub fn get_i64(&self, section: &str, key: &str, fallback: i64) -> i64 {
        self.get(section, key)
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(fallback)
    }

    pub fn get_f64(&self, section: &str, key: &str, fallback: f64) -> f64 {
        self.get(section, key)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .unwrap_or(fallback)
    }

    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let s = self.ensure_section(section);
        let key = key.to_lowercase();
        let opts = &mut self.sections[s].1;
        match opts.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value.to_string(),
            None => opts.push((key, value.to_string())),
        }
    }

    pub fn remove(&mut self, section: &str, key: &str) {
        let key = key.to_lowercase();
        if let Some((_, opts)) = self.sections.iter_mut().find(|(n, _)| n == section) {
            opts.retain(|(k, _)| *k != key);
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (name, opts) in &self.sections {
            out.push_str(&format!("[{name}]\n"));
            for (k, v) in opts {
                out.push_str(&format!("{k} = {}\n", v.replace('\n', "\n\t")));
            }
            out.push('\n');
        }
        out
    }

    /// Atomic write (temp file + rename).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, self.to_text().as_bytes())
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let tmp = folder.join(format!(
        ".{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("file"),
        std::process::id()
    ));
    fs::write(&tmp, data)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_like_configparser() {
        let ini = Ini::parse("# c\n[common]\nUserName = 138\npassword: a%b=c\nempty =\n[tiku]\nprovider=AI\n");
        assert_eq!(ini.get("common", "username"), Some("138"));
        assert_eq!(ini.get("common", "password"), Some("a%b=c"));
        assert_eq!(ini.get("common", "empty"), Some(""));
        assert_eq!(
            ini.to_text(),
            "[common]\nusername = 138\npassword = a%b=c\nempty = \n\n[tiku]\nprovider = AI\n\n"
        );
    }

    #[test]
    fn continuation_lines() {
        let ini = Ini::parse("[a]\nk = one\n  two\nn = 1\n");
        assert_eq!(ini.get("a", "k"), Some("one\ntwo"));
        assert_eq!(ini.get("a", "n"), Some("1"));
    }

    #[test]
    fn booleans() {
        let ini = Ini::parse("[a]\nx = True\ny = off\n");
        assert!(ini.get_bool("a", "x", false));
        assert!(!ini.get_bool("a", "y", true));
        assert!(ini.get_bool("a", "z", true));
    }
}
