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
    }) else {
        return;
    };
    let lines = run.lines();
    assert_eq!(lines.len(), 3);
    for (line, end) in lines.iter().zip([
        r#", WARN, target=hyper::client, "connection closed", {"retries":3}, {"id":7}"#,
        r#", ERROR, target=db, "", {"code":"E 1"}"#,
        r#", ERROR, target=a_b_c, "n = 1", {"ok":true}, {"ratio":0.5}, {"list":"[1, 2]"}"#,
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
        applog!(info, "T-1", "y");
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
            applog!(info, "T-1", "x");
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
        applog!(info, "T-1", "x");
    }) else {
        return;
    };
    assert_eq!(run.stderr.matches("add applog::layer()").count(), 1);
}

#[test]
fn thread_outside_a_thread_local_layer_warns() {
    let name = "thread_outside_a_thread_local_layer_warns";
    let Some(run) = run(name, None, || {
        let subscriber = tracing_subscriber::registry().with(applog::layer());
        let _guard = tracing::subscriber::set_default(subscriber);
        applog!(info, "T-1", "x");
        std::thread::spawn(|| applog!(info, "T-2", "x"))
            .join()
            .unwrap();
    }) else {
        return;
    };
    assert_eq!(run.ids(), ["T-1"]);
    assert_eq!(run.stderr.matches("add applog::layer()").count(), 1);
}
