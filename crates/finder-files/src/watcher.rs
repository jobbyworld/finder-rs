//! FileWatcher: the folders a file view shows are listed once and watched by the system
//! (FSEvents on macOS, ReadDirectoryChangesW on Windows, inotify on Linux). A change made by any
//! program invalidates the listing and asks egui for a new frame, so the views follow it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use finder_widgets::columns::natural_cmp;
use egui;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// A file or folder of a listing
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
}

/// What the thread of the system watcher writes: the paths that changed and when
#[derive(Default)]
pub struct Changes {
    /// increases at each change
    pub generation: u64,
    /// canonical path -> generation of its last change (a change of a child counts for its folder)
    pub changed: HashMap<PathBuf, u64>,
    /// everything changed at this generation (the system lost events)
    pub all_changed_at: u64,
    /// watched paths that were removed or renamed: their watch must be set again
    pub removed: HashSet<PathBuf>,
    /// to ask for a new frame when something changed
    pub ctx: Option<egui::Context>,
    /// the last events of the system, for FileWatcher.take_events
    pub log: VecDeque<Logged>,
}

/// An event of the system as it came, kept for debugging
pub struct Logged {
    pub time: SystemTime,
    pub kind: String,
    pub paths: Vec<PathBuf>,
}

/// The events kept until take_events reads them
const LOG_SIZE: usize = 1000;

impl Changes {
    pub fn generation_of(&self, path: &Path) -> u64 {
        self.changed.get(path).copied().unwrap_or(0).max(self.all_changed_at)
    }

    fn record(&mut self, event: notify::Result<notify::Event>) {
        self.generation += 1;
        let generation = self.generation;
        let event = match event {
            Ok(event) => event,
            Err(err) => {
                self.keep(format!("Error({err})"), err.paths.clone());
                self.all_changed_at = generation;
                return self.repaint();
            }
        };
        self.keep(
            if event.need_rescan() {
                format!("{:?} (rescan)", event.kind)
            } else {
                format!("{:?}", event.kind)
            },
            event.paths.clone(),
        );
        if event.need_rescan() {
            self.all_changed_at = generation;
        }
        if matches!(event.kind, EventKind::Access(_)) {
            return; // reading a file changes nothing, and the views read
        }
        let gone = matches!(
            event.kind,
            EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_))
        );
        for path in event.paths {
            if let Some(parent) = path.parent() {
                self.changed.insert(parent.to_path_buf(), generation);
            }
            if gone {
                self.removed.insert(path.clone());
            }
            self.changed.insert(path, generation);
        }
        if self.changed.len() > 20_000 {
            // never grows without end: everything is read again once
            self.changed.clear();
            self.all_changed_at = generation;
        }
        self.repaint();
    }

    fn keep(&mut self, kind: String, paths: Vec<PathBuf>) {
        // the same event twice at once: a folder watched with its tree and its sub-folder shown by a view
        if let Some(last) = self.log.back() {
            let close = SystemTime::now().duration_since(last.time).is_ok_and(|d| d < Duration::from_millis(50));
            if close && last.kind == kind && last.paths == paths {
                return;
            }
        }
        if self.log.len() == LOG_SIZE {
            self.log.pop_front();
        }
        self.log.push_back(Logged {
            time: SystemTime::now(),
            kind,
            paths,
        });
    }

    fn repaint(&self) {
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }
}

pub struct Listing {
    pub generation: u64,
    pub entries: Arc<Vec<Entry>>,
}

pub struct Watched {
    pub last_used: Instant,
    /// pinned by the person (the Activités pane): kept until unpinned
    pub pinned: bool,
    /// the holders of the app (an [`AppWatch`]: the file of a viewer) that need it
    pub app_refs: u32,
    /// kept by the app until `unwatch_path` (the folder of the links of the notes)
    pub app_kept: bool,
    /// its sub-folders are watched too (a pin with the option): the system watches the whole tree
    pub recursive: bool,
    /// the system accepted the watch
    pub ok: bool,
}

impl Watched {
    /// What keeps the path watched (the views keep it by listing it at each frame)
    pub fn origin(&self) -> Origin {
        if self.pinned {
            Origin::Pinned
        } else if self.app_refs > 0 || self.app_kept {
            Origin::App
        } else {
            Origin::View
        }
    }

