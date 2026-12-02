//! pyegui-core: what pyegui does without Python. The Python extension (`pyegui`) wraps these modules
//! in `#[pyfunction]` and `#[pyclass]`; the Rust applications (`finder-rs`) use them directly.

pub mod debuglog;
pub mod gherkin;
#[cfg(feature = "pdf")]
pub mod markdown_pdf;
#[cfg(feature = "pdf")]
pub mod pdf;
#[cfg(feature = "pdf")]
pub mod pdf_nav;
#[cfg(feature = "pdf")]
pub mod pdf_text;
pub mod watcher;
pub mod transfer;
pub mod clipboard;
pub mod native_dnd;
pub mod style;
pub mod window;
pub mod titlebar;
pub mod shell;
pub mod layout;
pub mod backdrop_image;
pub mod icons;
pub mod path;
pub mod columns;
pub mod meta;
pub mod table;
pub mod grid;
pub mod grid_style;
pub mod view_input;pub mod popup_style;
pub mod context_style;
pub mod date_range;
pub mod date_pick;
pub mod date_input;
pub mod human_date;
pub mod files;
pub mod terminal;
pub mod tags;
pub mod property_set;
pub mod frontmatter;
pub mod note_properties;
pub mod embed;
pub mod note_view;
pub mod base_expr;
pub mod base;
pub mod base_edit;
pub mod base_view;
pub mod base_config;
pub mod vues;
pub mod vues_query;
pub mod vues_table;
pub mod kanban;
pub mod vues_kanban;
pub mod calendar;
pub mod vues_calendar;
pub mod vues_group;
pub mod vues_view;
pub mod chips;
pub mod floating;
pub mod settings;
pub mod sheet;
pub mod dock_draw;
pub mod tabs;
pub mod tab_paint;
pub mod segmented;
pub mod section;
pub mod tag_tree;
pub mod markdown;
#[cfg(feature = "pdf")]
pub mod pdf_view;

/// The style tokens are globals: the tests that change them, in any module, take this lock
#[cfg(test)]
pub(crate) static TOKENS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
