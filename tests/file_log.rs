mod common;

use std::collections::HashSet;
use std::fmt;
use std::sync::Barrier;
use std::time::Duration;
use std::{env, fs, thread};

use applog::applog;
use common::{Run, run};

fn wait_for_reload() {
    thread::sleep(Duration::from_millis(1100));
}

fn file_names(run: &Run) -> Vec<String> {
    let name = |path: &std::path::PathBuf| path.file_name().unwrap().to_str().unwrap().to_owned();
    run.files().iter().map(name).collect()
}

#[test]
fn writes_spec_line() {
    let Some(run) = run("writes_spec_line", None, || {
        applog!(
            error,
            PAY,
            0012,
            "charge failed",
            P1("retry later"),
            P1(3),
            P2("order_id", 981),
            P2("items", vec!["A1", "B2"])
        );
    }) else {
        return;
    };
    let lines = run.lines();
    assert_eq!(lines.len(), 1);
    let (ts, rest) = lines[0].split_once(", ").unwrap();
    assert_eq!(
        rest,
        r#"ERROR, tag=PAY, id=0012, "charge failed", "retry later", 3, {"order_id":981}, {"items":["A1","B2"]}"#
    );
    let ts = ts.strip_prefix("ts=").unwrap();
    assert!(chrono::DateTime::parse_from_rfc3339(ts).is_ok());
    assert_eq!(ts.len(), "2026-12-17T14:03:22.123+07:00".len());
    assert!(!run.stderr.contains("Error"), "{}", run.stderr);
}

#[test]
fn duplicate_keys_mixed_order_and_json_tail() {
    let name = "duplicate_keys_mixed_order_and_json_tail";
    let Some(run) = run(name, None, || {
        applog!(
            info,
            PAY,
            0013,
            "compare",
            P2("order_id", 981),
            P1("x, y"),
            P2("order_id", 982)
        );
    }) else {
        return;
    };
    let lines = run.lines();
    let tail = lines[0].split_once("tag=PAY, id=0013, ").unwrap().1;
    assert_eq!(
        tail,
        r#""compare", {"order_id":981}, "x, y", {"order_id":982}"#
    );
    let json: Vec<serde_json::Value> = serde_json::from_str(&format!("[{tail}]")).unwrap();
    assert_eq!(json.len(), 4);
}