    /// Forgotten by `cleanup` once unused
    fn held(&self) -> bool {
        self.pinned || self.app_refs > 0 || self.app_kept
    }
}

/// Why a path is watched
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// pinned by the person
    Pinned,
    /// needed by the app (the file of a viewer, the folder of the notes)
    App,
    /// shown by a view (forgotten some seconds after no view shows it)
    View,
}

/// The state shared by a FileWatcher and the views that use it
pub struct Core {
    pub changes: Arc<Mutex<Changes>>,
    pub watcher: Option<RecommendedWatcher>,
    pub error: Option<String>,
    pub watched: HashMap<PathBuf, Watched>,
    /// listings by the path the views asked for
    pub cache: HashMap<PathBuf, Listing>,
    /// path asked for -> canonical path, the form the system gives in its events
    pub canonical: HashMap<PathBuf, PathBuf>,
    /// FileWatcher.changed: the generation of a path the last time it was asked
    pub seen: HashMap<PathBuf, u64>,
    pub last_cleanup: Instant,
}

/// An event of the system, as `Core::take_events` gives it
pub struct Event {
    /// seconds since the epoch
    pub time: f64,
    /// the kind of notify, e.g. "Create(File)", "Modify(Name(From))", "Remove(Any)"
    pub kind: String,
    pub paths: Vec<PathBuf>,
}

/// A folder unused for this long is no longer watched
const UNUSED: Duration = Duration::from_secs(10);

impl Core {
    pub fn new() -> Self {
        let changes = Arc::new(Mutex::new(Changes::default()));
        let sink = changes.clone();
        let (watcher, error) = match notify::recommended_watcher(move |event| {
            if let Ok(mut changes) = sink.lock() {
                changes.record(event);
            }
        }) {
            Ok(watcher) => (Some(watcher), None),
            Err(err) => (None, Some(err.to_string())),
        };
        Core {
            changes,
            watcher,
            error,
            watched: HashMap::new(),
            cache: HashMap::new(),
            canonical: HashMap::new(),
            seen: HashMap::new(),
            last_cleanup: Instant::now(),
        }
    }

    pub fn changes(&self) -> MutexGuard<'_, Changes> {
        self.changes.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn canonical(&mut self, path: &Path) -> PathBuf {
        if let Some(found) = self.canonical.get(path) {
            return found.clone();
        }
        match fs::canonicalize(path) {
            Ok(found) => {
                self.canonical.insert(path.to_path_buf(), found.clone());
                found
            }
            Err(_) => path.to_path_buf(), // does not exist (yet): not remembered
        }
    }

    /// Watches the path if it is not, and marks it as used now (a view lists it)
    pub fn watch(&mut self, path: &Path) -> PathBuf {
        self.watch_with(path, |_| {})
    }

    /// Watches the path, marks it as used now and lets `hold` say what keeps it
    fn watch_with(&mut self, path: &Path, hold: impl FnOnce(&mut Watched)) -> PathBuf {
        let canonical = self.canonical(path);
        let rewatch = self.changes().removed.remove(&canonical);
        let now = Instant::now();
        let watched = self.watched.entry(canonical.clone()).or_insert(Watched {
            last_used: now,
            pinned: false,
            app_refs: 0,
            app_kept: false,
            recursive: false,
            ok: false,
        });
        watched.last_used = now;
        hold(watched);
        if rewatch || !watched.ok {
            if let Some(watcher) = &mut self.watcher {
                if rewatch {
                    let _ = watcher.unwatch(&canonical);
                    self.canonical.remove(path); // it may have been replaced by a link
                }
                // a folder that does not exist yet is tried again at the next frame
                let mode = if watched.recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
                watched.ok = canonical.exists() && watcher.watch(&canonical, mode).is_ok();
            }
        }
        canonical
    }

    pub fn unwatch(&mut self, canonical: &Path) {
        if let Some(watched) = self.watched.remove(canonical) {
            if watched.ok {
                if let Some(watcher) = &mut self.watcher {
                    let _ = watcher.unwatch(canonical);
                }
            }
        }
    }

    pub fn set_ctx(&mut self, ctx: &egui::Context) {
        let mut changes = self.changes();
        if changes.ctx.is_none() {
            changes.ctx = Some(ctx.clone());
        }
    }

