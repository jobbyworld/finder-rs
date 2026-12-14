//! Methods of `FinderApp`: the Activités pane, the paths pinned and the journal (the state is in `mod.rs`).

use super::*;
use finder_files::pins::Change;
use finder_files::watcher::Origin;

impl FinderApp {
    /// The paths watched now and what keeps them
    pub fn watched_folders(&self) -> Vec<(PathBuf, Origin)> {
        lock(&self.core).watched_list()
    }

    /// Pins a path (watched even when no view shows it, kept for the next runs)
    pub fn pin_path(&mut self, path: &Path) {
        let core = self.core.clone();
        self.pins.add(&core, path);
    }

    /// Watches the sub-folders of a pin too, or no longer
    pub fn set_pin_recursive(&mut self, path: &Path, recursive: bool) {
        let core = self.core.clone();
        self.pins.set_recursive(&core, path, recursive);
    }

    /// Unpins a path: `now` (the cross) stops watching it at once, else when no view shows it
    pub fn unpin_path(&mut self, path: &Path, now: bool) {
        let core = self.core.clone();
        self.pins.remove(&core, path, now);
    }

    /// Opens what a line of the Activités pane shows: a folder here, a file the viewer reads in the viewer (selected
    /// in its folder), another file selected in its folder. A path of the watcher loses its `\\?\` prefix
    pub fn open_from_activity(&mut self, path: &Path) {
        // the watcher gives the canonical form (`\\?\UNC\…` on Windows): the folder is opened, and indexed, under
        // the plain form the rest of the app uses
        let path = &finder_files::netdrive::plain(path);
        if path.is_dir() {
            self.reveal_path(path);
        } else if crate::viewer::can_view(path) {
            self.reveal_path(path);
            self.open(path);
        } else if path.exists() {
            self.reveal_path(path);
        }
    }

    /// The events of the watcher go to the journal, the checks of the pins say what changed (the first window only:
    /// the events are taken once)
    pub(crate) fn poll_activity(&mut self, ctx: &egui::Context) {
        if self.secondary {
            return;
        }
        for e in lock(&self.core).take_events() {
            self.activity.event(e.time, &e.kind, e.paths);
        }
        let core = self.core.clone();
        let (changes, wake) = self.pins.poll(&core);
        for change in changes {
            match change {
                Change::Missing { path, network: true } => {
                    let text = "Lecteur réseau absent : le suivi ne peut pas être effectué";
                    self.notice = Some(format!("{text} ({})", crate::activity_pane::shown_path(&path)));
                    self.activity.warn(text, vec![path]);
                }
                Change::Missing { path, network: false } => self.activity.warn("Élément épinglé introuvable : le suivi ne peut pas être effectué", vec![path]),
                Change::Back { path, network } => {
                    let text = if network { "Lecteur réseau de nouveau présent : suivi repris" } else { "Élément épinglé de nouveau présent : suivi repris" };
                    self.activity.info(text, vec![path]);
                }
            }
        }
        ctx.request_repaint_after(wake);
    }
}