#[test]
fn no_params_and_multiline_message() {
    let Some(run) = run("no_params_and_multiline_message", None, || {
        applog!(info, T, 1, format!("a\n{}", 1));
        applog!(warn, T, 2, "b",);
    }) else {
        return;
    };
    let lines = run.lines();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].ends_with(r#", INFO, tag=T, id=1, "a\n1""#));
    assert!(lines[1].ends_with(r#", WARN, tag=T, id=2, "b""#));
}

#[test]
fn disabled_level_does_not_evaluate_arguments() {
    fn boom() -> i32 {
        panic!("evaluated")
    }
    let name = "disabled_level_does_not_evaluate_arguments";
    let Some(run) = run(name, None, || {
        applog!(debug, T, 1, boom(), P1(boom()), P2("k", boom()));
    }) else {
        return;
    };
    assert!(run.lines().is_empty());
}

#[test]
fn level_changes_while_running() {
    let name = "level_changes_while_running";
    let Some(run) = run(name, Some("level=info"), || {
        applog!(debug, T, 1, "x");
        fs::write("applog.conf", "level=debug").unwrap();
        wait_for_reload();
        applog!(debug, T, 2, "x");
        fs::write("applog.conf", "level=loud").unwrap();
        wait_for_reload();
        applog!(debug, T, 3, "x");
        fs::remove_file("applog.conf").unwrap();
        wait_for_reload();
        applog!(debug, T, 4, "x");
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-2", "T-3", "T-4"]);
    assert_eq!(run.stderr.matches("loud").count(), 1);
}

#[test]
fn concurrent_first_calls_keep_every_line() {
    let name = "concurrent_first_calls_keep_every_line";
    let Some(run) = run(name, None, || {
        let barrier = Barrier::new(8);
        thread::scope(|scope| {
            for t in 0..8 {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    for n in 0..500 {
                        applog!(info, T, 1, "x", P2("t", t), P2("n", n));
                    }
                });
            }
        });
    }) else {
        return;
    };
    let lines = run.lines();
    assert_eq!(lines.len(), 4000);
    assert!(
        lines
            .iter()
            .all(|l| l.starts_with("ts=") && l.matches(", tag=").count() == 1)
    );
    let tails: HashSet<_> = lines
        .iter()
        .map(|l| l.split_once("tag=T, id=1, ").unwrap().1)
        .collect();
    assert_eq!(tails.len(), 4000);
}

#[test]
fn works_from_tokio_tasks() {
    let Some(run) = run("works_from_tokio_tasks", None, || {
        let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
        runtime.block_on(async {
            let tasks: Vec<_> = (0..50)
                .map(|n| {
                    tokio::spawn(async move {
                        tokio::task::yield_now().await;
                        applog!(info, T, 1, "x", P2("n", n));
                        tokio::task::yield_now().await;
                    })
                })
                .collect();
            for task in tasks {
                task.await.unwrap();
            }
        });
    }) else {
        return;
    };
    assert_eq!(run.lines().len(), 50);
}

#[test]
fn display_that_logs_does_not_deadlock() {
    struct Noisy;
    impl fmt::Display for Noisy {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            applog!(info, T, 2, "inner");
            f.write_str("noisy")
        }
    }
    let Some(run) = run("display_that_logs_does_not_deadlock", None, || {
        applog!(info, T, 1, "outer", P1(Noisy));
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-2", "T-1"]);
}

#[test]
fn paths_stay_after_chdir() {
    let Some(run) = run("paths_stay_after_chdir", None, || {
        applog::init();
        fs::create_dir("other").unwrap();
        env::set_current_dir("other").unwrap();
        applog!(info, T, 1, "x");
        fs::write("../applog.conf", "level=debug").unwrap();
        wait_for_reload();
        applog!(debug, T, 2, "x");
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-1", "T-2"]);
    assert!(!run.dir.path().join("other/logs").exists());
}

#[test]
fn rotated_name_and_keep() {
    let Some(run) = run("rotated_name_and_keep", Some("keep=3"), || {
        fs::create_dir("logs").unwrap();
        for day in 1..=5 {
            fs::write(format!("logs/app.2020-01-0{day}.log"), "").unwrap();
        }
        applog!(info, T, 1, "x");
    }) else {
        return;
    };
    let names = file_names(&run);
    assert_eq!(names.len(), 3);
    let today = chrono::Local::now().format("%Y-%m-%d");
    assert!(names.contains(&format!("app.{today}.log")));
}

#[test]
fn hourly_name() {
    let Some(run) = run("hourly_name", Some("rotation=hourly"), || {
        applog!(info, T, 1, "x");
    }) else {
        return;
    };
    let hour = chrono::Local::now().format("%Y-%m-%d-%H");
    assert_eq!(file_names(&run), [format!("app.{hour}.log")]);
}

#[test]
fn unwritable_file_goes_to_stderr_then_recovers() {
    let name = "unwritable_file_goes_to_stderr_then_recovers";
    let Some(run) = run(name, None, || {
        fs::write("logs", "a file, not a directory").unwrap();
        applog!(info, T, 1, "x");
        applog!(info, T, 2, "x");
        fs::remove_file("logs").unwrap();
        wait_for_reload();
        applog!(info, T, 3, "y");
    }) else {
        return;
    };
    assert!(run.stderr.contains(r#"tag=T, id=1, "x""#));
    assert!(run.stderr.contains(r#"tag=T, id=2, "x""#));
    // Not one attempt to open the file per line.
    assert_eq!(run.stderr.matches("cannot write").count(), 1);
    assert_eq!(run.ids(), ["T-3"]);
}

#[test]
fn restart_keeps_the_lines_of_today() {
    let name = "restart_keeps_the_lines_of_today";
    let Some(run) = run(name, Some("keep=1"), || {
        let today = chrono::Local::now().format("%Y-%m-%d");
        fs::create_dir("logs").unwrap();
        fs::write("logs/app.2020-01-01.log", "").unwrap();
        fs::write(format!("logs/app.{today}.log"), "before restart\n").unwrap();
        applog!(info, T, 1, "x");
    }) else {
        return;
    };
    let lines = run.lines();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "before restart");
    assert_eq!(run.files().len(), 1);
}

#[test]
fn only_own_log_files_are_deleted() {
    let name = "only_own_log_files_are_deleted";
    let Some(run) = run(name, Some("file=logs/app\nkeep=1"), || {
        fs::create_dir("logs").unwrap();
        for file in [
            "app.toml",
            "app-other.2020-01-01",
            "app.2020-01-01.log",
            "app.2020-01-01",
        ] {
            fs::write(format!("logs/{file}"), "").unwrap();
        }
        applog!(info, T, 1, "x");
    }) else {
        return;
    };
    let today = chrono::Local::now().format("%Y-%m-%d");
    assert_eq!(
        file_names(&run),
        [
            "app-other.2020-01-01",
            "app.2020-01-01.log",
            &format!("app.{today}"),
            "app.toml"
        ]
    );
}

#[test]
fn switching_from_hourly_keeps_the_current_file() {
    let name = "switching_from_hourly_keeps_the_current_file";
    let Some(run) = run(name, Some("keep=3"), || {
        let today = chrono::Local::now().format("%Y-%m-%d");
        fs::create_dir("logs").unwrap();
        for hour in 0..5 {
            fs::write(format!("logs/app.{today}-0{hour}.log"), "").unwrap();
        }
        applog!(info, T, 1, "x");
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-1"]);
    assert_eq!(run.files().len(), 3);
}

#[test]
fn half_written_line_does_not_swallow_the_next() {
    let name = "half_written_line_does_not_swallow_the_next";
    let Some(run) = run(name, None, || {
        let today = chrono::Local::now().format("%Y-%m-%d");
        fs::create_dir("logs").unwrap();
        fs::write(format!("logs/app.{today}.log"), "ts=2026-12").unwrap();
        applog!(info, T, 1, "x");
    }) else {
        return;
    };
    let lines = run.lines();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "ts=2026-12");
}

#[test]
fn deleted_file_is_created_again() {
    let Some(run) = run("deleted_file_is_created_again", None, || {
        applog!(info, T, 1, "x");
        fs::remove_dir_all("logs").unwrap();
        wait_for_reload();
        applog!(info, T, 2, "x");
        applog!(info, T, 3, "x");
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-2", "T-3"]);
}

#[test]
fn replaced_file_is_noticed() {
    let Some(run) = run("replaced_file_is_noticed", None, || {
        applog!(info, T, 1, "x");
        let today = chrono::Local::now().format("%Y-%m-%d");
        let path = format!("logs/app.{today}.log");
        fs::rename(&path, "old.log").unwrap();
        fs::write(&path, "").unwrap();
        wait_for_reload();
        applog!(info, T, 2, "x");
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-2"]);
}

#[test]
fn lines_also_go_to_stderr_when_the_file_cannot_be_opened_again() {
    let name = "lines_also_go_to_stderr_when_the_file_cannot_be_opened_again";
    let Some(run) = run(name, None, || {
        applog!(info, T, 1, "x");
        let today = chrono::Local::now().format("%Y-%m-%d");
        let path = format!("logs/app.{today}.log");
        fs::rename(&path, "old.log").unwrap();
        fs::write(&path, "").unwrap();
        let writable = fs::metadata(&path).unwrap().permissions();
        let mut readonly = writable.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        wait_for_reload();
        applog!(info, T, 2, "x");
        wait_for_reload();
        applog!(info, T, 3, "x");
        fs::set_permissions(&path, writable).unwrap();
        wait_for_reload();
        applog!(info, T, 4, "x");
    }) else {
        return;
    };
    assert_eq!(run.stderr.matches("cannot open").count(), 1);
    assert!(run.stderr.contains("tag=T, id=2") && run.stderr.contains("tag=T, id=3"));
    assert!(!run.stderr.contains("tag=T, id=1") && !run.stderr.contains("tag=T, id=4"));
    assert_eq!(run.ids(), ["T-4"]);
}