    /// The entries of a folder, read again only when it changed, in no particular order
    pub fn list(&mut self, ctx: Option<&egui::Context>, dir: &Path) -> Arc<Vec<Entry>> {
        if let Some(ctx) = ctx {
            self.set_ctx(ctx);
        }
        let canonical = self.watch(dir);
        let (generation, now) = {
            let changes = self.changes();
            (changes.generation_of(&canonical), changes.generation)
        };
        if let Some(listing) = self.cache.get(dir) {
            if listing.generation >= generation {
                let entries = listing.entries.clone();
                self.cleanup();
                return entries;
            }
        }
        // the generation is taken before reading: a change during the read is seen next frame
        let entries = Arc::new(read_dir(dir));
        self.cache.insert(
            dir.to_path_buf(),
            Listing {
                generation: now,
                entries: entries.clone(),
            },
        );
        self.cleanup();
        entries
    }

    /// Forgets the folders no view has listed for a while
    pub fn cleanup(&mut self) {
        if self.last_cleanup.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_cleanup = Instant::now();
        let old: Vec<PathBuf> = self
            .watched
            .iter()
            .filter(|(_, w)| !w.held() && w.last_used.elapsed() > UNUSED)
            .map(|(path, _)| path.clone())
            .collect();
        for path in &old {
            self.unwatch(path);
        }
        let watched = &self.watched;
        let canonical = &self.canonical;
        self.cache.retain(|dir, _| {
            canonical
                .get(dir)
                .is_some_and(|c| watched.contains_key(c))
        });
    }

    pub fn generation_of(&mut self, path: &Path) -> u64 {
        let canonical = self.canonical(path);
        self.changes().generation_of(&canonical)
    }

    /// Watches a file or a folder for the app until `unwatch_path`, even when no view shows it
    pub fn watch_path(&mut self, path: &Path) {
        self.watch_with(&expand(path), |w| w.app_kept = true);
    }

    /// Stops watching for the app a path given to `watch_path` (a pin or a view still keep it)
    pub fn unwatch_path(&mut self, path: &Path) {
        let canonical = self.canonical(&expand(path));
        if let Some(w) = self.watched.get_mut(&canonical) {
            w.app_kept = false;
            w.last_used = Instant::now();
        }
    }

    /// One more holder of the app needs the path watched (see [`AppWatch`]); returns its canonical form
    pub fn retain_app(&mut self, path: &Path) -> PathBuf {
        self.watch_with(&expand(path), |w| w.app_refs += 1)
    }

    /// A holder given by `retain_app` no longer needs the path: forgotten some seconds later when nothing else keeps it
    pub fn release_app(&mut self, canonical: &Path) {
        if let Some(w) = self.watched.get_mut(canonical) {
            w.app_refs = w.app_refs.saturating_sub(1);
            w.last_used = Instant::now();
        }
    }

    /// Pins a path for the person: watched until unpinned, even when no view shows it. Call it only for a path
    /// known to be there (a network drive that is gone would block the frame); returns its canonical form
    pub fn pin_path(&mut self, path: &Path, recursive: bool) -> PathBuf {
        let canonical = self.watch_with(&expand(path), |w| w.pinned = true);
        self.set_recursive(&canonical, recursive);
        canonical
    }

