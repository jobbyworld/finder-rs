//! The icons the file manager of the platform shows for files and folders

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

#[cfg(target_os = "windows")]
use image::ImageEncoder;
thread_local! {
    // (path, pixels) -> uri of the icon given to the image loaders, None if there is no icon
    static ICONS: RefCell<HashMap<(String, u32, bool), Option<String>>> = RefCell::new(HashMap::new());
    // the folders of Windows are drawn blue, like in the Finder
    static BLUE_FOLDERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// the icons given by the app for an extension (lower case, no dot): the SVG, and the uris already given to the loaders
    static EXTENSION_ICONS: RefCell<HashMap<String, std::sync::Arc<[u8]>>> = RefCell::new(HashMap::new());
    static EXTENSION_SENT: RefCell<std::collections::HashSet<String>> = RefCell::new(Default::default());
}

/// A hook for the icon of the files of an extension: the icon (an SVG, drawn in its own colors) is shown instead of the one
/// of the system, in every list, tree, card and column of the views. None takes the hook off
pub fn set_extension_icon(extension: &str, svg: Option<Vec<u8>>) {
    let ext = extension.trim_start_matches('.').to_lowercase();
    EXTENSION_SENT.with_borrow_mut(|s| s.remove(&ext));
    EXTENSION_ICONS.with_borrow_mut(|m| match svg {
        Some(bytes) => {
            m.insert(ext, bytes.into());
        }
        None => {
            m.remove(&ext);
        }
    });
}

/// The uri of the icon the app gave for the extension of this path, None when there is none
fn extension_icon_uri(ctx: &egui::Context, path: &std::path::Path) -> Option<String> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    let bytes = EXTENSION_ICONS.with_borrow(|m| m.get(&ext).cloned())?;
    let uri = format!("bytes://extension-icon-{ext}.svg");
    if EXTENSION_SENT.with_borrow_mut(|s| s.insert(ext)) {
        ctx.include_bytes(uri.clone(), egui::load::Bytes::from(bytes));
    }
    Some(uri)
}

/// Draws the icons of the folders of Windows in blue (the Finder style), see `set_blue_folders`
pub fn set_blue(enabled: bool) {
    BLUE_FOLDERS.with(|b| b.set(enabled));
}

/// The icon of a file as a PNG, from NSWorkspace like the Finder shows it
#[cfg(target_os = "macos")]
fn native_icon_png(path: &str, pixels: u32) -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
    let side = f64::from(pixels);
    let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(side, side));
    // the representation of the icon that fits this size
    let cg_image = unsafe { image.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg_image);
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

/// The icon of a file as a PNG, from the shell like the Explorer shows it
#[cfg(target_os = "windows")]
fn native_icon_png(path: &str, pixels: u32) -> Option<Vec<u8>> {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_BIGGERSIZEOK,
    };

    unsafe {
        // already initialized by the window system on the GUI thread: the error is harmless
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        // the shell wants backslashes
        let wide = HSTRING::from(path.replace('/', "\\"));
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&wide, None).ok()?;
        let side = pixels as i32;
        let hbitmap = factory
            .GetImage(SIZE { cx: side, cy: side }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .ok()?;

        let mut bitmap = BITMAP::default();
        GetObjectW(
            hbitmap.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut _ as *mut _),
        );
        let (width, height) = (bitmap.bmWidth, bitmap.bmHeight.abs());
        if width <= 0 || height <= 0 {
            let _ = DeleteObject(hbitmap.into());
            return None;
        }

        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut data = vec![0u8; (width * height * 4) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            hbitmap,
            0,
            height as u32,
            Some(data.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        let _ = DeleteObject(hbitmap.into());
        if lines == 0 {
            return None;
        }

        // BGRA -> RGBA, and opaque when the icon carries no alpha at all
        let opaque = data.chunks_exact(4).all(|px| px[3] == 0);
        for px in data.chunks_exact_mut(4) {
            px.swap(0, 2);
            if opaque {
                px[3] = 255;
            }
        }
        if BLUE_FOLDERS.with(|b| b.get()) && std::path::Path::new(path).is_dir() {
            for px in data.chunks_exact_mut(4) {
                yellow_to_blue(px);
            }
        }

        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&data, width as u32, height as u32, image::ExtendedColorType::Rgba8)
            .ok()?;
        Some(png)
    }
}

