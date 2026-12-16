//! One-line file logging with a fixed id per call site. See `README.md`.

mod check;
mod config;
mod format;
mod layer;

pub use check::assert_unique_ids;
pub use layer::{init, layer};

/// Used by the `applog!` macro. Not a public API.
#[doc(hidden)]
pub mod __private {
    pub use crate::format::{P1, P2, quote, valid_id};
    pub use crate::layer::{TARGET, enabled};
    pub use tracing;

    #[allow(non_upper_case_globals)]
    pub mod level {
        use tracing::Level;

        pub const trace: Level = Level::TRACE;
        pub const debug: Level = Level::DEBUG;
        pub const info: Level = Level::INFO;
        pub const warn: Level = Level::WARN;
        pub const error: Level = Level::ERROR;
    }
}

/// Writes one line to the log file: `applog!(level, id, message, P1/P2, ...)`.
///
/// - `level`: `trace`, `debug`, `info`, `warn` or `error`.
/// - `id`: a string literal, unique per call site.
/// - `P1(value)`: one value that implements `Display`.
/// - `P2(key, value)`: a value that implements `serde::Serialize`, written as `{"key":value}`.
///
/// Nothing after `id` is evaluated when the level is off.
///
/// ```no_run
/// use applog::applog;
///
/// applog!(info, "APP-0001", "started");
/// applog!(error, "PAY-0012", "charge failed",
///     P1("retry later"), P1(3),
///     P2("order_id", 981), P2("items", vec!["A1", "B2"]));
/// ```
///
/// An unknown level, an id that is not a string, or an id with characters other than
/// ASCII letters, digits, `-`, `_` and `.` does not compile:
///
/// ```compile_fail
/// applog::applog!(off, "X-1", "m");
/// ```
/// ```compile_fail
/// applog::applog!(info, 12, "m");
/// ```
/// ```compile_fail
/// applog::applog!(info, "a b", "m");
/// ```
#[macro_export]
macro_rules! applog {
    ($level:ident, $id:literal, $msg:expr
        $(, $param:ident ( $($arg:expr),+ $(,)? ) )* $(,)?) => {{
        const _: () = ::core::assert!(
            $crate::__private::valid_id($id),
            "log id may only contain ASCII letters, digits, '-', '_' and '.'"
        );
        $crate::init();
        if $crate::__private::enabled(&$crate::__private::level::$level) {
            // Rendered before the event: tracing can drop events made inside an event.
            let message = ::std::string::ToString::to_string(&$msg);
            let params: &[::std::string::String] =
                &[$($crate::__private::$param($($arg),+)),*];
            let params = params.join(", ");
            $crate::__private::tracing::event!(
                target: $crate::__private::TARGET,
                $crate::__private::level::$level,
                id = $id,
                params = params.as_str(),
                message = message.as_str()
            );
        }
    }};
}
