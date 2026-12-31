use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const TEMPLATE: &str = include_str!("../config.example.ini");

#[derive(Clone)]
struct Entry {
    value: String,
    // Byte ranges exclude intervening comments and blank lines.
    lines: Vec<Range<usize>>,
}

#[derive(Clone, Default)]
struct Ini {
    sections: HashMap<String, usize>,
    entries: HashMap<(String, String), Entry>,
}

fn name(section: &str, key: &str) -> (String, String) {
    (section.to_ascii_lowercase(), key.to_ascii_lowercase())
}

fn parse(text: &str) -> io::Result<Ini> {
    let mut ini = Ini::default();
    let mut section = String::new();
    let mut previous: Option<(&mut Entry, usize)> = None;
    let body = text.trim_start_matches('\u{feff}');
    let mut pos = text.len() - body.len();
    for (i, raw) in body.split_inclusive('\n').enumerate() {
        let start = pos;
        pos += raw.len();
        let line = raw.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Invalid INI at line {}", i + 1),
            )
        };
        let indent = raw.len() - raw.trim_start().len();
        if let Some((entry, base)) = &mut previous {
            if indent > *base {
                if !entry.value.is_empty() {
                    entry.value.push('\n');
                }
                entry.value.push_str(line);
                entry.lines.push(start..pos);
                continue;
            }
        }
        previous = None;
        if let Some(header) = line.strip_prefix('[') {
            let (title, _) = header.split_once(']').ok_or_else(invalid)?;
            section = title.trim().to_ascii_lowercase();
            if section.is_empty() || ini.sections.insert(section.clone(), pos).is_some() {
                return Err(invalid());
            }
            continue;
        }
        let (key, value) = line.split_once(['=', ':']).ok_or_else(invalid)?;
        if section.is_empty() || key.trim().is_empty() {
            return Err(invalid());
        }
        let slot = ini.entries.entry(name(&section, key.trim()));
        let std::collections::hash_map::Entry::Vacant(slot) = slot else {
            return Err(invalid());
        };
        let entry = slot.insert(Entry {
            value: value.trim().into(),
            lines: std::iter::once(start..pos).collect(),
        });
        previous = Some((entry, indent));
    }
    Ok(ini)
}

#[derive(Clone)]
pub struct Config {
    text: String,
    ini: Ini,
    defaults: Ini,
}

impl Config {
    pub fn load(path: &Path) -> io::Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                atomic_write(path, TEMPLATE.as_bytes())?;
                TEMPLATE.to_owned()
            }
            Err(e) => return Err(e),
        };
        Ok(Self {
            ini: parse(&text)?,
            text,
            defaults: parse(TEMPLATE)?,
        })
    }

    pub fn get(&self, section: &str, key: &str) -> &str {
        let id = name(section, key);
        self.ini
            .entries
            .get(&id)
            .or_else(|| self.defaults.entries.get(&id))
            .map_or("", |entry| entry.value.as_str())
    }

    pub fn account(&self) -> String {
        let mut user = self.get("account", "username").trim().to_owned();
        if user.is_empty() {
            return user;
        }
        if !user.contains('@') {
            user.push_str(self.get("account", "suffix"));
        }
        if !user.starts_with(',') {
            user.insert_str(0, self.get("account", "prefix"));
        }
        user
    }

    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let id = name(section, key);
        let nl = if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut text = self.text.clone();
        let mut indent = String::new();
        let at = if let Some(entry) = self.ini.entries.get(&id) {
            for range in entry.lines.iter().skip(1).rev() {
                text.replace_range(range.clone(), "");
            }
            let range = &entry.lines[0];
            let line = &text[range.clone()];
            indent.push_str(&line[..line.len() - line.trim_start().len()]);
            let at = range.start + line.find(['=', ':']).unwrap() + 1;
            text.replace_range(at..range.end, "");
            at
        } else {
            let mut at = if let Some(&pos) = self.ini.sections.get(&id.0) {
                pos
            } else {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push_str(nl);
                }
                text.push_str(&format!("[{section}]{nl}"));
                text.len()
            };
            if !text[..at].ends_with('\n') {
                text.insert_str(at, nl);
                at += nl.len();
            }
            let field = format!("{key} =");
            text.insert_str(at, &field);
            at + field.len()
        };
        let mut replacement = String::new();
        for (i, part) in value.lines().enumerate() {
            if i == 0 {
                replacement.push(' ');
            } else {
                replacement.push_str(nl);
                replacement.push_str(&indent);
                replacement.push_str("    ");
            }
            replacement.push_str(part);
        }
        replacement.push_str(nl);
        text.insert_str(at, &replacement);
        if let Ok(ini) = parse(&text) {
            self.text = text;
            self.ini = ini;
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        atomic_write(path, self.text.as_bytes())
    }

    pub fn num(&self, section: &str, key: &str, default: u64) -> u64 {
        let s = self.get(section, key);
        s.parse()
            .ok()
            .or_else(|| {
                s.parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .map(|n| n as u64)
            })
            .unwrap_or(default)
    }

    pub fn log_path(&self) -> PathBuf {
        let file = self.get("daemon", "log_file");
        let path = PathBuf::from(if file.is_empty() {
            "logs/auto_login.log"
        } else {
            file
        });
        if path.is_absolute() {
            path
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        }
    }

    pub fn log(&self, level: &str, message: &str) -> io::Result<()> {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.log_path();
        make_parent(&path)?;
        // One-shot CLI checks and the tray process may share the same log.
        // Lock a sidecar so readers can keep the active log open on Windows.
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)?;
        guard.lock()?;
        // Rust's Windows OpenOptions shares read, write and delete by default.
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)?;
        let mut t = Default::default();
        unsafe { GetLocalTime(&mut t) };
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} [{level:<7}] {message}\r\n",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        let size = file.seek(SeekFrom::End(0))?;
        let limit = self.num("daemon", "log_max_bytes", 1048576).max(65536);
        if size > 0 && size.saturating_add(line.len() as u64) >= limit {
            let count = self.num("daemon", "log_backup_count", 3).clamp(1, 100);
            // Retry a failed rotation on the next write, keeping the live log intact.
            let _ = rotate(&path, &mut file, count);
            file.seek(SeekFrom::End(0))?;
        }
        file.write_all(line.as_bytes())
    }
}

