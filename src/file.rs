use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::config::{Rotation, Settings, warn};

/// How long to wait before opening the file again, after an error and also without one:
/// writing to a file that was deleted or replaced gives no error.
const REOPEN: Duration = Duration::from_secs(1);

/// The current log file. Starts a new one when the date in the file name changes.
#[derive(Default)]
pub(crate) struct LogFile {
    open: Option<OpenFile>,
    failed_at: Option<Instant>,
}

struct OpenFile {
    file: File,
    path: PathBuf,
    /// The date in the file name.
    date: String,
    /// The last time it was opened, or could not be opened again.
    opened_at: Instant,
    reopen_failed: bool,
}

impl LogFile {
    /// Writes `rest` as one line after the time. A line that cannot be written goes to stderr.
    pub fn write(&mut self, settings: &Settings, rest: &str) {
        let now = chrono::Local::now();
        let ts = now.format("%Y-%m-%dT%H:%M:%S%.3f%:z");
        let line = format!("ts={ts}, {rest}\n");
        if self.failed_at.is_none_or(|at| at.elapsed() >= REOPEN) {
            let date = now.format(match settings.rotation {
                Rotation::Daily => "%Y-%m-%d",
                Rotation::Hourly => "%Y-%m-%d-%H",
            });
            match self.append(settings, &date.to_string(), line.as_bytes()) {
                Ok(()) => {
                    self.failed_at = None;
                    // The open file may not be the one that has the name now.
                    if !self.open.as_ref().is_some_and(|open| open.reopen_failed) {
                        return;
                    }
                }
                Err(error) => {
                    self.open = None;
                    self.failed_at = Some(Instant::now());
                    let file = settings.file.display();
                    warn(&format!("cannot write {file}: {error}"));
                }
            }
        }
        let _ = io::stderr().write_all(line.as_bytes());
    }

    fn append(&mut self, settings: &Settings, date: &str, line: &[u8]) -> io::Result<()> {
        match &mut self.open {
            Some(current) if current.date == date => {
                if current.opened_at.elapsed() >= REOPEN {
                    match open(settings, date) {
                        Ok(new) => *current = new,
                        // For example after the app gave up the rights to open it.
                        Err(error) if current.path.exists() => {
                            current.opened_at = Instant::now();
                            if !current.reopen_failed {
                                let path = current.path.display();
                                warn(&format!(
                                    "cannot open {path} again, lines go to the open file and to stderr: {error}"
                                ));
                            }
                            current.reopen_failed = true;
                        }
                        Err(error) => return Err(error),
                    }
                }
            }
            _ => {
                self.open = Some(open(settings, date)?);
                if let Err(error) = prune(settings, date) {
                    warn(&format!("cannot delete old log files: {error}"));
                }
            }
        }
        match &mut self.open {
            Some(open) => open.file.write_all(line),
            None => Ok(()),
        }
    }
}

/// What is around the date in the name of a log file: `app.` and `.log`.
fn name_parts(settings: &Settings) -> (String, String) {
    let stem = settings.file.file_stem().unwrap_or_default();
    let suffix = settings.file.extension();
    (
        format!("{}.", stem.to_string_lossy()),
        suffix.map_or(String::new(), |s| format!(".{}", s.to_string_lossy())),
    )
}

fn open(settings: &Settings, date: &str) -> io::Result<OpenFile> {
    let (prefix, suffix) = name_parts(settings);
    let path = settings
        .file
        .with_file_name(format!("{prefix}{date}{suffix}"));
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(&path)?;
    // After a crash or a full disk the last line can lack its end.
    if file.seek(SeekFrom::End(0))? > 0 {
        let mut last = [0];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            file.write_all(b"\n")?;
        }
    }
    Ok(OpenFile {
        file,
        path,
        date: date.to_owned(),
        opened_at: Instant::now(),
        reopen_failed: false,
    })
}

/// Deletes the oldest log files until `keep` are left, never the one of `current`.
fn prune(settings: &Settings, current: &str) -> io::Result<()> {
    if settings.keep == 0 {
        return Ok(());
    }
    let (prefix, suffix) = name_parts(settings);
    let mut old: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(settings.file.parent().unwrap_or(&settings.file))? {
        let entry = entry?;
        let name = entry.file_name();
        let date = name
            .to_str()
            .and_then(|name| name.strip_prefix(&prefix)?.strip_suffix(&suffix));
        if let Some(date) = date.filter(|date| is_file_date(date) && *date != current) {
            old.push((date.to_owned(), entry.path()));
        }
    }
    old.sort();
    let surplus = old.len().saturating_sub(settings.keep - 1);
    // A file that another program holds open must not keep the others from being deleted.
    let mut result = Ok(());
    for (_, path) in &old[..surplus] {
        result = result.and(fs::remove_file(path));
    }
    result
}

/// `2026-12-17` or `2026-12-17-14`.
fn is_file_date(text: &str) -> bool {
    matches!(text.len(), 10 | 13)
        && text.bytes().enumerate().all(|(i, byte)| match i {
            4 | 7 | 10 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn settings(dir: &Path, keep: usize) -> Settings {
        Settings {
            file: dir.join("app.log"),
            keep,
            ..Settings::default()
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn new_date_starts_a_file_and_deletes_the_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path(), 2);
        let mut log = LogFile::default();
        for date in ["2026-01-01", "2026-01-01", "2026-01-02", "2026-01-03"] {
            log.append(&settings, date, b"x\n").unwrap();
        }
        assert_eq!(
            names(dir.path()),
            ["app.2026-01-02.log", "app.2026-01-03.log"]
        );
        // The clock goes back: the current file is the oldest, and stays.
        log.append(&settings, "2026-01-01", b"y\n").unwrap();
        assert_eq!(
            names(dir.path()),
            ["app.2026-01-01.log", "app.2026-01-03.log"]
        );
    }

    /// Makes the next `append` open the file again.
    fn let_a_second_pass(log: &mut LogFile) {
        log.open.as_mut().unwrap().opened_at -= REOPEN;
    }

    #[test]
    fn keeps_the_open_file_when_it_cannot_be_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let settings = settings(dir.path(), 2);
        let mut log = LogFile::default();
        log.append(&settings, "2026-01-01", b"x\n").unwrap();
        let path = dir.path().join("app.2026-01-01.log");
        let writable = fs::metadata(&path).unwrap().permissions();
        let mut readonly = writable.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        let_a_second_pass(&mut log);
        let result = log.append(&settings, "2026-01-01", b"y\n");
        fs::set_permissions(&path, writable).unwrap();
        result.unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "x\ny\n");
    }

    #[test]
    fn a_deleted_file_that_cannot_be_created_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        let settings = settings(&logs, 2);
        let mut log = LogFile::default();
        log.append(&settings, "2026-01-01", b"x\n").unwrap();
        fs::remove_dir_all(&logs).unwrap();
        fs::write(&logs, "a file, not a directory").unwrap();
        let_a_second_pass(&mut log);
        assert!(log.append(&settings, "2026-01-01", b"y\n").is_err());
    }

    #[test]
    fn a_file_that_cannot_be_deleted_does_not_stop_the_others() {
        let dir = tempfile::tempdir().unwrap();
        // Deleting a directory as a file fails.
        fs::create_dir(dir.path().join("app.2020-01-01.log")).unwrap();
        fs::write(dir.path().join("app.2020-01-02.log"), "").unwrap();
        assert!(prune(&settings(dir.path(), 1), "2026-01-01").is_err());
        assert_eq!(names(dir.path()), ["app.2020-01-01.log"]);
    }
}
