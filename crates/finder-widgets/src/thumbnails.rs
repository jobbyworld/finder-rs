//! Thumbnails of files in place of their icons: pictures, SVG files and the first page of PDF files.
//!
//! One code for every view that draws file icons (the icon view of the files, the `.vues` tables and cards):
//! `paint(ui, path, rect)` draws the thumbnail inside `rect` (kept in proportion) and tells whether it did; the
//! caller draws the icon of the system when it did not (a folder, another type, a thumbnail still being made).
//! Whether the views use thumbnails is one switch, `set_enabled`, that the application sets from its settings.
//!
//! Pictures and SVG files are read by the image loaders of egui (`file://`), at the size asked. A PDF is drawn by
//! a renderer given by the application (`set_pdf_renderer`, so that this crate does not carry the PDF engine),
//! in a thread, once per file and size step.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use egui::{Rect, Ui};

/// What a thumbnail is made from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// a picture the image loaders read (png, jpeg, gif, webp, bmp)
    Picture,
    Svg,
    Pdf,
}

/// Draws the first page of the PDF at `path` as a PNG `width` pixels wide
pub type PdfRenderer = fn(&Path, u32) -> Option<Vec<u8>>;

static ENABLED: AtomicBool = AtomicBool::new(false);
static PDF: OnceLock<PdfRenderer> = OnceLock::new();
static EXTRA: OnceLock<&'static [&'static str]> = OnceLock::new();

/// The views draw thumbnails instead of icons
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// The renderer of the first page of a PDF (without one, a PDF has its icon)
pub fn set_pdf_renderer(renderer: PdfRenderer) {
    let _ = PDF.set(renderer);
}

/// More extensions of pictures that an image loader of the application reads (HEIC)
pub fn set_extra_pictures(extensions: &'static [&'static str]) {
    let _ = EXTRA.set(extensions);
}

/// The kind of thumbnail a file can have, from its extension
pub fn kind(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Some(Kind::Picture),
        "svg" => Some(Kind::Svg),
        "pdf" if PDF.get().is_some() => Some(Kind::Pdf),
        other if EXTRA.get().is_some_and(|e| e.contains(&other)) => Some(Kind::Picture),
        _ => None,
    }
}

/// `file://` uri of a path (`file:///C:/dir` on Windows)
fn file_uri(path: &Path) -> String {
    let p = path.to_string_lossy();
    if cfg!(windows) { format!("file:///{}", p.replace('\\', "/")) } else { format!("file://{p}") }
}

/// The pixel width asked of a thumbnail: the size in pixels of the screen, in steps of 64, so that a slider
/// that moves does not draw the page again at each tick
fn pixels(ctx: &egui::Context, size: f32) -> u32 {
    let wanted = (size * ctx.pixels_per_point()).ceil().clamp(32.0, 1024.0) as u32;
    wanted.div_ceil(64) * 64
}

enum Made {
    Working,
    Done(String),
    Failed,
}

/// The thumbnails of the PDF files, by path and width
static MADE: OnceLock<Mutex<HashMap<(PathBuf, u32), Made>>> = OnceLock::new();
/// the threads that draw a PDF at this moment
static BUSY: AtomicUsize = AtomicUsize::new(0);
const MAX_THREADS: usize = 2;

/// The uri of the image of the thumbnail of a PDF, None while it is drawn (or when it cannot be)
fn pdf_uri(ctx: &egui::Context, path: &Path, size: f32) -> Option<String> {
    let render = *PDF.get()?;
    let width = pixels(ctx, size);
    let key = (path.to_path_buf(), width);
    let mut made = MADE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    match made.get(&key) {
        Some(Made::Done(uri)) => return Some(uri.clone()),
        Some(Made::Failed) => return None,
        Some(Made::Working) => return None,
        None => {}
    }
    if BUSY.load(Ordering::Relaxed) >= MAX_THREADS {
        // the other files wait for a free thread; the view asks again
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
        return None;
    }
    made.insert(key.clone(), Made::Working);
    drop(made);
    BUSY.fetch_add(1, Ordering::Relaxed);
    let ctx = ctx.clone();
    let spawned = std::thread::Builder::new().name("thumbnail".into()).spawn({
        let key = key.clone();
        move || {
            let modified = std::fs::metadata(&key.0).and_then(|m| m.modified()).ok();
            let png = render(&key.0, key.1);
            let state = match png {
                Some(bytes) => {
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    (&key, modified).hash(&mut hasher);
                    let uri = format!("bytes://thumbnail-{:016x}.png", hasher.finish());
                    ctx.include_bytes(uri.clone(), bytes);
                    Made::Done(uri)
                }
                None => Made::Failed,
            };
            MADE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).insert(key, state);
            BUSY.fetch_sub(1, Ordering::Relaxed);
            ctx.request_repaint();
        }
    });
    if spawned.is_err() {
        BUSY.fetch_sub(1, Ordering::Relaxed);
        MADE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).insert(key, Made::Failed);
    }
    None
}

/// The uri of the thumbnail of a file for a square of `size` points, if it has one and it is ready
pub fn uri(ctx: &egui::Context, path: &Path, size: f32) -> Option<String> {
    match kind(path)? {
        Kind::Picture | Kind::Svg => Some(file_uri(path)),
        Kind::Pdf => pdf_uri(ctx, path, size),
    }
}

/// Draws the thumbnail of the file at `path` inside `rect`, kept in proportion and centered, with the rounding of
/// the small tiles. Returns false when nothing was drawn (no thumbnail for this file, or not ready yet: the
/// caller draws the icon)
pub fn paint(ui: &Ui, path: &Path, rect: Rect) -> bool {
    if !enabled() {
        return false;
    }
    let Some(uri) = uri(ui.ctx(), path, rect.width().max(rect.height())) else { return false };
    let image = egui::Image::new(uri);
    let texture = match image.load_for_size(ui.ctx(), rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => texture,
        // being read: the icon stays, and the view is drawn again when the picture is there
        Ok(egui::load::TexturePoll::Pending { .. }) => {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            return false;
        }
        // a file that cannot be read keeps its icon
        Err(_) => return false,
    };
    let size = texture.size;
    if size.x <= 0.0 || size.y <= 0.0 {
        return false;
    }
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let fitted = Rect::from_center_size(rect.center(), size * scale);
    let radius = (fitted.width().min(fitted.height()) * 0.04).clamp(1.0, 4.0);
    image.corner_radius(radius).paint_at(ui, fitted);
    ui.painter().rect_stroke(fitted, radius, egui::Stroke::new(1.0, ui.visuals().text_color().gamma_multiply(0.18)), egui::StrokeKind::Inside);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_comes_from_the_extension() {
        assert_eq!(kind(Path::new("a/photo.JPG")), Some(Kind::Picture));
        assert_eq!(kind(Path::new("a/logo.svg")), Some(Kind::Svg));
        assert_eq!(kind(Path::new("a/note.md")), None);
        assert_eq!(kind(Path::new("a/folder")), None);
    }

    #[test]
    fn the_width_asked_is_a_step_of_64_pixels() {
        let ctx = egui::Context::default();
        let one = pixels(&ctx, 56.0);
        assert_eq!(one % 64, 0);
        assert_eq!(pixels(&ctx, 57.0), one);
        assert!(pixels(&ctx, 300.0) <= 1024);
    }
}