    /// Watches the sub-folders of a watched path too, or no longer: the system watch is set again in the new mode
    pub fn set_recursive(&mut self, canonical: &Path, recursive: bool) {
        let Some(w) = self.watched.get_mut(canonical) else { return };
        if w.recursive == recursive {
            return;
        }
        w.recursive = recursive;
        if w.ok {
            if let Some(watcher) = &mut self.watcher {
                let _ = watcher.unwatch(canonical);
                let mode = if recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive };
                w.ok = watcher.watch(canonical, mode).is_ok();
            }
        }
    }

    /// True once after each change of the path (the file itself, or an item of the folder) seen by
    /// the system. The first call returns false and starts counting
    pub fn has_changed(&mut self, path: &Path) -> bool {
        let path = expand(path);
        let canonical = self.canonical(&path);
        let generation = self.generation_of(&path);
        match self.seen.insert(canonical, generation) {
            Some(seen) => generation > seen,
            None => false,
        }
    }

    /// A number that increases at each change of a path the watcher watches
    pub fn version(&self) -> u64 {
        self.changes().generation
    }

    /// The paths watched now, the ones the views show included, sorted
    pub fn watched_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self.watched.keys().map(|p| p.to_string_lossy().into_owned()).collect();
        paths.sort();
        paths
    }

    /// The paths watched now with what keeps them, sorted by path
    pub fn watched_list(&self) -> Vec<(PathBuf, Origin)> {
        let mut paths: Vec<(PathBuf, Origin)> = self.watched.iter().map(|(p, w)| (p.clone(), w.origin())).collect();
        paths.sort_by(|a, b| a.0.cmp(&b.0));
        paths
    }

    /// Unpins a path, given in the canonical form of `watched_list` or of `pin_path`. `now`: it stops being watched
    /// at once unless the app needs it (a view that shows it watches it again), else some seconds later
    pub fn unpin(&mut self, canonical: &Path, now: bool) {
        let Some(w) = self.watched.get_mut(canonical) else { return };
        w.pinned = false;
        w.last_used = Instant::now();
        if now && !w.held() {
            self.unwatch(canonical);
        } else {
            // what stays watched (a view, the app) needs its folder only
            self.set_recursive(canonical, false);
        }
    }

    /// The events of the system since the last call, oldest first (the last 1000 are kept)
    pub fn take_events(&self) -> Vec<Event> {
        let events: Vec<Logged> = self.changes().log.drain(..).collect();
        events
            .into_iter()
            .map(|e| Event {
                time: e.time.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0),
                kind: e.kind,
                paths: e.paths,
            })
            .collect()
    }

    /// The reason the system refused to watch, None when it works
    pub fn error(&self) -> Option<String> {
        self.error.clone()
    }

    /// The items of a folder sorted like a file manager, read again only when it changed
    pub fn list_dir(&mut self, folder: &Path, hidden: bool) -> Vec<Entry> {
        let entries = self.list(None, &expand(folder));
        let mut entries: Vec<Entry> = entries.iter().filter(|e| hidden || !e.hidden).cloned().collect();
        entries.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        entries
    }
}

#[cfg(target_os = "macos")]
fn hidden_flag(meta: &fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    meta.st_flags() & 0x8000 != 0 // UF_HIDDEN, e.g. ~/Library

}

