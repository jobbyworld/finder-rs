//! The paths the person pinned in the Activités pane: watched even when no view shows them, kept from one launch to
//! the next. A pin is checked on a thread (a network drive that is gone would block the frame): a pin that is not
//! there is kept, not watched, and checked again every [`RECHECK`].

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::netdrive::{self, Found};
use crate::watcher::{lock, Core};

/// The time between two checks of a pin
pub const RECHECK: Duration = Duration::from_secs(60);

/// Is the path of a pin there
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// the first check has not answered yet
    Checking,
    /// there and watched
    Present,
    /// not there (a network drive not connected, a folder removed): not watched
    Missing,
}

pub struct Pin {
    /// the canonical form, the one of `Core::watched_list`
    pub path: PathBuf,
    /// on a drive of the network (known after the first check)
    pub network: bool,
    /// its sub-folders are watched too
    pub recursive: bool,
    pub presence: Presence,
    probe: Option<Receiver<Found>>,
    checked: Instant,
}

impl Pin {
    fn checking(path: PathBuf) -> Pin {
        Pin { probe: Some(netdrive::probe(path.clone())), path, network: false, recursive: false, presence: Presence::Checking, checked: Instant::now() }
    }
}

/// What a check changed, for the journal
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// the pin is not there: it cannot be watched
    Missing { path: PathBuf, network: bool },
    /// the pin is there again: watched again
    Back { path: PathBuf, network: bool },
}

#[derive(Default)]
pub struct Pins {
    pub list: Vec<Pin>,
}

impl Pins {
    /// The pins of the last launch, each checked on a thread; the ones of `recursive` watch their sub-folders too
    pub fn restore(paths: &[PathBuf], recursive: &[PathBuf]) -> Pins {
        let mut seen = std::collections::HashSet::new();
        let list = paths
            .iter()
            .filter(|p| seen.insert(p.to_path_buf()))
            .map(|p| Pin { recursive: recursive.contains(p), ..Pin::checking(p.clone()) })
            .collect();
        Pins { list }
    }

    /// The paths to keep for the next launch
    pub fn paths(&self) -> Vec<PathBuf> {
        self.list.iter().map(|p| p.path.clone()).collect()
    }

    /// The paths of the pins that watch their sub-folders, for the next launch
    pub fn recursive_paths(&self) -> Vec<PathBuf> {
        self.list.iter().filter(|p| p.recursive).map(|p| p.path.clone()).collect()
    }

    /// Watches the sub-folders of a pin too, or no longer (a pin not there takes it when it comes back)
    pub fn set_recursive(&mut self, core: &Arc<Mutex<Core>>, canonical: &Path, recursive: bool) {
        if let Some(pin) = self.list.iter_mut().find(|p| p.path == canonical) {
            pin.recursive = recursive;
            if pin.presence == Presence::Present {
                lock(core).set_recursive(canonical, recursive);
            }
        }
    }

    pub fn contains(&self, canonical: &Path) -> bool {
        self.list.iter().any(|p| p.path == canonical)
    }

    pub fn get(&self, canonical: &Path) -> Option<&Pin> {
        self.list.iter().find(|p| p.path == canonical)
    }

    /// Pins a path that is there (a path watched now, an item selected): watched at once
    pub fn add(&mut self, core: &Arc<Mutex<Core>>, path: &Path) {
        let canonical = lock(core).pin_path(path, false);
        if self.contains(&canonical) {
            return;
        }
        // the kind of the drive is learnt by a check, like at the start
        let mut pin = Pin::checking(canonical);
        pin.presence = Presence::Present;
        self.list.push(pin);
    }

    /// Unpins a path. `now`: it stops being watched at once (the cross), else when no view shows it any more
    pub fn remove(&mut self, core: &Arc<Mutex<Core>>, canonical: &Path, now: bool) {
        self.list.retain(|p| p.path != canonical);
        lock(core).unpin(canonical, now);
    }

    /// Checks a pin again now (the button Réessayer)
    pub fn retry(&mut self, canonical: &Path) {
        if let Some(pin) = self.list.iter_mut().find(|p| p.path == canonical && p.probe.is_none()) {
            pin.probe = Some(netdrive::probe(pin.path.clone()));
            pin.checked = Instant::now();
        }
    }

