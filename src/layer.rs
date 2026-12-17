use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::{Mutex, Once, OnceLock, PoisonError};
use std::time::Instant;

use serde::Serialize;
use tracing::field::{Field, Visit};
use tracing::level_filters::{LevelFilter, STATIC_MAX_LEVEL};
use tracing::{Dispatch, Event, Level, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Filter, Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;

use crate::config::{Settings, Watcher, warn};
use crate::file::LogFile;
use crate::format::{P2, quote, text};

/// Target of the events sent by `applog!`.
pub const TARGET: &str = "applog";

/// Starts logging to the file. Optional: the first `applog!` does it too.
///
/// Call it at the start of `main` to also get the log of libraries from the start.
/// Does nothing when the app has already installed a global subscriber.
pub fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let subscriber = tracing_subscriber::registry().with(layer());
        // An error means that the app has its own.
        if tracing::subscriber::set_global_default(subscriber).is_err() {
            warn_if_no_layer();
        }
    });
}

/// Warns once when the subscriber of this thread does not have the layer.
fn warn_if_no_layer() {
    static WARNED: Once = Once::new();
    if tracing::dispatcher::get_default(|dispatch| dispatch.is::<FileLayer>()) {
        return;
    }
    WARNED.call_once(|| {
        warn(
            "log is not written to file: add applog::layer() to your tracing subscriber \
             and install it as the global default",
        );
    });
}

/// The layer that writes the log file, for an app with a tracing subscriber of its own.
///
/// Install that subscriber before the first `applog!`. Its other layers are not filtered
/// by the levels in `applog.conf`.
pub fn layer<S>() -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a> + 'static,
{
    state();
    // With a single subscriber, tracing looks for it on the current thread when it rebuilds its
    // cache. Inside an event it finds none there, and turns all logs off. So register another,
    // which wants no logs.
    static SECOND: OnceLock<Dispatch> = OnceLock::new();
    SECOND.get_or_init(|| Dispatch::new(tracing_subscriber::registry().with(LevelFilter::OFF)));
    FileLayer {
        file: Mutex::new(LogFile::default()),
    }
    .with_filter(ReloadFilter)
}

/// The content of `applog.conf`, read once per process and shared by the macro and the layer.
struct State {
    settings: Settings,
    watcher: Watcher,
    start: Instant,
}

fn state() -> &'static State {
    static STATE: OnceLock<State> = OnceLock::new();
    STATE.get_or_init(|| {
        let (watcher, mut settings, warnings) = Watcher::new(absolute("applog.conf".into()));
        for warning in &warnings {
            warn(warning);
        }
        settings.file = absolute(settings.file);
        State {
            settings,
            watcher,
            start: Instant::now(),
        }
    })
}

/// Whether a line of this level is wanted, after re-reading `applog.conf` when it is time.
fn allows(is_app: bool, level: &Level) -> bool {
    let state = state();
    let before = state.watcher.max_level();
    for warning in state.watcher.poll(state.start.elapsed()) {
        warn(&warning);
    }
    if state.watcher.max_level() != before {
        // Makes tracing ask for `max_level_hint` again.
        tracing::callsite::rebuild_interest_cache();
    }
    state.watcher.allows(is_app, level)
}

/// Used by `applog!` to skip its arguments. `tracing::enabled!` does not work for this:
/// with a per-layer filter it answers true even when that filter says no.
pub fn enabled(level: &Level) -> bool {
    if !allows(true, level) {
        return false;
    }
    if *level > STATIC_MAX_LEVEL {
        static WARNED: Once = Once::new();
        WARNED.call_once(|| {
            warn(&format!(
                "{level} lines are not written: a max_level feature of the tracing crate \
                 limits this build to {STATIC_MAX_LEVEL}"
            ));
        });
        return false;
    }
    // This thread may use another subscriber than the one that has the layer.
    warn_if_no_layer();
    true
}

/// Fixes a path to the current directory, so that a later change does not move the log.
fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

/// Whether the event comes from `applog!`, not from other code that uses the same target.
fn is_app(metadata: &Metadata<'_>) -> bool {
    let fields = metadata.fields();
    metadata.target() == TARGET
        && ["tag", "id", "params"]
            .iter()
            .all(|f| fields.field(f).is_some())
}

// Keeps the default `callsite_enabled`: a cached answer would skip reading `applog.conf`.
struct ReloadFilter;

impl<S> Filter<S> for ReloadFilter {
    fn enabled(&self, metadata: &Metadata<'_>, _: &Context<'_, S>) -> bool {
        allows(is_app(metadata), metadata.level())
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        // Errors always reach `enabled`, or nothing would re-read `applog.conf` after `off`.
        Some(state().watcher.max_level().max(LevelFilter::ERROR))
    }
}

struct FileLayer {
    file: Mutex<LogFile>,
}

impl<S: Subscriber> Layer<S> for FileLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let metadata = event.metadata();
        let level = metadata.level();
        if is_app(metadata) {
            let mut fields = AppFields::default();
            event.record(&mut fields);
            let AppFields {
                tag,
                id,
                message,
                params,
            } = fields;
            let separator = if params.is_empty() { "" } else { ", " };
            self.write(&format!(
                "{level}, tag={tag}, id={id}, {}{separator}{params}",
                quote(&message)
            ));
        } else {
            let mut fields = LibFields::default();
            event.record(&mut fields);
            let target = metadata.target().replace(
                |c: char| c.is_whitespace() || c.is_control() || c == ',',
                "_",
            );
            self.write(&format!(
                "{level}, target={target}, {}{}",
                quote(&fields.message),
                fields.params
            ));
        }
    }
}

impl FileLayer {
    fn write(&self, rest: &str) {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.write(&state().settings, rest);
    }
}

/// The fields that `applog!` puts in its event.
#[derive(Default)]
struct AppFields {
    tag: String,
    id: String,
    message: String,
    params: String,
}

impl Visit for AppFields {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "tag" => self.tag = value.into(),
            "id" => self.id = value.into(),
            "message" => self.message = value.into(),
            "params" => self.params = value.into(),
            _ => {}
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn Debug) {}
}

/// The fields of an event from a library.
#[derive(Default)]
struct LibFields {
    message: String,
    /// Every field as `, {"name":value}`.
    params: String,
}

impl LibFields {
    fn push(&mut self, field: &Field, value: impl Serialize) {
        self.params.push_str(", ");
        self.params.push_str(&P2(field.name(), value));
    }
}

impl Visit for LibFields {
    fn record_f64(&mut self, field: &Field, value: f64) {
        if value.is_finite() {
            self.push(field, value);
        } else {
            // JSON has no NaN or infinity. serde_json would write null.
            self.push(field, value.to_string());
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.push(field, value);
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.push(field, value);
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        self.push(field, value);
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.push(field, value);
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.push(field, value);
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.into();
        } else {
            self.push(field, value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        self.record_str(field, &text(format_args!("{value:?}")));
    }
}
