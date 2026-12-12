//! Style tokens and the global look of the widgets (themes, popups, grids), with the debug log.

extern crate self as finder_style;

pub mod context_style;
pub mod contrast;
pub mod debuglog;
pub mod grid_style;
pub mod links;
pub mod popup_style;
pub mod scale;
pub mod settings;
pub mod style;

/// The style tokens are globals: the tests that change them, in any module, take this lock
#[doc(hidden)]
pub static TOKENS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