fn rotate(path: &Path, file: &mut File, count: u64) -> io::Result<()> {
    let backup = |n: u64| {
        let mut p = path.as_os_str().to_owned();
        p.push(format!(".{n}"));
        PathBuf::from(p)
    };
    file.rewind()?;
    replace_with(&backup(1), |out| {
        io::copy(file, out)?;
        for n in (1..count).rev() {
            match fs::rename(backup(n), backup(n + 1)) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                result => result?,
            }
        }
        Ok(())
    })?;
    file.set_len(0)
}

fn make_parent(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, |f| f.write_all(bytes))
}

fn replace_with(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    make_parent(path)?;
    let (tmp, mut file) = loop {
        let tmp = path.with_file_name(format!(
            ".campus-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    // On Windows std::fs::rename uses MoveFileExW with REPLACE_EXISTING.
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

#[cfg(test)]
mod config_tests {
    use super::*;
    use std::io::Read;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "campus-test-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn template_and_account() -> io::Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("nested/config.ini");
        let mut cfg = Config::load(&path)?;
        assert_eq!(fs::read_to_string(&path)?, TEMPLATE);
        assert_eq!(cfg.account(), "");
        assert_eq!(cfg.get("check", "probes").lines().count(), 3);
        cfg.set("account", "username", "test");
        cfg.set("account", "suffix", "@demo");
        assert_eq!(cfg.account(), ",0,test@demo");
        cfg.set("account", "username", ",1,test@custom");
        assert_eq!(cfg.account(), ",1,test@custom");
        Ok(())
    }

    #[test]
    fn round_trip_custom_ini() -> io::Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("custom.ini");
        let custom = "\u{feff}[custom]\r\nKey: a=b#c%\r\n[check]\r\nprobes =\r\n    a|200|\r\n; keep\r\n    b|204|\r\ninterval=42.5";
        fs::write(&path, custom)?;
        let mut cfg = Config::load(&path)?;
        assert_eq!(cfg.get("check", "probes"), "a|200|\nb|204|");
        assert_eq!(cfg.num("check", "interval", 0), 42);
        assert_eq!(cfg.get("portal", "port"), "801");
        cfg.set("check", "probes", "x|200|\ny|204|");
        cfg.set("check", "timeout", "9");
        cfg.set("account", "username", "假用户");
        cfg.save(&path)?;
        let saved = fs::read_to_string(&path)?;
        assert!(saved.starts_with("\u{feff}[custom]\r\nKey: a=b#c%\r\n"));
        assert!(saved.contains("; keep\r\n"));
        let cfg = Config::load(&path)?;
        assert_eq!(cfg.get("check", "probes"), "x|200|\ny|204|");
        assert_eq!(cfg.num("check", "timeout", 0), 9);
        assert_eq!(cfg.account(), ",0,假用户");
        Ok(())
    }

    #[test]
    fn rotate_with_reader_and_blocked_backup() -> io::Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("test.log");
        let backup = dir.0.join("test.log.1");
        let mut cfg = Config::load(&dir.0.join("config.ini"))?;
        cfg.set("daemon", "log_file", path.to_str().unwrap());
        assert_eq!(cfg.log_path(), path);
        cfg.set("daemon", "log_max_bytes", "65536");
        cfg.set("daemon", "log_backup_count", "1");
        fs::write(&path, vec![b'x'; 65536])?;
        let mut reader = File::open(&path)?;
        fs::create_dir(&backup)?;
        cfg.log("WARN", "first")?;
        let before = fs::read_to_string(&path)?;
        assert!(before.ends_with("[WARN   ] first\r\n"));
        fs::remove_dir(&backup)?;
        cfg.log("INFO", "second")?;
        assert_eq!(fs::read_to_string(&backup)?, before);
        let mut after = String::new();
        reader.read_to_string(&mut after)?;
        assert_eq!(&after[19..], " [INFO   ] second\r\n");
        Ok(())
    }
}
