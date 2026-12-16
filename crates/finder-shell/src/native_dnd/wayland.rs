//! Linux, Wayland: files dropped on the window from the file manager or a browser. winit 0.30 has no drag and drop
//! on Wayland (only on X11), so the window refused every drop. A thread listens to the `wl_data_device` of the seat on
//! the Wayland connection of the window; [`pump`] gives egui what it got (`hovered_files`, `dropped_files`) as the
//! other systems do, and [`pointer`] the pointer during the drag (the window gets no pointer event then).
//!
//! A browser gives the picture itself (`application/octet-stream;name="x.jpg"` or `image/png`), not a file: it is
//! written in a folder of the temporary directory, and that file is dropped. A link alone (a page) is refused.
//! `FINDER_DND_DEBUG=1` prints what the compositor offers.

use std::collections::HashMap;
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use egui::{Context, Pos2, RawInput};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};

const URI_LIST: &str = "text/uri-list";

/// What the thread found, read by the frames
#[derive(Default)]
struct Shared {
    /// the files over the window (empty when none)
    hovered: Vec<PathBuf>,
    /// the files dropped, until a frame takes them
    dropped: Vec<PathBuf>,
    /// the pointer during the drag, in the logical pixels of the surface
    pointer: Option<(f64, f64)>,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);
static STARTED: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);
static CTX: OnceLock<Context> = OnceLock::new();
/// the zoom of egui at the last frame (the pointer of Wayland is in logical pixels)
static ZOOM: AtomicU32 = AtomicU32::new(0);

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut s = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(s.get_or_insert_with(Shared::default))
}

fn repaint() {
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

fn debug(msg: impl FnOnce() -> String) {
    if std::env::var_os("FINDER_DND_DEBUG").is_some() {
        eprintln!("[dnd] {}", msg());
    }
}

/// A file given to egui
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// At each frame (the raw input hook): the files over the window and the files dropped
pub fn pump(ctx: &Context, raw: &mut RawInput) {
    let _ = CTX.set(ctx.clone());
    ZOOM.store(ctx.zoom_factor().to_bits(), Ordering::Relaxed);
    let (hovered, dropped) = with(|s| (s.hovered.clone(), std::mem::take(&mut s.dropped)));
    if !hovered.is_empty() {
        raw.hovered_files = hovered.into_iter().map(|path| egui::HoveredFile { path: Some(path), mime: String::new() }).collect();
    }
    if !dropped.is_empty() {
        raw.dropped_files = dropped.into_iter().map(|path| std::sync::Arc::new(Dropped(path)) as egui::DroppedFileHandle).collect();
    }
}

/// The pointer during a drag, in points (Wayland gives logical pixels; egui divides them by its zoom)
pub fn pointer() -> Option<Pos2> {
    let zoom = f32::from_bits(ZOOM.load(Ordering::Relaxed));
    let zoom = if zoom > 0.0 { zoom } else { 1.0 };
    with(|s| s.pointer).map(|(x, y)| egui::pos2(x as f32 / zoom, y as f32 / zoom))
}

/// Stops the listening, before winit closes the connection it shares (`on_exit`)
pub fn stop() {
    STOP.store(true, Ordering::Relaxed);
    let thread = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(t) = thread {
        let _ = t.join();
    }
}

/// `%20` → space (the paths of `file://` URIs)
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = if b[i] == b'%' { s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) } else { None };
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The local files of a `text/uri-list` (`file:///…`); the other URIs are left out
fn files_of_uri_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter_map(|l| l.strip_prefix("file://"))
        .map(|p| PathBuf::from(percent_decode(p)))
        .filter(|p| p.is_absolute())
        .collect()
}

/// `image/png` → `png`…
fn image_ext(mime: &str) -> Option<&'static str> {
    Some(match mime.split(';').next()?.trim() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        _ => return None,
    })
}

