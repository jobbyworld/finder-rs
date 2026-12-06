//! The links of a note, in the application: the database answers (`finder_store::notelinks`), the watcher of the
//! folder says when the disk changed, and the style sheet says how often the answers are forgotten.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use finder_files::watcher::{lock, Core};
pub use finder_store::notelinks::{create, create_target, SqlIndex};

use crate::sheets;

/// Runs `f` with the links of the note answered by the database. The answers are forgotten when the watcher says the
/// folder of the note changed (at most once in `note_refresh` seconds), so a note indexed meanwhile is found
pub fn with_index<R>(path: &Path, core: &Arc<Mutex<Core>>, dark: bool, f: impl FnOnce(&SqlIndex) -> R) -> R {
    let root = finder_store::notelinks::root(path);
    let version = lock(core).generation_of(&root);
    let refresh = Duration::from_secs_f32(sheets::try_number("note_refresh", dark).unwrap_or(finder_store::notelinks::REFRESH));
    if finder_store::notelinks::sync(&root, version, refresh) {
        lock(core).watch_path(&root);
    }
    finder_store::notelinks::with_index(f)
}

/// Records the folder of the note in the database again and forgets the answers (a note was created)
pub fn refresh(path: &Path, _core: &Arc<Mutex<Core>>) {
    finder_store::notelinks::forget(path);
}
