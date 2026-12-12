//! The SQLite store of the Finder, `tags.db`: the tags and their tree, the favorites, the index of the files, the
//! metadata of the PDF files and the meta properties (see `docs/finder-database.md`). Nothing here draws: the code uses no egui (the models of the properties and of the `.vues` come from `finder-notes`, which does link egui).
//!
//! - [`tagstore`]: the connection, the tags, the favorites, the index of the files and of the PDF files;
//! - [`metastore`]: the definitions and the values of the meta properties;
//! - [`guarded_write`]: read a file twice and write it atomically, only if it did not move meanwhile;
//! - [`indexignore`]: the rules of what the index leaves out, kept in the base;
//! - [`ops`]: the tags and the properties read and changed by name, in checked batches (`finder-ctl`, its MCP server);
//! - [`indexops`]: the index of a folder, its indexation and its rules read and changed by name (`finder-ctl`);
//! - [`indexquery`]: the criteria of the Index pane and the SQL query they make;
//! - [`notelinks`]: the links `[[...]]` of a note answered by the table `files`, and the creation of a missing note;
//! - [`vuesquery`]: the rows of a `.vues` view, from its query;
//! - [`orphans`]: the tags and values of a file moved or renamed outside the app follow it; the paths gone are noted;
//! - [`fmimport`]: the front matter of the markdown notes read into the meta properties by the indexation;
//! - [`text`]: `fold`, lower case without accents.

pub mod fmimport;
pub mod guarded_write;
pub mod indexignore;
pub mod indexops;
pub mod indexquery;
pub mod metastore;
pub mod notelinks;
pub mod ops;
pub mod orphans;
pub mod tagstore;
pub mod text;
pub mod vuesquery;