/// Turns a yellow pixel (RGBA) of the folder of Windows into the blue of the Finder: the hue
/// moves, the saturation and the brightness stay, so the shades of the folder are kept
#[cfg(target_os = "windows")]
fn yellow_to_blue(px: &mut [u8]) {
    let (r, g, b) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if max <= 0.0 || delta / max < 0.2 {
        return; // grey, white or transparent: nothing to color
    }
    let hue = if max == r {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    if !(20.0..=70.0).contains(&hue) {
        return;
    }
    // yellow (45) to the blue of the Finder (about 208), with a little of the spread kept
    let hue = 208.0 + (hue - 45.0) * 0.3;
    let sat = (delta / max * 1.15).min(1.0);
    let h = hue / 60.0;
    let c = max * sat;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = max - c;
    px[0] = ((r + m) * 255.0).round() as u8;
    px[1] = ((g + m) * 255.0).round() as u8;
    px[2] = ((b + m) * 255.0).round() as u8;
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn native_icon_png(_path: &str, _pixels: u32) -> Option<Vec<u8>> {
    None
}

/// The path made absolute: the system gives the generic icon of a document to a path it cannot find, and a relative
/// path (a tree rooted at ".") is not found from the process it runs in
fn absolute(path: &str) -> String {
    std::path::absolute(path).map_or_else(|_| path.to_string(), |p| p.to_string_lossy().into_owned())
}

/// The uri of the native icon of a file, made once per path and size, None if the platform has none
pub fn icon_uri(ctx: &egui::Context, path: &str, size: f32) -> Option<String> {
    if let Some(uri) = extension_icon_uri(ctx, std::path::Path::new(path)) {
        return Some(uri);
    }
    let pixels = (size * ctx.pixels_per_point()).round().clamp(8.0, 1024.0) as u32;
    let blue = BLUE_FOLDERS.with(|b| b.get());
    let key = (path.to_string(), pixels, blue);

    ICONS.with_borrow_mut(|icons| {
        icons
            .entry(key)
            .or_insert_with(|| {
                let png = native_icon_png(&absolute(path), pixels)?;
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (path, pixels, blue).hash(&mut hasher);
                let uri = format!("bytes://file-icon-{:016x}.png", hasher.finish());
                ctx.include_bytes(uri.clone(), png);
                Some(uri)
            })
            .clone()
    })
}

thread_local! {
    /// the first file seen of each extension: its icon is the one of every file of that extension
    static TYPE_ICONS: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
}

/// The icon of an item of a listing. The system draws one icon per path, which is slow (a few
/// milliseconds each, on the thread of the window): the files whose icon only depends on their
/// type share the icon of the first one seen of their extension, so a folder of a thousand files
/// makes a few requests, not a thousand. Folders, files without an extension and the files whose
/// icon is their own (programs, shortcuts, icons) are asked one by one
pub fn entry_icon_uri(ctx: &egui::Context, path: &std::path::Path, is_dir: bool, size: f32) -> Option<String> {
    if !is_dir {
        if let Some(uri) = extension_icon_uri(ctx, path) {
            return Some(uri);
        }
    }
    let own = ["exe", "lnk", "ico", "cur", "ani", "msi", "scr", "url", "app", "icns"];
    let shared = if is_dir {
        None
    } else {
        path.extension().map(|x| x.to_string_lossy().to_lowercase()).filter(|x| !own.contains(&x.as_str()))
    };
    let key = match shared {
        Some(ext) => TYPE_ICONS.with(|t| t.borrow_mut().entry(ext).or_insert_with(|| path.to_string_lossy().into_owned()).clone()),
        None => path.to_string_lossy().into_owned(),
    };
    icon_uri(ctx, &key, size)
}

/// An SVG file with its stroke color (and the `currentColor` of its paths) replaced by an RGBA color: the alpha
/// becomes a `stroke-opacity`. The result is a `bytes://` image whose uri holds the color, so it is loaded once
/// for each color. None when the source is not a readable SVG file (the caller then draws the source as it is).
pub fn svg_with_stroke(source: &str, color: egui::Color32) -> Option<egui::ImageSource<'static>> {
    use std::hash::{Hash, Hasher};
    let path = source.strip_prefix("file://").unwrap_or(source);
    if !path.to_ascii_lowercase().ends_with(".svg") {
        return None;
    }
    let text = std::fs::read_to_string(absolute(path)).ok()?;
    let [r, g, b, a] = color.to_srgba_unmultiplied();
    let hex = format!("#{r:02x}{g:02x}{b:02x}");
    let opacity = f32::from(a) / 255.0;

    // stroke="..." attributes (except none and url(...)), then the currentColor left
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text.as_str();
    while let Some(i) = rest.find("stroke=\"") {
        let (head, tail) = rest.split_at(i + 8);
        out.push_str(head);
        let end = tail.find('"').unwrap_or(tail.len());
        let value = tail[..end].trim();
        if value == "none" || value.starts_with("url(") {
            out.push_str(value);
        } else {
            out.push_str(&hex);
            out.push_str(&format!("\" stroke-opacity=\"{opacity:.3}"));
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    let out = out.replace("currentColor", &hex);
    // a svg that draws with the default stroke of its root gets one
    let out = if text.contains("stroke=") { out } else { out.replacen("<svg", &format!("<svg stroke=\"{hex}\" stroke-opacity=\"{opacity:.3}\""), 1) };

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (path, r, g, b, a).hash(&mut hasher);
    Some(egui::ImageSource::Bytes {
        uri: format!("bytes://stroke-{:016x}.svg", hasher.finish()).into(),
        bytes: out.into_bytes().into(),
    })
}

/// The small SVG marks of the interface (`assets/icons`, white strokes tinted at the drawing): used where a glyph of
/// the text ("✉", "📅", "⚠") would depend on the fonts
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glyph {
    Mail,
    External,
    Phone,
    Calendar,
    Alert,
    Lock,
    Pin,
    Search,
    Check,
    Folder,
    Document,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    Note,
    Drive,
    FolderUp,
    Group,
    Formula,
    Info,
}

impl Glyph {
    fn source(self) -> (&'static str, &'static [u8]) {
        match self {
            Glyph::Mail => ("bytes://glyph/mail.svg", include_bytes!("../../../assets/icons/mail.svg")),
            Glyph::External => ("bytes://glyph/external-link.svg", include_bytes!("../../../assets/icons/external-link.svg")),
            Glyph::Phone => ("bytes://glyph/phone.svg", include_bytes!("../../../assets/icons/phone.svg")),
            Glyph::Calendar => ("bytes://glyph/calendar.svg", include_bytes!("../../../assets/icons/calendar.svg")),
            Glyph::Alert => ("bytes://glyph/alert.svg", include_bytes!("../../../assets/icons/alert.svg")),
            Glyph::Lock => ("bytes://glyph/lock.svg", include_bytes!("../../../assets/icons/lock.svg")),
            Glyph::Pin => ("bytes://glyph/pin.svg", include_bytes!("../../../assets/icons/pin.svg")),
            Glyph::Search => ("bytes://glyph/search.svg", include_bytes!("../../../assets/icons/search.svg")),
            Glyph::Check => ("bytes://glyph/check.svg", include_bytes!("../../../assets/icons/check.svg")),
            Glyph::Folder => ("bytes://glyph/folder.svg", include_bytes!("../../../assets/icons/folder.svg")),
            Glyph::Document => ("bytes://glyph/document.svg", include_bytes!("../../../assets/icons/document.svg")),
            Glyph::ChevronLeft => ("bytes://glyph/chevron-left.svg", include_bytes!("../../../assets/icons/chevron-left.svg")),
            Glyph::ChevronRight => ("bytes://glyph/chevron-right.svg", include_bytes!("../../../assets/icons/chevron-right.svg")),
            Glyph::ChevronDown => ("bytes://glyph/chevron-down.svg", include_bytes!("../../../assets/icons/chevron-down.svg")),
            Glyph::Note => ("bytes://glyph/markdown.svg", include_bytes!("../../../assets/icons/markdown.svg")),
            Glyph::Drive => ("bytes://glyph/drive.svg", include_bytes!("../../../assets/icons/drive.svg")),
            Glyph::FolderUp => ("bytes://glyph/folder-up.svg", include_bytes!("../../../assets/icons/folder-up.svg")),
            Glyph::Group => ("bytes://glyph/group.svg", include_bytes!("../../../assets/icons/group.svg")),
            Glyph::Info => ("bytes://glyph/info.svg", include_bytes!("../../../assets/icons/info.svg")),
            Glyph::Formula => ("bytes://glyph/formula.svg", include_bytes!("../../../assets/icons/formula.svg")),
        }
    }

    /// The image, square of `size` points, drawn in `tint`
    pub fn image(self, tint: egui::Color32, size: f32) -> egui::Image<'static> {
        let (uri, bytes) = self.source();
        egui::Image::from_bytes(uri, bytes).tint(tint).fit_to_exact_size(egui::vec2(size, size))
    }
}

const CLOSE_ICON: &[u8] = include_bytes!("../../../assets/icons/close.svg");

/// A small flat button with a cross (`assets/icons/close.svg`, tinted like the text): to remove a line, a criterion, a
/// root. The glyph "✕" is missing in some fonts, the SVG is always drawn. Chain `on_hover_text` for the tip.
pub fn close_button(ui: &mut egui::Ui) -> egui::Response {
    let side = (ui.spacing().interact_size.y * 0.85).round();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    let v = ui.visuals();
    if response.hovered() || response.has_focus() {
        let radius = f32::from(v.widgets.hovered.corner_radius.nw).min(side / 2.0);
        ui.painter().rect_filled(rect, radius, v.widgets.hovered.weak_bg_fill);
    }
    let tint = if response.hovered() { v.strong_text_color() } else { v.text_color().gamma_multiply(0.75) };
    egui::Image::from_bytes("bytes://glyph/close.svg", CLOSE_ICON).tint(tint).fit_to_exact_size(egui::vec2(side * 0.6, side * 0.6)).paint_at(ui, egui::Rect::from_center_size(rect.center(), egui::vec2(side * 0.6, side * 0.6)));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