#[cfg(target_os = "windows")]
fn hidden_flag(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x2 != 0 // FILE_ATTRIBUTE_HIDDEN
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn hidden_flag(_meta: &fs::Metadata) -> bool {
    false
}

pub fn entry(path: &Path) -> Option<Entry> {
    let link = fs::symlink_metadata(path).ok()?;
    // a link shows what it points to, or itself when that is gone
    let meta = if link.file_type().is_symlink() {
        fs::metadata(path).unwrap_or(link.clone())
    } else {
        link.clone()
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    Some(Entry {
        hidden: name.starts_with('.') || hidden_flag(&link),
        name,
        is_dir: meta.is_dir(),
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified: meta.modified().ok(),
        path: path.to_path_buf(),
    })
}

fn read_dir(dir: &Path) -> Vec<Entry> {
    let Ok(read) = fs::read_dir(dir) else {
        return vec![];
    };
    read.filter_map(|e| e.ok())
        .filter_map(|e| entry(&e.path()))
        .collect()
}

/// The file of a viewer watched while the viewer lives: released when dropped. Never drop it while the core is locked.
pub struct AppWatch {
    core: Arc<Mutex<Core>>,
    canonical: PathBuf,
}

impl AppWatch {
    pub fn new(core: &Arc<Mutex<Core>>, path: &Path) -> AppWatch {
        let canonical = lock(core).retain_app(path);
        AppWatch { core: core.clone(), canonical }
    }
}

impl Drop for AppWatch {
    fn drop(&mut self) {
        lock(&self.core).release_app(&self.canonical);
    }
}

static DEFAULT: OnceLock<Arc<Mutex<Core>>> = OnceLock::new();

/// The watcher of the views created without one
pub fn default_core() -> Arc<Mutex<Core>> {
    DEFAULT.get_or_init(|| Arc::new(Mutex::new(Core::new()))).clone()
}

pub fn lock(core: &Arc<Mutex<Core>>) -> MutexGuard<'_, Core> {
    core.lock().unwrap_or_else(|e| e.into_inner())
}

/// ~ is the home folder
pub fn expand(path: &Path) -> PathBuf {
    if let Ok(rest) = path.strip_prefix("~") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(rest);
        }
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finder-watch-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn origin(core: &Core, path: &Path) -> Option<Origin> {
        core.watched_list().into_iter().find(|(p, _)| p == path).map(|(_, o)| o)
    }

    #[test]
    fn a_pin_and_an_app_holder_are_kept_apart() {
        let core = Arc::new(Mutex::new(Core::new()));
        let dir = folder("apart");
        let canonical = lock(&core).pin_path(&dir, false);
        assert_eq!(origin(&lock(&core), &canonical), Some(Origin::Pinned));
        let viewer = AppWatch::new(&core, &dir);
        // unpinned while the viewer needs it: still watched, for the app
        lock(&core).unpin(&canonical, true);
        assert_eq!(origin(&lock(&core), &canonical), Some(Origin::App));
        drop(viewer);
        // released: no longer held, forgotten by the cleanup once unused
        let mut c = lock(&core);
        c.watched.get_mut(&canonical).unwrap().last_used = Instant::now() - UNUSED * 2;
        c.last_cleanup = Instant::now() - Duration::from_secs(5);
        c.cleanup();
        assert_eq!(origin(&c, &canonical), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_holders_of_the_app_are_counted() {
        let core = Arc::new(Mutex::new(Core::new()));
        let dir = folder("count");
        let (a, b) = (AppWatch::new(&core, &dir), AppWatch::new(&core, &dir));
        let canonical = a.canonical.clone();
        assert_eq!(lock(&core).watched[&canonical].app_refs, 2);
        drop(a);
        assert_eq!(origin(&lock(&core), &canonical), Some(Origin::App));
        drop(b);
        assert_eq!(lock(&core).watched[&canonical].app_refs, 0);
        assert_eq!(origin(&lock(&core), &canonical), Some(Origin::View));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unpinned_now_a_path_no_one_needs_is_no_longer_watched() {
        let core = Arc::new(Mutex::new(Core::new()));
        let dir = folder("now");
        let canonical = lock(&core).pin_path(&dir, false);
        lock(&core).unpin(&canonical, true);
        assert_eq!(origin(&lock(&core), &canonical), None);
        let _ = fs::remove_dir_all(&dir);
    }

    /// On a real share: a file created in a pinned folder is seen (`FINDER_NETWORK_PATH`, see netdrive)
    #[test]
    #[ignore]
    fn a_change_on_a_real_share_is_seen() {
        let Some(dir) = std::env::var_os("FINDER_NETWORK_PATH").map(PathBuf::from) else { return };
        let core = Arc::new(Mutex::new(Core::new()));
        let canonical = lock(&core).pin_path(&dir, false);
        println!("watched: {:?} ok={}", canonical, lock(&core).watched[&canonical].ok);
        let file = dir.join(format!("finder-test-{}.txt", std::process::id()));
        fs::write(&file, "test").unwrap();
        fs::remove_file(&file).unwrap();
        let mut seen = Vec::new();
        for _ in 0..50 {
            seen.extend(lock(&core).take_events().into_iter().map(|e| (e.kind, e.paths)));
            if seen.len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("{seen:?}");
        assert!(!seen.is_empty());
        // in a sub-folder: seen once the option is on
        let sub = dir.join(format!("finder-sub-{}", std::process::id()));
        fs::create_dir_all(&sub).unwrap();
        lock(&core).set_recursive(&canonical, true);
        let _ = lock(&core).take_events();
        fs::write(sub.join("a.txt"), "test").unwrap();
        let mut deep = Vec::new();
        for _ in 0..50 {
            deep.extend(lock(&core).take_events().into_iter().filter(|e| e.paths.iter().any(|p| p.ends_with("a.txt"))).map(|e| e.kind));
            if !deep.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("sub-folder: {deep:?}");
        let _ = fs::remove_dir_all(&sub);
        assert!(!deep.is_empty());
    }
}
