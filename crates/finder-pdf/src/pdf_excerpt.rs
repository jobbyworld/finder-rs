//! An excerpt of a PDF page in a note: `![[doc.pdf#page=3&viewrect=72,100,300,200|400]]`.
//!
//! What follows `#` takes the names of the PDF world, in points (1/72 inch, the unit of a PDF), separated by `&`:
//!
//! * `page=N`: the page, from 1 (the first one by default);
//! * `viewrect=left,top,width,height`: the zone, as the open parameters of Acrobat say it: from the top left corner
//!   of the page as it is shown (its rotation applied), y going down;
//! * `fitr=left,bottom,right,top`: the zone as a `/FitR` destination of the file says it: in the space of the PDF
//!   (y going up, from the corner of its MediaBox), so that the numbers of a destination are copied as they are.
//!
//! Without a zone, the whole page. The size, after the bar, in points: `|400` the width, `|400x300` the zone fit in
//! 400 by 300, `|x300` the height. Without it, the zone at its size (a point of the page is a point of the screen), at
//! most the width of the column.
//!
//! The zone alone is drawn (the viewport of the raster, not the page then cut), in a thread, never in the GUI
//! thread; the pictures are kept by file, date of the file, page, zone and width in pixels, so that a PDF changed on
//! disk is drawn again. A missing page, a file that cannot be read or that needs a password is said in the place of
//! the excerpt.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use craft_pdf::interpret::{InterpreterSettings, TransformExt};
use craft_pdf::raster::{self, Options, RenderCache};
use craft_pdf::syntax::Pdf;
use egui::{Response, Sense, Stroke, Ui, Vec2};
use kurbo::{Affine, Point};

use crate::pdf::open_with_info;

/// What follows `#` in the link
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Excerpt {
    /// from 1
    pub page: usize,
    pub zone: Option<Zone>,
}

/// The zone of the page, in points
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Zone {
    /// left, top, width, height, from the top left corner of the page shown (Acrobat's `viewrect`)
    ViewRect([f32; 4]),
    /// left, bottom, right, top in the space of the PDF (a `/FitR` destination)
    FitR([f32; 4]),
}

impl Default for Excerpt {
    fn default() -> Self {
        Excerpt { page: 1, zone: None }
    }
}

/// What the zone needs to know of a page: its size as shown, and the way from the space of the PDF to it
#[derive(Clone, Copy, Debug)]
pub struct PageGeometry {
    /// in points, the rotation applied
    pub size: (f32, f32),
    /// from the space of the PDF to points from the top left corner of the page shown
    pub to_view: Affine,
}

fn four(key: &str, value: &str, names: &str) -> Result<[f32; 4], String> {
    let wrong = || format!("{key} « {} » : quatre nombres {names}, en points", value.trim());
    let n: Vec<f32> = value.split(',').map(|v| v.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| wrong())?;
    let [a, b, c, d] = n[..] else { return Err(wrong()) };
    if [a, b, c, d].iter().any(|v| !v.is_finite()) {
        return Err(wrong());
    }
    Ok([a, b, c, d])
}

