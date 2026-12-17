use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

use tracing::Level;
use tracing::level_filters::LevelFilter;

const RELOAD_MS: u64 = 1000;

const LEVELS: [(&str, LevelFilter); 6] = [
    ("off", LevelFilter::OFF),
    ("error", LevelFilter::ERROR),
    ("warn", LevelFilter::WARN),
    ("info", LevelFilter::INFO),
    ("debug", LevelFilter::DEBUG),
    ("trace", LevelFilter::TRACE),
];

/// Reports a problem of applog itself. Unlike `eprintln!`, never panics.
pub(crate) fn warn(message: &str) {
    let _ = writeln!(io::stderr(), "applog: {message}");
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Rotation {
    Daily,
    Hourly,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Settings {
    pub level: LevelFilter,
    pub lib_level: LevelFilter,
    pub file: PathBuf,
    pub rotation: Rotation,
    pub keep: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            level: LevelFilter::INFO,
            lib_level: LevelFilter::WARN,
            file: "logs/app.log".into(),
            rotation: Rotation::Daily,
            keep: 14,
        }
    }
}

impl Settings {
    /// Takes over every valid line of `text` and returns the problems found.
    /// An invalid level falls back to the one in `previous`.
    fn apply(&mut self, text: &str, previous: &Settings) -> Vec<String> {
        let mut problems = Vec::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                problems.push(format!("expected key=value in applog.conf, got {line:?}"));
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let valid = match key {
                "level" => set(&mut self.level, parse_level(value)),
                "lib_level" => set(&mut self.lib_level, parse_level(value)),
                "file" => set(
                    &mut self.file,
                    Path::new(value)
                        .file_name()
                        .filter(|_| !value.ends_with(['/', '\\']))
                        .map(|_| value.into()),
                ),
                "rotation" => set(
                    &mut self.rotation,
                    match value {
                        "daily" => Some(Rotation::Daily),
                        "hourly" => Some(Rotation::Hourly),
                        _ => None,
                    },
                ),
                "keep" => set(&mut self.keep, value.parse().ok()),
                _ => {
                    problems.push(format!("unknown key in applog.conf: {key:?}"));
                    continue;
                }
            };
            if !valid {
                match key {
                    "level" => self.level = previous.level,
                    "lib_level" => self.lib_level = previous.lib_level,
                    _ => {}
                }
                problems.push(format!("invalid {key} in applog.conf: {value:?}"));
            }
        }
        problems
    }
}

fn set<T>(target: &mut T, value: Option<T>) -> bool {
    match value {
        Some(value) => {
            *target = value;
            true
        }
        None => false,
    }
}

// Not LevelFilter::from_str: it also accepts numbers and an empty string.
fn parse_level(value: &str) -> Option<LevelFilter> {
    LEVELS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(value))
        .map(|(_, level)| *level)
}

fn to_index(level: LevelFilter) -> u8 {
    LEVELS.iter().position(|(_, l)| *l == level).unwrap_or(0) as u8
}

/// What the last read found: the content, no file, or an error.
type Seen = Result<Option<Vec<u8>>, io::ErrorKind>;

fn read(path: &Path) -> Seen {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.kind()),
    }
}

/// The settings in `seen` and the problems found. A key that is missing from the file has its
/// default, but without a usable file everything stays as in `previous`.
fn settings_from(seen: &Seen, previous: Settings) -> (Settings, Vec<String>) {
    let problem = match seen {
        Ok(None) => return (previous, Vec::new()),
        Ok(Some(bytes)) => match std::str::from_utf8(bytes) {
            // An editor can empty the file for a moment while it saves.
            Ok(text) if text.trim().is_empty() => return (previous, Vec::new()),
            Ok(text) => {
                let mut settings = Settings::default();
                let problems = settings.apply(text, &previous);
                return (settings, problems);
            }
            Err(_) => "applog.conf is not UTF-8 text".into(),
        },
        Err(kind) => format!("cannot read applog.conf: {kind}"),
    };
    (previous, vec![problem])
}

/// Holds the current levels and re-reads them from `applog.conf`.
pub(crate) struct Watcher {
    path: PathBuf,
    level: AtomicU8,
    lib_level: AtomicU8,
    next_read_ms: AtomicU64,
    seen: Mutex<Seen>,
}

impl Watcher {
    pub fn new(path: PathBuf) -> (Watcher, Settings, Vec<String>) {
        let seen = read(&path);
        let (settings, warnings) = settings_from(&seen, Settings::default());
        let watcher = Watcher {
            path,
            level: AtomicU8::new(to_index(settings.level)),
            lib_level: AtomicU8::new(to_index(settings.lib_level)),
            next_read_ms: AtomicU64::new(RELOAD_MS),
            seen: Mutex::new(seen),
        };
        (watcher, settings, warnings)
    }

    /// Re-reads the levels when a second has passed. `elapsed` counts from creation.
    pub fn poll(&self, elapsed: Duration) -> Vec<String> {
        let now = elapsed.as_millis() as u64;
        if now < self.next_read_ms.load(Ordering::Relaxed) {
            return Vec::new();
        }
        // One thread reads the file. The others go on with the current levels.
        let Ok(mut last) = self.seen.try_lock() else {
            return Vec::new();
        };
        if now < self.next_read_ms.load(Ordering::Relaxed) {
            return Vec::new();
        }
        self.next_read_ms.store(now + RELOAD_MS, Ordering::Relaxed);

        let seen = read(&self.path);
        if seen == *last {
            return Vec::new();
        }
        let previous = Settings {
            level: current(&self.level),
            lib_level: current(&self.lib_level),
            ..Settings::default()
        };
        let (settings, problems) = settings_from(&seen, previous);
        self.level
            .store(to_index(settings.level), Ordering::Relaxed);
        self.lib_level
            .store(to_index(settings.lib_level), Ordering::Relaxed);
        *last = seen;
        problems
    }

