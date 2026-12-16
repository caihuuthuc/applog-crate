use std::error::Error;
use std::fmt::Debug;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, Once, OnceLock, PoisonError};
use std::time::Instant;

use serde::Serialize;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_appender::rolling::{self, RollingFileAppender};
use tracing_subscriber::layer::{Context, Filter, Layer, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;

use crate::config::{Rotation, Settings, Watcher, warn};
use crate::format::{P2, quote};

/// Target of the events sent by `applog!`.
pub const TARGET: &str = "applog";

/// Set once a subscriber has taken in the layer.
static ATTACHED: AtomicBool = AtomicBool::new(false);

/// Starts logging to the file. Optional: the first `applog!` does it too.
///
/// Call it at the start of `main` to also get the log of libraries from the start.
/// Does nothing when the app has a subscriber that contains [`layer()`].
pub fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        if ATTACHED.load(Ordering::Relaxed) {
            return;
        }
        let subscriber = tracing_subscriber::registry().with(layer());
        if tracing::subscriber::set_global_default(subscriber).is_err() {
            warn("log is not written to file: add applog::layer() to your tracing subscriber");
        }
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
    FileLayer {
        file: Mutex::new(None),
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
    for warning in state.watcher.poll(state.start.elapsed()) {
        warn(&warning);
    }
    state.watcher.allows(is_app, level)
}

/// Used by `applog!` to skip its arguments. `tracing::enabled!` does not work for this:
/// with a per-layer filter it answers true even when that filter says no.
pub fn enabled(level: &Level) -> bool {
    allows(true, level)
}

/// Fixes a path to the current directory, so that a later change does not move the log.
fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

// Keeps the default `callsite_enabled` and `max_level_hint`: caching the answer
// would break changing the level while the app runs.
struct ReloadFilter;

impl<S> Filter<S> for ReloadFilter {
    fn enabled(&self, metadata: &Metadata<'_>, _: &Context<'_, S>) -> bool {
        allows(metadata.target() == TARGET, metadata.level())
    }
}

struct FileLayer {
    file: Mutex<Option<RollingFileAppender>>,
}

impl<S: Subscriber> Layer<S> for FileLayer {
    fn on_layer(&mut self, _: &mut S) {
        ATTACHED.store(true, Ordering::Relaxed);
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let metadata = event.metadata();
        let level = metadata.level();
        if metadata.target() == TARGET {
            let mut fields = AppFields::default();
            event.record(&mut fields);
            let AppFields {
                id,
                message,
                params,
            } = fields;
            let separator = if params.is_empty() { "" } else { ", " };
            self.write(&format!(
                "{level}, id={id}, {}{separator}{params}",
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
        let ts = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z");
        let line = format!("ts={ts}, {rest}\n");
        if let Err(error) = self.append(&mut file, line.as_bytes()) {
            // Opens the file again on the next line.
            *file = None;
            warn(&format!(
                "cannot write {}: {error}",
                state().settings.file.display()
            ));
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
    }

    fn append(
        &self,
        file: &mut Option<RollingFileAppender>,
        line: &[u8],
    ) -> Result<(), Box<dyn Error>> {
        let appender = match file {
            Some(appender) => appender,
            None => file.insert(open(&state().settings)?),
        };
        Ok(appender.write_all(line)?)
    }
}

// Not `RollingFileAppender::new`: it panics on errors.
fn open(settings: &Settings) -> Result<RollingFileAppender, rolling::InitError> {
    let file = &settings.file;
    let mut builder = RollingFileAppender::builder()
        .rotation(match settings.rotation {
            Rotation::Daily => rolling::Rotation::DAILY,
            Rotation::Hourly => rolling::Rotation::HOURLY,
        })
        .filename_prefix(file.file_stem().unwrap_or_default().to_string_lossy());
    if let Some(extension) = file.extension() {
        builder = builder.filename_suffix(extension.to_string_lossy());
    }
    if settings.keep > 0 {
        builder = builder.max_log_files(settings.keep);
    }
    builder.build(file.parent().unwrap_or(file))
}

/// The fields that `applog!` puts in its event.
#[derive(Default)]
struct AppFields {
    id: String,
    message: String,
    params: String,
}

impl Visit for AppFields {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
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
        self.push(field, value);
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
        self.record_str(field, &format!("{value:?}"));
    }
}