impl Excerpt {
    /// `page=3&viewrect=72,100,300,200` or `page=3&fitr=72,500,372,700`; the keys are separated by `&` (or `;`), case
    /// ignored; an unknown key is an error
    pub fn parse(section: Option<&str>) -> Result<Excerpt, String> {
        let mut out = Excerpt::default();
        let Some(section) = section.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(out) };
        for part in section.split(['&', ';']).map(str::trim).filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once('=').ok_or_else(|| format!("« {part} » : il manque « = » (page=3, viewrect=…, fitr=…)"))?;
            match key.trim().to_lowercase().as_str() {
                "page" => {
                    out.page = value.trim().parse::<usize>().ok().filter(|p| *p >= 1).ok_or_else(|| format!("page « {} » : un nombre à partir de 1", value.trim()))?;
                }
                "viewrect" => {
                    let [l, t, w, h] = four("viewrect", value, "gauche,haut,largeur,hauteur")?;
                    if w <= 0.0 || h <= 0.0 {
                        return Err(format!("viewrect « {} » : une largeur et une hauteur positives", value.trim()));
                    }
                    out.zone = Some(Zone::ViewRect([l, t, w, h]));
                }
                "fitr" => {
                    let [l, b, r, t] = four("fitr", value, "gauche,bas,droite,haut")?;
                    if r == l || t == b {
                        return Err(format!("fitr « {} » : une zone vide (gauche = droite ou bas = haut)", value.trim()));
                    }
                    out.zone = Some(Zone::FitR([l, b, r, t]));
                }
                other => return Err(format!("« {other} » inconnu (page, viewrect, fitr)")),
            }
        }
        Ok(out)
    }

    /// The zone as left, top, width, height in points of the page shown, inside the page; None when it is outside
    pub fn zone(&self, page: &PageGeometry) -> Option<[f32; 4]> {
        let (pw, ph) = page.size;
        let (x0, y0, x1, y1) = match self.zone {
            None => (0.0, 0.0, pw, ph),
            Some(Zone::ViewRect([l, t, w, h])) => (l, t, l + w, t + h),
            Some(Zone::FitR([l, b, r, t])) => {
                // the corners in the page shown: a rotated page turns the rectangle, its bounds stay a rectangle
                let corners = [(l, b), (r, b), (r, t), (l, t)].map(|(x, y)| page.to_view * Point::new(f64::from(x), f64::from(y)));
                let xs = corners.map(|p| p.x as f32);
                let ys = corners.map(|p| p.y as f32);
                (xs.iter().copied().fold(f32::INFINITY, f32::min), ys.iter().copied().fold(f32::INFINITY, f32::min), xs.iter().copied().fold(f32::NEG_INFINITY, f32::max), ys.iter().copied().fold(f32::NEG_INFINITY, f32::max))
            }
        };
        let (x0, y0, x1, y1) = (x0.clamp(0.0, pw), y0.clamp(0.0, ph), x1.clamp(0.0, pw), y1.clamp(0.0, ph));
        (x1 - x0 >= 1.0 && y1 - y0 >= 1.0).then_some([x0, y0, x1 - x0, y1 - y0])
    }
}

/// The size on screen of a zone of `zone` points (width, height) asked as `size` (width, height, either may be
/// missing), in a column `room` wide; the zone keeps its proportions
pub fn shown_size(zone: (f32, f32), size: (Option<f32>, Option<f32>), room: f32) -> Vec2 {
    let (zw, zh) = (zone.0.max(1.0), zone.1.max(1.0));
    let ratio = zh / zw;
    let positive = |v: Option<f32>| v.filter(|v| v.is_finite() && *v > 0.0);
    let w = match (positive(size.0), positive(size.1)) {
        (Some(w), Some(h)) => w.min(h / ratio),
        (Some(w), None) => w,
        (None, Some(h)) => h / ratio,
        (None, None) => zw.min(room.max(16.0)),
    };
    Vec2::new(w, w * ratio)
}

// ---------------------------------------------------------------------------------------------
// the documents and the pictures, read and drawn in threads

/// A file and its date: a file changed on disk is another key
type FileKey = (PathBuf, Option<SystemTime>);

enum DocState {
    Loading,
    Ready(Arc<Doc>),
    Failed(String),
}

struct Doc {
    pdf: Pdf,
    /// every page: its size in points, its rotation applied, and the way from the space of the PDF to it
    pages: Vec<PageGeometry>,
}

/// file, page (from 0), zone in points (as bits), width in pixels
type PictureKey = (FileKey, usize, [u32; 4], u32);

enum PictureState {
    Drawing,
    Ready(egui::TextureHandle),
    Failed(String),
}

#[derive(Default)]
struct Cache {
    docs: HashMap<FileKey, DocState>,
    pictures: HashMap<PictureKey, PictureState>,
    /// the pictures drawn as textures, oldest first (the budget drops the first ones)
    order: Vec<PictureKey>,
}

/// Pictures kept; the oldest ones go past it
const KEPT: usize = 48;
/// Longest side of a picture, in pixels, and most pixels of one
const MAX_SIDE: f32 = 6000.0;
const MAX_PIXELS: f32 = 24_000_000.0;
/// The widths in pixels go by steps, so that a column that changes a little does not draw again
const WIDTH_STEP: f32 = 64.0;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn lock() -> std::sync::MutexGuard<'static, Cache> {
    cache().lock().unwrap_or_else(|e| e.into_inner())
}

fn load(path: &Path) -> Result<Doc, String> {
    load_bytes(std::fs::read(path).map_err(|e| format!("le fichier ne peut pas être lu ({:?})", e.kind()))?)
}