    /// The most detailed level that is wanted from the app or a library.
    pub fn max_level(&self) -> LevelFilter {
        current(&self.level).max(current(&self.lib_level))
    }

    pub fn allows(&self, is_app: bool, level: &Level) -> bool {
        let limit = if is_app { &self.level } else { &self.lib_level };
        *level <= current(limit)
    }
}

fn current(level: &AtomicU8) -> LevelFilter {
    LEVELS[level.load(Ordering::Relaxed) as usize].1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// A watcher on a fresh file. Keep the directory alive while using it.
    fn start(conf: Option<&str>) -> (tempfile::TempDir, PathBuf, Watcher, Settings, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("applog.conf");
        if let Some(conf) = conf {
            fs::write(&path, conf).unwrap();
        }
        let (watcher, settings, warnings) = Watcher::new(path.clone());
        (dir, path, watcher, settings, warnings)
    }

    #[test]
    fn missing_file_uses_defaults() {
        let (_dir, _, w, s, warnings) = start(None);
        assert_eq!(s, Settings::default());
        assert_eq!(s.file, Path::new("logs/app.log"));
        assert_eq!(
            (s.level, s.lib_level, s.rotation, s.keep),
            (LevelFilter::INFO, LevelFilter::WARN, Rotation::Daily, 14)
        );
        assert!(warnings.is_empty());
        assert!(w.allows(true, &Level::INFO) && !w.allows(true, &Level::DEBUG));
        assert!(w.allows(false, &Level::WARN) && !w.allows(false, &Level::INFO));
    }

    #[test]
    fn reads_every_key_with_bom_crlf_comments() {
        let (_dir, _, w, s, warnings) = start(Some(
            "\u{feff}# c\r\n level = DEBUG \r\n\r\nlib_level=off\r\nfile=x/y.log\r\nrotation=hourly\r\nkeep=0\r\n",
        ));
        assert_eq!(
            s,
            Settings {
                level: LevelFilter::DEBUG,
                lib_level: LevelFilter::OFF,
                file: "x/y.log".into(),
                rotation: Rotation::Hourly,
                keep: 0
            }
        );
        assert!(warnings.is_empty());
        assert!(!w.allows(false, &Level::ERROR));
    }

    #[test]
    fn bad_values_fall_back_and_warn() {
        let (_dir, _, _, s, warnings) = start(Some(
            "level=loud\nlib_level=\nfile=\nrotation=weekly\nkeep=-1\ncolor=red\nnonsense\n",
        ));
        assert_eq!(s, Settings::default());
        assert_eq!(warnings.len(), 7);
        assert!(warnings[0].contains("level") && warnings[0].contains("loud"));
    }

    #[test]
    fn a_directory_is_not_a_log_file() {
        for value in ["logs/", "logs\\"] {
            let (_dir, _, _, s, warnings) = start(Some(&format!("file={value}")));
            assert_eq!(s, Settings::default());
            assert_eq!(warnings.len(), 1);
        }
    }

    #[test]
    fn level_changes_after_one_second() {
        let (_dir, path, w, _, _) = start(Some("level=info"));
        fs::write(&path, "level=debug").unwrap();
        assert!(w.poll(Duration::from_millis(999)).is_empty());
        assert!(!w.allows(true, &Level::DEBUG));
        w.poll(secs(1));
        assert!(w.allows(true, &Level::DEBUG));
    }

    #[test]
    fn file_created_later_is_picked_up() {
        let (_dir, path, w, _, _) = start(None);
        fs::write(&path, "level=trace").unwrap();
        w.poll(secs(1));
        assert!(w.allows(true, &Level::TRACE));
    }

    #[test]
    fn invalid_deleted_or_utf16_keeps_level_and_warns_once() {
        let (_dir, path, w, _, _) = start(Some("level=debug"));
        fs::write(&path, "level=loud").unwrap();
        assert_eq!(w.poll(secs(1)).len(), 1);
        assert!(w.poll(secs(2)).is_empty());
        fs::remove_file(&path).unwrap();
        assert!(w.poll(secs(3)).is_empty());
        let utf16: Vec<u8> = "\u{feff}level=error"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        fs::write(&path, utf16).unwrap();
        assert_eq!(w.poll(secs(4)).len(), 1);
        assert!(w.poll(secs(5)).is_empty());
        assert!(w.allows(true, &Level::DEBUG));
    }

    #[test]
    fn removed_key_goes_back_to_the_default() {
        let (_dir, path, w, _, _) = start(Some("level=debug\nlib_level=trace"));
        // An empty file is one that is being saved.
        fs::write(&path, "").unwrap();
        w.poll(secs(1));
        assert!(w.allows(true, &Level::DEBUG) && w.allows(false, &Level::TRACE));
        fs::write(&path, "# level=debug\nlib_level=loud").unwrap();
        assert_eq!(w.poll(secs(2)).len(), 1);
        assert!(w.allows(true, &Level::INFO) && !w.allows(true, &Level::DEBUG));
        assert!(w.allows(false, &Level::TRACE));
    }
}
