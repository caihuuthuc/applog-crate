//! One-line file logging with a fixed tag and id per call site. See `README.md`.

mod check;
mod config;
mod file;
mod format;
mod layer;

pub use check::assert_unique_ids;
pub use layer::{init, layer};

/// Used by the `applog!` macro. Not a public API.
#[doc(hidden)]
pub mod __private {
    pub use crate::format::{P1, P2, text, valid_number, valid_tag};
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

/// Writes one line to the log file: `applog!(level, TAG, id, message, P1/P2, ...)`.
///
/// - `level`: `trace`, `debug`, `info`, `warn` or `error`.
/// - `TAG`: the area of the code, without quotes: a capital letter, then capital letters,
///   digits and `_`.
/// - `id`: a number greater than 0, written with digits only. The pair of tag and number is
///   unique per call site.
/// - `P1(value)`: one value that implements `Display`.
/// - `P2(key, value)`: a value that implements `serde::Serialize`, written as `{"key":value}`.
///
/// Nothing after `id` is evaluated when the level is off.
///
/// ```no_run
/// use applog::applog;
///
/// applog!(info, APP, 1, "started");
/// applog!(error, PAY, 12, "charge failed",
///     P1("retry later"), P1(3),
///     P2("order_id", 981), P2("items", vec!["A1", "B2"]));
/// ```
///
/// An unknown level, a tag that breaks the rule above, or an id that is not a plain
/// number greater than 0 does not compile:
///
/// ```compile_fail
/// applog::applog!(off, APP, 1, "m");
/// ```
/// ```compile_fail
/// applog::applog!(info, app, 1, "m");
/// ```
/// ```compile_fail
/// applog::applog!(info, r#APP, 1, "m");
/// ```
/// ```compile_fail
/// applog::applog!(info, APP, "1", "m");
/// ```
/// ```compile_fail
/// applog::applog!(info, APP, 0x1F, "m");
/// ```
/// ```compile_fail
/// applog::applog!(info, APP, 0, "m");
/// ```
///
/// The form of version 0.1, with the id as a string, names the new form in its error:
///
/// ```compile_fail
/// applog::applog!(info, "PAY-12", "m");
/// ```
#[macro_export]
macro_rules! applog {
    ($level:ident, $tag:ident, $id:literal, $msg:expr
        $(, $param:ident ( $($arg:expr),+ $(,)? ) )* $(,)?) => {{
        const _: () = ::core::assert!(
            $crate::__private::valid_tag(::core::stringify!($tag)),
            "log tag must be a capital letter, then capital letters, digits and '_'"
        );
        const _: () = ::core::assert!(
            $crate::__private::valid_number(::core::stringify!($id)),
            "log id must be a number greater than 0, written with digits only"
        );
        $crate::init();
        if $crate::__private::enabled(&$crate::__private::level::$level) {
            // Rendered before the event: tracing can drop events made inside an event.
            let message = $crate::__private::text(&$msg);
            let params: &[::std::string::String] =
                &[$($crate::__private::$param($($arg),+)),*];
            let params = params.join(", ");
            $crate::__private::tracing::event!(
                target: $crate::__private::TARGET,
                $crate::__private::level::$level,
                tag = ::core::stringify!($tag),
                id = ::core::stringify!($id),
                params = params.as_str(),
                message = message.as_str()
            );
        }
    }};
    ($level:ident, $id:literal $($rest:tt)*) => {
        ::core::compile_error!(
            "applog 0.2 takes a tag and a number instead of a string id: applog!(info, PAY, 12, \"message\")"
        )
    };
}