fn load_bytes(bytes: Vec<u8>) -> Result<Doc, String> {
    let (info, pdf) = open_with_info(Arc::new(bytes), None);
    let Some(pdf) = pdf else {
        return Err(if info.needs_password { "le PDF est protégé par un mot de passe".into() } else { info.error.unwrap_or_else(|| "le PDF ne peut pas être lu".into()) });
    };
    let pages = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pdf.pages()
            .iter()
            .map(|p| {
                let (w, h) = p.render_dimensions();
                let size = if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 { (w, h) } else { (612.0, 792.0) };
                PageGeometry { size, to_view: p.initial_transform(true).to_kurbo() }
            })
            .collect::<Vec<_>>()
    }))
    .map_err(|_| "le lecteur de PDF a échoué sur ce fichier".to_owned())?;
    Ok(Doc { pdf, pages })
}

/// The document of a file, read in a thread the first time it is asked
fn doc(ctx: &egui::Context, key: &FileKey) -> Result<Option<Arc<Doc>>, String> {
    let mut cache = lock();
    match cache.docs.get(key) {
        Some(DocState::Ready(doc)) => return Ok(Some(Arc::clone(doc))),
        Some(DocState::Failed(e)) => return Err(e.clone()),
        Some(DocState::Loading) => return Ok(None),
        None => {}
    }
    // the same file at another date is not wanted any more
    cache.docs.retain(|(p, _), _| p != &key.0);
    cache.docs.insert(key.clone(), DocState::Loading);
    let (key, ctx) = (key.clone(), ctx.clone());
    let _ = std::thread::Builder::new().name("pdf-excerpt-read".into()).spawn(move || {
        let state = match load(&key.0) {
            Ok(doc) => DocState::Ready(Arc::new(doc)),
            Err(e) => DocState::Failed(e),
        };
        lock().docs.insert(key, state);
        ctx.request_repaint();
    });
    Ok(None)
}

/// Draws the zone `[x, y, w, h]` (points) of a page `width` pixels wide, on white
fn draw(doc: &Doc, page: usize, zone: [f32; 4], width: u32) -> Result<egui::ColorImage, String> {
    let pages = doc.pdf.pages();
    let p = pages.get(page).ok_or("la page n’existe pas")?;
    let [x, y, w, h] = zone;
    let k = width as f32 / w;
    let height = (h * k).round().max(1.0) as u32;
    let options = Options {
        scale: [k, k],
        size: Some([width, height]),
        offset: [x * k, y * k],
        background: [255, 255, 255, 255],
        color_replacement: None,
        max_coverage: None,
    };
    let raster = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| raster::render(p, &RenderCache::new(), &InterpreterSettings::default(), &options)))
        .map_err(|_| "le dessin de la page a échoué".to_owned())?
        .map_err(|e| format!("la page ne peut pas être dessinée ({e})"))?;
    Ok(egui::ColorImage::from_rgba_premultiplied([raster.width as usize, raster.height as usize], raster.bytes()))
}

/// The picture of a key, drawn in a thread the first time it is asked
fn picture(ctx: &egui::Context, key: PictureKey, doc: &Arc<Doc>, zone: [f32; 4]) -> Result<Option<egui::TextureHandle>, String> {
    let mut cache = lock();
    match cache.pictures.get(&key) {
        Some(PictureState::Ready(t)) => {
            let t = t.clone();
            if let Some(i) = cache.order.iter().position(|k| *k == key) {
                let k = cache.order.remove(i);
                cache.order.push(k);
            }
            return Ok(Some(t));
        }
        Some(PictureState::Failed(e)) => return Err(e.clone()),
        Some(PictureState::Drawing) => return Ok(None),
        None => {}
    }
    // the pictures of this file at another date are not wanted any more
    cache.pictures.retain(|(f, ..), _| f.0 != key.0 .0 || f.1 == key.0 .1);
    cache.pictures.insert(key.clone(), PictureState::Drawing);
    let (doc, ctx) = (Arc::clone(doc), ctx.clone());
    let _ = std::thread::Builder::new().name("pdf-excerpt-draw".into()).spawn(move || {
        let state = match draw(&doc, key.1, zone, key.3) {
            Ok(image) => PictureState::Ready(ctx.load_texture(format!("pdf-excerpt-{}-{}-{:?}-{}", key.0 .0.display(), key.1, key.2, key.3), image, egui::TextureOptions::LINEAR)),
            Err(e) => PictureState::Failed(e),
        };
        let mut cache = lock();
        cache.pictures.insert(key.clone(), state);
        cache.order.push(key);
        while cache.order.len() > KEPT {
            let old = cache.order.remove(0);
            cache.pictures.remove(&old);
        }
        drop(cache);
        ctx.request_repaint();
    });
    Ok(None)
}

