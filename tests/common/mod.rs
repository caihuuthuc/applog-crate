use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use std::{env, fs, thread};

use chrono::Timelike;
use tempfile::TempDir;

const CHILD: &str = "APPLOG_TEST_CHILD";

pub struct Run {
    pub dir: TempDir,
    pub stderr: String,
}

/// Runs `body` in a process of its own, in a temporary directory, because the
/// global subscriber can be set only once per process.
/// Returns `None` in that child process.
pub fn run(test_name: &str, conf: Option<&str>, body: impl FnOnce()) -> Option<Run> {
    if env::var_os(CHILD).is_some() {
        body();
        return None;
    }
    // The date and hour in file names must not change between the run and the checks.
    let now = chrono::Local::now();
    let left = 3600 - (now.minute() * 60 + now.second());
    if left < 10 {
        thread::sleep(Duration::from_secs(left.into()));
    }
    let dir = tempfile::tempdir().unwrap();
    if let Some(conf) = conf {
        fs::write(dir.path().join("applog.conf"), conf).unwrap();
    }
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", test_name, "--nocapture"])
        .current_dir(dir.path())
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "child failed\n{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "{test_name} did not run");
    Some(Run { dir, stderr })
}

impl Run {
    pub fn files(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(self.dir.path().join("logs")) else {
            return Vec::new();
        };
        let mut files: Vec<_> = entries.map(|e| e.unwrap().path()).collect();
        files.sort();
        files
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for file in self.files() {
            lines.extend(fs::read_to_string(file).unwrap().lines().map(String::from));
        }
        lines
    }

    pub fn ids(&self) -> Vec<String> {
        // `tag=T, id=1` as `T-1`.
        let id = |line: &String| {
            let mut fields = line.split(", ").skip(2);
            let tag = fields.next().unwrap().replace("tag=", "");
            let id = fields.next().unwrap().replace("id=", "");
            format!("{tag}-{id}")
        };
        self.lines().iter().map(id).collect()
    }
}
