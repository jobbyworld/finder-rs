//! pyegui-core: what pyegui does without Python. The Python extension (`pyegui`) wraps these modules
//! in `#[pyfunction]` and `#[pyclass]`; the Rust applications (`finder-rs`) use them directly.
//!
//! Each module lives in a crate of `crates/` (style, widgets, files, shell, pdf, terminal, text, notes) and is
//! re-exported here under its old path.

pub use pyegui_style::context_style;
pub use pyegui_style::debuglog;
pub use pyegui_style::grid_style;
pub use pyegui_style::links;
pub use pyegui_style::popup_style;
pub use pyegui_style::settings;
pub use pyegui_style::style;
pub use pyegui_widgets::calendar;
pub use pyegui_widgets::chips;
pub use pyegui_widgets::clipboard;
pub use pyegui_widgets::columns;
pub use pyegui_widgets::date_input;
pub use pyegui_widgets::date_pick;
pub use pyegui_widgets::date_range;
pub use pyegui_widgets::dock_draw;
pub use pyegui_widgets::floating;
pub use pyegui_widgets::grid;
pub use pyegui_widgets::human_date;
pub use pyegui_widgets::icons;
pub use pyegui_widgets::kanban;
pub use pyegui_widgets::section;
pub use pyegui_widgets::segmented;
pub use pyegui_widgets::tab_paint;
pub use pyegui_widgets::table;
pub use pyegui_widgets::tabs;
pub use pyegui_widgets::view_input;
pub use pyegui_files::files;
pub use pyegui_files::path;
pub use pyegui_files::transfer;
pub use pyegui_files::watcher;
pub use pyegui_shell::backdrop_image;
pub use pyegui_shell::layout;
pub use pyegui_shell::native_dnd;
pub use pyegui_shell::sheet;
pub use pyegui_shell::shell;
pub use pyegui_shell::titlebar;
pub use pyegui_shell::window;
#[cfg(feature = "pdf")]
pub use pyegui_pdf::pdf;
#[cfg(feature = "pdf")]
pub use pyegui_pdf::pdf_nav;
#[cfg(feature = "pdf")]
pub use pyegui_pdf::pdf_text;
#[cfg(feature = "pdf")]
pub use pyegui_pdf::pdf_view;
#[cfg(feature = "terminal")]
pub use pyegui_terminal::terminal;
pub use pyegui_text::gherkin;
pub use pyegui_text::markdown;
#[cfg(feature = "pdf")]
pub use pyegui_text::markdown_pdf;
pub use pyegui_notes::base;
pub use pyegui_notes::base_config;
pub use pyegui_notes::base_edit;
pub use pyegui_notes::base_expr;
pub use pyegui_notes::toolbar_texts;
pub use pyegui_notes::embed;
pub use pyegui_notes::frontmatter;
pub use pyegui_notes::meta;
pub use pyegui_notes::note_properties;
pub use pyegui_notes::note_view;
pub use pyegui_notes::property_set;
pub use pyegui_notes::tag_tree;
pub use pyegui_notes::tags;
pub use pyegui_notes::vues;
pub use pyegui_notes::vues_calendar;
pub use pyegui_notes::vues_group;
pub use pyegui_notes::vues_kanban;
pub use pyegui_notes::vues_query;
pub use pyegui_notes::vues_table;
pub use pyegui_notes::vues_view;

pub use pyegui_style::dlog;

/// The style tokens are globals: the tests that change them take this lock
#[doc(hidden)]
pub use pyegui_style::TOKENS_TEST_LOCK;