/// What the excerpt says in the place of the picture: why there is none
fn notice(ui: &mut Ui, text: &str) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(text).weak().italics()).sense(Sense::click()))
}

/// The excerpt of the PDF at `path` (`section`: what follows `#` in the link; `size`: what follows the bar). The
/// response is clicked when the excerpt is; the app opens the PDF (at [`Excerpt::page`], and at
/// [`top_of_zone`] in it)
pub fn show(ui: &mut Ui, path: &Path, section: Option<&str>, size: (Option<f32>, Option<f32>)) -> Response {
    let excerpt = match Excerpt::parse(section) {
        Ok(e) => e,
        Err(e) => return notice(ui, &e),
    };
    let ctx = ui.ctx().clone();
    let file: FileKey = (path.to_path_buf(), std::fs::metadata(path).and_then(|m| m.modified()).ok());
    let doc = match doc(&ctx, &file) {
        Ok(Some(doc)) => doc,
        Ok(None) => return placeholder(ui, shown_size((400.0, 200.0), size, ui.available_width()), "Lecture du PDF…"),
        Err(e) => return notice(ui, &e),
    };
    let Some(page) = doc.pages.get(excerpt.page - 1).copied() else {
        return notice(ui, &format!("la page {} n’existe pas (le PDF en a {})", excerpt.page, doc.pages.len()));
    };
    let Some(zone) = excerpt.zone(&page) else { return notice(ui, "la zone est hors de la page") };
    let shown = shown_size((zone[2], zone[3]), size, ui.available_width());
    let ppp = ctx.pixels_per_point();
    // the width in pixels, by steps, inside the caps (a zone that is too large is drawn coarser)
    let mut pixels = ((shown.x * ppp / WIDTH_STEP).ceil() * WIDTH_STEP).max(WIDTH_STEP);
    let ratio = zone[3] / zone[2];
    pixels = pixels.min(MAX_SIDE).min(MAX_SIDE / ratio).min((MAX_PIXELS / ratio).sqrt()).max(1.0);
    let key: PictureKey = (file, excerpt.page - 1, zone.map(f32::to_bits), pixels as u32);
    match picture(&ctx, key, &doc, zone) {
        Ok(Some(texture)) => {
            let response = ui.add(egui::Image::new(&texture).fit_to_exact_size(shown).sense(Sense::click()));
            ui.painter().rect_stroke(response.rect, 0.0, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color), egui::StrokeKind::Inside);
            response
        }
        Ok(None) => placeholder(ui, shown, ""),
        Err(e) => notice(ui, &e),
    }
}

/// The place of a picture not drawn yet, at its size
fn placeholder(ui: &mut Ui, size: Vec2, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    ui.painter().rect_filled(rect, 0.0, ui.visuals().faint_bg_color);
    if !text.is_empty() {
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::TextStyle::Small.resolve(ui.style()), ui.visuals().weak_text_color());
    }
    response
}

/// The inclusion of a page, or of a zone of it, that a note takes: `![[doc.pdf#page=3&viewrect=72,100,300,200]]`.
/// `zone` is left, top, width, height in points of the page shown (`PdfView::zone`), written in whole points (the
/// zone grows to the next point on each side, so nothing drawn is cut off).
pub fn inclusion(file_name: &str, page: usize, zone: Option<[f32; 4]>) -> String {
    match zone {
        None => format!("![[{file_name}#page={}]]", page.max(1)),
        Some([l, t, w, h]) => {
            let (l0, t0) = (l.floor().max(0.0), t.floor().max(0.0));
            let (r, b) = ((l + w).ceil(), (t + h).ceil());
            format!("![[{file_name}#page={}&viewrect={l0},{t0},{},{}]]", page.max(1), (r - l0).max(1.0), (b - t0).max(1.0))
        }
    }
}

