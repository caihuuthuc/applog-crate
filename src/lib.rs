mod config;
mod format;

/// Used by the `applog!` macro. Not a public API.
#[doc(hidden)]
pub mod __private {
    pub use crate::format::{P1, P2, quote, valid_id};
}