/// The named file of a browser, `application/octet-stream;name="x.jpg"` → `x.jpg`
fn named_file(mime: &str) -> Option<String> {
    let (kind, rest) = mime.split_once(';')?;
    let name = rest.trim().strip_prefix("name=")?.trim_matches('"');
    (kind.trim() == "application/octet-stream" && !name.is_empty() && !name.contains('/')).then(|| name.to_string())
}

/// What an offer gives: its files (`text/uri-list`), else a picture (its type, its name)
enum Kind {
    Files,
    Picture { mime: String, name: String },
}

fn kind(mimes: &[String]) -> Option<Kind> {
    if mimes.iter().any(|m| m == URI_LIST) {
        return Some(Kind::Files);
    }
    mimes.iter().find_map(|m| {
        let name = named_file(m).or_else(|| image_ext(m).map(|e| format!("image.{e}")))?;
        Some(Kind::Picture { mime: m.clone(), name })
    })
}

/// Reads the data of an offer for a type (the source writes it into a pipe)
fn receive(conn: &Connection, offer: &WlDataOffer, mime: &str) -> Option<Vec<u8>> {
    let (mut r, w) = std::io::pipe().ok()?;
    offer.receive(mime.to_string(), w.as_fd());
    drop(w);
    conn.flush().ok()?;
    let mut out = vec![];
    r.read_to_end(&mut out).ok()?;
    Some(out)
}

/// A picture given by a browser, written in `<temp>/finder-drop/` under its name (a number added if taken)
fn write_picture(name: &str, bytes: &[u8]) -> Option<PathBuf> {
    let dir = std::env::temp_dir().join("finder-drop");
    std::fs::create_dir_all(&dir).ok()?;
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "png"));
    let mut path = dir.join(name);
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.{ext}"));
        n += 1;
    }
    std::fs::write(&path, bytes).ok()?;
    Some(path)
}

