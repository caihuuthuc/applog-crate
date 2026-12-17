mod common;

use std::sync::atomic::{AtomicUsize, Ordering};

use applog::applog;
use common::run;
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

#[test]
fn library_events_use_target_and_lib_level() {
    let name = "library_events_use_target_and_lib_level";
    let Some(run) = run(name, Some("level=debug\nlib_level=warn"), || {
        applog::init();
        tracing::info!(target: "hyper::client", "hidden");
        tracing::warn!(target: "hyper::client", retries = 3, id = 7, "connection closed");
        tracing::error!(target: "db", code = "E 1");
        tracing::error!(target: "a b,c", ok = true, ratio = 0.5, list = ?[1, 2], "n = {}", 1);
        tracing::error!(target: "nan", ratio = f64::NAN);
    }) else {
        return;
    };
    let lines = run.lines();
    assert_eq!(lines.len(), 4);
    for (line, end) in lines.iter().zip([
        r#", WARN, target=hyper::client, "connection closed", {"retries":3}, {"id":7}"#,
        r#", ERROR, target=db, "", {"code":"E 1"}"#,
        r#", ERROR, target=a_b_c, "n = 1", {"ok":true}, {"ratio":0.5}, {"list":"[1, 2]"}"#,
        r#", ERROR, target=nan, "", {"ratio":"NaN"}"#,
    ]) {
        assert!(line.ends_with(end), "{line}");
    }
}

#[test]
fn layer_joins_app_subscriber_without_blocking_others() {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    struct Counter;
    impl<S: Subscriber> Layer<S> for Counter {
        fn on_event(&self, _: &Event<'_>, _: Context<'_, S>) {
            COUNT.fetch_add(1, Ordering::Relaxed);
        }
    }
    let name = "layer_joins_app_subscriber_without_blocking_others";
    let Some(run) = run(name, None, || {
        let subscriber = tracing_subscriber::registry()
            .with(applog::layer())
            .with(Counter);
        tracing::subscriber::set_global_default(subscriber).unwrap();
        tracing::debug!(target: "lib", "x");
        applog!(info, T, 1, "y");
        assert_eq!(COUNT.load(Ordering::Relaxed), 2);
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-1"]);
    assert!(!run.stderr.contains("applog:"), "{}", run.stderr);
}

#[test]
fn foreign_subscriber_without_layer_warns_once() {
    let name = "foreign_subscriber_without_layer_warns_once";
    let Some(run) = run(name, None, || {
        tracing::subscriber::set_global_default(tracing_subscriber::registry()).unwrap();
        for _ in 0..2 {
            applog!(info, T, 1, "x");
        }
    }) else {
        return;
    };
    assert_eq!(run.stderr.matches("add applog::layer()").count(), 1);
    assert!(run.lines().is_empty());
}

#[test]
fn thread_local_subscriber_without_layer_warns() {
    let name = "thread_local_subscriber_without_layer_warns";
    let Some(run) = run(name, None, || {
        let _guard = tracing::subscriber::set_default(tracing_subscriber::registry());
        applog!(info, T, 1, "x");
    }) else {
        return;
    };
    assert_eq!(run.stderr.matches("add applog::layer()").count(), 1);
}

#[test]
fn thread_outside_a_thread_local_layer_is_logged() {
    let name = "thread_outside_a_thread_local_layer_is_logged";
    let Some(run) = run(name, None, || {
        let subscriber = tracing_subscriber::registry().with(applog::layer());
        let _guard = tracing::subscriber::set_default(subscriber);
        applog!(info, T, 1, "x");
        std::thread::spawn(|| applog!(info, T, 2, "x"))
            .join()
            .unwrap();
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-1", "T-2"]);
    assert!(!run.stderr.contains("applog:"), "{}", run.stderr);
}

#[test]
fn foreign_event_with_the_applog_target_keeps_its_content() {
    let name = "foreign_event_with_the_applog_target_keeps_its_content";
    let Some(run) = run(name, None, || {
        applog::init();
        tracing::warn!(target: "applog", user = 5, "login failed");
        tracing::warn!(target: "applog", params = "p", id = "7", "has params");
    }) else {
        return;
    };
    let lines = run.lines();
    assert!(lines[0].ends_with(r#", WARN, target=applog, "login failed", {"user":5}"#));
    let end = r#", WARN, target=applog, "has params", {"params":"p"}, {"id":"7"}"#;
    assert!(lines[1].ends_with(end), "{}", lines[1]);
}

#[test]
fn unwanted_levels_are_rejected_by_tracing_itself() {
    use tracing::level_filters::LevelFilter;
    let name = "unwanted_levels_are_rejected_by_tracing_itself";
    let conf = Some("level=info\nlib_level=warn");
    run(name, conf, || {
        applog::init();
        assert_eq!(LevelFilter::current(), LevelFilter::INFO);
        std::fs::write("applog.conf", "level=info\nlib_level=debug").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        applog!(trace, T, 1, "x");
        assert_eq!(LevelFilter::current(), LevelFilter::DEBUG);
    });
}

#[test]
fn thread_local_layer_survives_a_level_change() {
    let name = "thread_local_layer_survives_a_level_change";
    let Some(run) = run(name, None, || {
        let subscriber = tracing_subscriber::registry().with(applog::layer());
        let _guard = tracing::subscriber::set_default(subscriber);
        // The same call sites before and after the change: tracing caches each of them.
        for n in 0..4 {
            tracing::error!(target: "lib", n, "x");
            applog!(error, T, 1, "x", P2("n", n));
            if n == 0 {
                std::fs::write("applog.conf", "level=debug").unwrap();
                std::thread::sleep(std::time::Duration::from_millis(1100));
            }
        }
    }) else {
        return;
    };
    assert_eq!(run.lines().len(), 8);
}

#[test]
fn init_warns_about_a_foreign_subscriber() {
    let name = "init_warns_about_a_foreign_subscriber";
    let Some(run) = run(name, None, || {
        tracing::subscriber::set_global_default(tracing_subscriber::registry()).unwrap();
        applog::init();
    }) else {
        return;
    };
    assert_eq!(run.stderr.matches("add applog::layer()").count(), 1);
}

#[test]
fn library_logs_come_back_after_off() {
    let name = "library_logs_come_back_after_off";
    let Some(run) = run(name, Some("level=off\nlib_level=off"), || {
        applog::init();
        tracing::error!(target: "lib", "hidden");
        std::fs::write("applog.conf", "lib_level=debug").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        tracing::error!(target: "lib", "a");
        tracing::debug!(target: "lib", "b");
    }) else {
        return;
    };
    assert_eq!(run.lines().len(), 2);
}

#[test]
fn thread_local_layer_without_init_survives_a_level_change() {
    let name = "thread_local_layer_without_init_survives_a_level_change";
    let Some(run) = run(name, None, || {
        let subscriber = tracing_subscriber::registry().with(applog::layer());
        let _guard = tracing::subscriber::set_default(subscriber);
        for n in 0..4 {
            tracing::error!(target: "lib", n, "x");
            if n == 0 {
                std::fs::write("applog.conf", "level=debug").unwrap();
                std::thread::sleep(std::time::Duration::from_millis(1100));
            }
        }
    }) else {
        return;
    };
    assert_eq!(run.lines().len(), 4);
}