    /// Reads the answers of the checks and starts the ones that are due; returns what changed and when to look again
    pub fn poll(&mut self, core: &Arc<Mutex<Core>>) -> (Vec<Change>, Duration) {
        let mut changes = Vec::new();
        let mut wake = RECHECK;
        for pin in &mut self.list {
            if let Some(rx) = &pin.probe {
                match rx.try_recv() {
                    Ok(found) => {
                        pin.probe = None;
                        pin.network = found.network;
                        let before = pin.presence;
                        if found.exists {
                            if before != Presence::Present {
                                pin.path = lock(core).pin_path(&pin.path, pin.recursive);
                            }
                            pin.presence = Presence::Present;
                            if before == Presence::Missing {
                                changes.push(Change::Back { path: pin.path.clone(), network: pin.network });
                            }
                        } else {
                            if before == Presence::Present {
                                lock(core).unpin(&pin.path, true);
                            }
                            pin.presence = Presence::Missing;
                            if before != Presence::Missing {
                                changes.push(Change::Missing { path: pin.path.clone(), network: pin.network });
                            }
                        }
                    }
                    Err(TryRecvError::Empty) => wake = wake.min(Duration::from_millis(300)),
                    Err(TryRecvError::Disconnected) => pin.probe = None,
                }
            }
            if pin.probe.is_none() {
                let due = pin.checked.elapsed();
                if due >= RECHECK {
                    pin.probe = Some(netdrive::probe(pin.path.clone()));
                    pin.checked = Instant::now();
                    wake = wake.min(Duration::from_millis(300));
                } else {
                    wake = wake.min(RECHECK - due);
                }
            }
        }
        (changes, wake)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watcher::Origin;

    fn wait(pins: &mut Pins, core: &Arc<Mutex<Core>>) -> Vec<Change> {
        let mut all = Vec::new();
        for _ in 0..200 {
            let (changes, _) = pins.poll(core);
            all.extend(changes);
            if pins.list.iter().all(|p| p.probe.is_none()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        all
    }

    #[test]
    fn a_pin_there_is_watched_and_one_gone_is_kept_with_a_warning() {
        let core = Arc::new(Mutex::new(Core::new()));
        let there = std::env::temp_dir().join(format!("finder-pins-{}", std::process::id()));
        std::fs::create_dir_all(&there).unwrap();
        let gone = there.join("absent");
        let mut pins = Pins::restore(&[there.clone(), gone.clone(), there.clone()], &[]);
        assert_eq!(pins.list.len(), 2);
        let changes = wait(&mut pins, &core);
        assert_eq!(changes, [Change::Missing { path: gone.clone(), network: false }]);
        assert_eq!(pins.list[0].presence, Presence::Present);
        assert_eq!(pins.list[1].presence, Presence::Missing);
        let watched = lock(&core).watched_list();
        assert!(watched.iter().any(|(p, o)| *p == pins.list[0].path && *o == Origin::Pinned));
        assert!(!watched.iter().any(|(p, _)| *p == gone));
        // the folder comes back: watched again at the next check
        std::fs::create_dir_all(&gone).unwrap();
        pins.retry(&gone);
        let changes = wait(&mut pins, &core);
        assert!(matches!(&changes[..], [Change::Back { .. }]));
        assert_eq!(pins.list[1].presence, Presence::Present);
        // the option of the sub-folders goes to the watcher and to the saved state
        let first = pins.list[0].path.clone();
        pins.set_recursive(&core, &first, true);
        assert!(lock(&core).watched[&first].recursive);
        assert_eq!(pins.recursive_paths(), [first.clone()]);
        pins.set_recursive(&core, &first, false);
        assert!(!lock(&core).watched[&first].recursive);
        // removed with the cross: no longer pinned nor watched
        let path = pins.list[1].path.clone();
        pins.remove(&core, &path, true);
        assert!(!pins.contains(&path));
        assert!(!lock(&core).watched_list().iter().any(|(p, _)| *p == path));
        let _ = std::fs::remove_dir_all(&there);
    }

    /// On a real share: the pin is there, on the network, and watched (`FINDER_NETWORK_PATH`, see netdrive)
    #[test]
    #[ignore]
    fn a_pin_on_a_real_share_is_watched() {
        let Some(path) = std::env::var_os("FINDER_NETWORK_PATH").map(PathBuf::from) else { return };
        let core = Arc::new(Mutex::new(Core::new()));
        let mut pins = Pins::restore(&[path.clone(), path.join("finder-absent-1f3a9c")], &[path.clone()]);
        let changes = wait(&mut pins, &core);
        println!("{changes:?}");
        assert_eq!((pins.list[0].presence, pins.list[0].network), (Presence::Present, true));
        assert!(lock(&core).watched[&pins.list[0].path].recursive);
        assert_eq!((pins.list[1].presence, pins.list[1].network), (Presence::Missing, true));
        assert!(matches!(&changes[..], [Change::Missing { network: true, .. }]));
        let watched = lock(&core).watched_list();
        println!("{watched:?}");
        assert!(watched.iter().any(|(p, o)| *p == pins.list[0].path && *o == Origin::Pinned));
    }
}