struct State {
    /// the types offered by each offer
    mimes: HashMap<ObjectId, Vec<String>>,
    /// the offer over the window
    current: Option<(WlDataOffer, Kind)>,
    conn: Connection,
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(state: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.mimes.insert(id.id(), vec![]);
            }
            wl_data_device::Event::Enter { serial, id, x, y, .. } => {
                let Some(offer) = id else { return };
                let mimes = state.mimes.remove(&offer.id()).unwrap_or_default();
                debug(|| format!("enter {mimes:?}"));
                let Some(kind) = kind(&mimes) else {
                    offer.accept(serial, None);
                    offer.destroy();
                    return;
                };
                let mime = match &kind {
                    Kind::Files => URI_LIST.to_string(),
                    Kind::Picture { mime, .. } => mime.clone(),
                };
                offer.accept(serial, Some(mime));
                if offer.version() >= 3 {
                    offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
                }
                // the files are read now (a local list, at once): the views show where they would go
                let hovered = match &kind {
                    Kind::Files => receive(&state.conn, &offer, URI_LIST).map(|d| files_of_uri_list(&String::from_utf8_lossy(&d))).unwrap_or_default(),
                    Kind::Picture { name, .. } => vec![std::env::temp_dir().join("finder-drop").join(name)],
                };
                with(|s| {
                    s.hovered = hovered;
                    s.pointer = Some((x, y));
                });
                state.current = Some((offer, kind));
                repaint();
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                if state.current.is_some() {
                    with(|s| s.pointer = Some((x, y)));
                    repaint();
                }
            }
            wl_data_device::Event::Leave => {
                if let Some((offer, _)) = state.current.take() {
                    offer.destroy();
                }
                with(|s| {
                    s.hovered.clear();
                    s.pointer = None;
                });
                repaint();
            }
            wl_data_device::Event::Drop => {
                let Some((offer, kind)) = state.current.take() else { return };
                let conn = state.conn.clone();
                // the source writes at its pace: read on a thread, not to hold this queue
                std::thread::spawn(move || {
                    let files = match &kind {
                        Kind::Files => receive(&conn, &offer, URI_LIST).map(|d| files_of_uri_list(&String::from_utf8_lossy(&d))).unwrap_or_default(),
                        Kind::Picture { mime, name } => {
                            receive(&conn, &offer, mime).filter(|b| !b.is_empty()).and_then(|b| write_picture(name, &b)).into_iter().collect()
                        }
                    };
                    debug(|| format!("drop {files:?}"));
                    if offer.version() >= 3 {
                        offer.finish();
                    }
                    offer.destroy();
                    let _ = conn.flush();
                    with(|s| {
                        s.dropped = files;
                        s.hovered.clear();
                    });
                    repaint();
                    // the pointer stays one more frame, for the view under it to take the files
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    with(|s| s.pointer = None);
                });
            }
            // the clipboard is read elsewhere: the offer is freed
            wl_data_device::Event::Selection { id: Some(offer) } => {
                state.mimes.remove(&offer.id());
                offer.destroy();
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())]);
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(state: &mut Self, offer: &WlDataOffer, event: wl_data_offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            state.mimes.entry(offer.id()).or_default().push(mime_type);
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlSeat, ()> for State {
    fn event(_: &mut Self, _: &WlSeat, _: wayland_client::protocol::wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataDeviceManager, ()> for State {
    fn event(
        _: &mut Self,
        _: &WlDataDeviceManager,
        _: wayland_client::protocol::wl_data_device_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Starts the listening on the Wayland connection of the window, once (nothing on X11)
pub fn start(window: &impl raw_window_handle::HasDisplayHandle) {
    use raw_window_handle::RawDisplayHandle;
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Ok(handle) = window.display_handle() else { return };
    let RawDisplayHandle::Wayland(h) = handle.as_raw() else { return };
    // SAFETY: the display of winit lives until the event loop ends; the thread is stopped before (`stop`, from
    // `on_exit`). It reads the connection through libwayland, which is made for several queues and threads
    let backend = unsafe { Backend::from_foreign_display(h.display.as_ptr().cast()) };
    let conn = Connection::from_backend(backend);
    let Ok((globals, mut queue)) = registry_queue_init::<State>(&conn) else { return };
    let qh = queue.handle();
    let (Ok(manager), Ok(seat)) = (globals.bind::<WlDataDeviceManager, _, _>(&qh, 1..=3, ()), globals.bind::<WlSeat, _, _>(&qh, 1..=1, ())) else {
        return;
    };
    let device = manager.get_data_device(&seat, &qh, ());
    debug(|| format!("listening (wl_data_device_manager v{})", manager.version()));
    let mut state = State { mimes: HashMap::new(), current: None, conn: conn.clone() };
    let thread = std::thread::Builder::new().name("wayland-dnd".into()).spawn(move || {
        let _keep = (manager, seat, device);
        while !STOP.load(Ordering::Relaxed) {
            if queue.dispatch_pending(&mut state).is_err() || conn.flush().is_err() {
                break;
            }
            let Some(guard) = queue.prepare_read() else { continue };
            let mut p = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one descriptor, valid while the guard lives
            if unsafe { libc::poll(&mut p, 1, 200) } > 0 && guard.read().is_err() {
                break;
            }
        }
    });
    *THREAD.lock().unwrap_or_else(|e| e.into_inner()) = thread.ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_and_file_manager() {
        let browser: Vec<String> = ["text/x-moz-url", "text/html", "text/plain", "application/octet-stream;name=\"Shadow_2752.jpg\""].iter().map(|s| s.to_string()).collect();
        assert!(matches!(kind(&browser), Some(Kind::Picture { name, .. }) if name == "Shadow_2752.jpg"));
        assert!(matches!(kind(&["text/uri-list".into(), "image/png".into()]), Some(Kind::Files)));
        assert!(matches!(kind(&["image/png".into()]), Some(Kind::Picture { name, .. }) if name == "image.png"));
        assert!(kind(&["text/html".into()]).is_none());
        assert_eq!(files_of_uri_list("file:///home/a%20b.png\r\nhttps://x.org/\r\n"), vec![PathBuf::from("/home/a b.png")]);
    }
}
