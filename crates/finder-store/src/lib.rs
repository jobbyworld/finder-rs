//! The SQLite store of the Finder, `tags.db`: the tags and their tree, the favorites, the index of the files, the
//! metadata of the PDF files and the meta properties (see `docs/finder-database.md`). Nothing here depends on egui.
//!
//! - [`tagstore`]: the connection, the tags, the favorites, the index of the files and of the PDF files;
//! - [`metastore`]: the definitions and the values of the meta properties;
//! - [`indexignore`]: the rules of what the index leaves out.

pub mod indexignore;
pub mod metastore;
pub mod tagstore;