/// The page (from 1) and the height in it (points from its top) where the viewer opens the PDF of an excerpt: the
/// top of its zone (a `fitr` needs the page, known once the excerpt was shown)
pub fn top_of_zone(path: &Path, section: Option<&str>) -> (usize, f32) {
    let e = Excerpt::parse(section).unwrap_or_default();
    let page = lock().docs.iter().find_map(|((p, _), state)| match state {
        DocState::Ready(doc) if p == path => doc.pages.get(e.page - 1).copied(),
        _ => None,
    });
    let y = match (e.zone, page) {
        (None, _) => 0.0,
        (Some(_), Some(page)) => e.zone(&page).map_or(0.0, |z| z[1]),
        (Some(Zone::ViewRect([_, t, _, _])), None) => t.max(0.0),
        (Some(Zone::FitR(_)), None) => 0.0,
    };
    (e.page, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page of `w` x `h` points whose MediaBox starts at (0, 0), not rotated: y goes down from its top
    fn upright(w: f32, h: f32) -> PageGeometry {
        PageGeometry { size: (w, h), to_view: Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, f64::from(h)]) }
    }

    #[test]
    fn the_section_gives_the_page_and_the_zone() {
        assert_eq!(Excerpt::parse(None), Ok(Excerpt { page: 1, zone: None }));
        assert_eq!(Excerpt::parse(Some("page=3")), Ok(Excerpt { page: 3, zone: None }));
        assert_eq!(Excerpt::parse(Some("page=2&viewrect=72, 100, 300, 200")), Ok(Excerpt { page: 2, zone: Some(Zone::ViewRect([72.0, 100.0, 300.0, 200.0])) }));
        assert_eq!(Excerpt::parse(Some("FitR=72,500,372,700")), Ok(Excerpt { page: 1, zone: Some(Zone::FitR([72.0, 500.0, 372.0, 700.0])) }));
        assert!(Excerpt::parse(Some("page=0")).is_err());
        assert!(Excerpt::parse(Some("page=x")).is_err());
        assert!(Excerpt::parse(Some("viewrect=1,2,3")).is_err());
        assert!(Excerpt::parse(Some("viewrect=0,0,0,10")).is_err(), "no width");
        assert!(Excerpt::parse(Some("fitr=10,10,10,50")).is_err(), "empty");
        assert!(Excerpt::parse(Some("crop=0,0,1,0.3")).is_err(), "the fractions are gone");
    }

    #[test]
    fn viewrect_counts_from_the_top_and_fitr_from_the_bottom() {
        let letter = upright(612.0, 792.0);
        assert_eq!(Excerpt::default().zone(&letter), Some([0.0, 0.0, 612.0, 792.0]));
        let view = Excerpt { page: 1, zone: Some(Zone::ViewRect([72.0, 100.0, 300.0, 200.0])) };
        assert_eq!(view.zone(&letter), Some([72.0, 100.0, 300.0, 200.0]));
        // the same zone said as a /FitR: its top is 792 - 100, its bottom 792 - 300
        let fitr = Excerpt { page: 1, zone: Some(Zone::FitR([72.0, 492.0, 372.0, 692.0])) };
        assert_eq!(fitr.zone(&letter), Some([72.0, 100.0, 300.0, 200.0]));
        // the corners in any order
        let swapped = Excerpt { page: 1, zone: Some(Zone::FitR([372.0, 692.0, 72.0, 492.0])) };
        assert_eq!(swapped.zone(&letter), Some([72.0, 100.0, 300.0, 200.0]));
        // cut to the page, or None outside it
        let over = Excerpt { page: 1, zone: Some(Zone::ViewRect([500.0, 700.0, 300.0, 300.0])) };
        assert_eq!(over.zone(&letter), Some([500.0, 700.0, 112.0, 92.0]));
        let outside = Excerpt { page: 1, zone: Some(Zone::ViewRect([700.0, 0.0, 10.0, 10.0])) };
        assert_eq!(outside.zone(&letter), None);
    }

    #[test]
    fn fitr_follows_the_rotation_and_the_mediabox_of_the_page() {
        // the transform the page gives itself: a MediaBox from (0, 0) to (612, 792) turned by 90 degrees, then one
        // that starts at (100, 100)
        let pdf = |rotate: &str, media: &str| {
            let page = format!("<< /Type /Page /Parent 2 0 R /MediaBox [{media}] {rotate} >>");
            crate::pdf::sample::with_page(&page)
        };
        for (rotate, media, fitr, expected) in [
            ("/Rotate 90", "0 0 612 792", [0.0, 0.0, 100.0, 50.0], [0.0, 0.0, 50.0, 100.0]),
            ("", "100 100 712 892", [100.0, 842.0, 200.0, 892.0], [0.0, 0.0, 100.0, 50.0]),
        ] {
            let doc = load_bytes(pdf(rotate, media)).expect("the PDF reads");
            let zone = Excerpt { page: 1, zone: Some(Zone::FitR(fitr)) }.zone(&doc.pages[0]).expect("in the page");
            for (got, want) in zone.iter().zip(expected) {
                assert!((got - want).abs() < 0.01, "{rotate} {media}: {zone:?}, wanted {expected:?}");
            }
        }
    }

    #[test]
    fn the_inclusion_is_written_in_whole_points_and_reads_back() {
        assert_eq!(inclusion("Rapport.pdf", 3, None), "![[Rapport.pdf#page=3]]");
        let text = inclusion("Rapport.pdf", 2, Some([72.4, 99.6, 300.2, 200.0]));
        assert_eq!(text, "![[Rapport.pdf#page=2&viewrect=72,99,301,201]]");
        let section = text.trim_start_matches("![[Rapport.pdf#").trim_end_matches("]]");
        assert_eq!(Excerpt::parse(Some(section)), Ok(Excerpt { page: 2, zone: Some(Zone::ViewRect([72.0, 99.0, 301.0, 201.0])) }));
    }

    #[test]
    fn the_size_keeps_the_proportions() {
        // a zone twice as wide as high
        let z = (400.0, 200.0);
        assert_eq!(shown_size(z, (Some(300.0), None), 1000.0), Vec2::new(300.0, 150.0));
        assert_eq!(shown_size(z, (None, Some(50.0)), 1000.0), Vec2::new(100.0, 50.0));
        // fit in the box: the height limits here
        assert_eq!(shown_size(z, (Some(300.0), Some(100.0)), 1000.0), Vec2::new(200.0, 100.0));
        // nothing asked: its size, at most the column
        assert_eq!(shown_size(z, (None, None), 1000.0), Vec2::new(400.0, 200.0));
        assert_eq!(shown_size(z, (None, None), 200.0), Vec2::new(200.0, 100.0));
    }

    #[test]
    fn the_viewer_opens_at_the_page_and_the_top_of_a_viewrect() {
        let nowhere = Path::new("/nowhere/x.pdf");
        assert_eq!(top_of_zone(nowhere, Some("page=4&viewrect=10,300,100,50")), (4, 300.0));
        // a fitr without the page read: its top
        assert_eq!(top_of_zone(nowhere, Some("page=2&fitr=0,0,100,100")), (2, 0.0));
        assert_eq!(top_of_zone(nowhere, None), (1, 0.0));
    }

    #[test]
    fn a_zone_alone_is_drawn() {
        let doc = load_bytes(crate::pdf::sample::pdf()).expect("the test PDF reads");
        let zone = Excerpt { page: 1, zone: Some(Zone::ViewRect([0.0, 0.0, 306.0, 198.0])) }.zone(&doc.pages[0]).unwrap();
        let image = draw(&doc, 0, zone, 200).expect("drawn");
        assert_eq!(image.resolution()[0], 200);
        assert_eq!(image.resolution()[1], (200.0 * zone[3] / zone[2]).round() as usize);
        assert!(draw(&doc, 5, zone, 200).is_err(), "no such page");
    }

    #[test]
    fn the_excerpt_is_the_same_pixels_as_the_page_at_the_same_scale() {
        let doc = load_bytes(crate::pdf::sample::pdf()).expect("the test PDF reads");
        let page = &doc.pages[0];
        // one pixel per point: the offsets are whole pixels
        let full = draw(&doc, 0, Excerpt::default().zone(page).unwrap(), page.size.0 as u32).unwrap();
        // the two lines of text of the sample (x from 72, baselines 92 and 132 points from the top), said as a
        // /FitR: from 792 - 150 = 642 to 792 - 50 = 742
        let zone = Excerpt { page: 1, zone: Some(Zone::FitR([60.0, 642.0, 260.0, 742.0])) }.zone(page).unwrap();
        assert_eq!(zone, [60.0, 50.0, 200.0, 100.0]);
        let part = draw(&doc, 0, zone, 200).unwrap();
        let [pw, _] = full.resolution();
        let [w, h] = part.resolution();
        let mut differ = 0;
        let mut inked = 0;
        for y in 0..h {
            for x in 0..w {
                let a = part.pixels()[y * w + x];
                let b = full.pixels()[(y + 50) * pw + x + 60];
                differ += usize::from(a != b);
                inked += usize::from(a != egui::Color32::WHITE);
            }
        }
        assert!(inked > 0, "the zone has something drawn in it");
        assert!(differ * 100 <= w * h, "{differ} pixels of {} differ", w * h);
    }
}
