//! Reading HEIC / HEIF pictures (the feature `heic`): an image loader for egui that decodes the file in a thread
//! with the pure Rust decoder `zune-heic` (no C library). Registered after the loaders of `egui_extras`, it makes
//! every `file://….heic` uri an image: the thumbnails of the icon view, the viewer, the preview, the notes.
//!
//! The picture is brought down to `MAX_SIDE` pixels (a photo of 12 million pixels is 48 MB as a texture), at most
//! `MAX_THREADS` files are decoded at the same time, the others wait for a free thread. The rotation of the camera
//! (`irot`, Exif) is not applied.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::load::{ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint};
use eframe::egui::{self, ColorImage};

/// The extensions read
pub const EXTENSIONS: [&str; 2] = ["heic", "heif"];
const MAX_SIDE: u32 = 2048;
const MAX_THREADS: usize = 2;

pub fn is_heic(path: &Path) -> bool {
    path.extension().is_some_and(|x| EXTENSIONS.iter().any(|e| x.eq_ignore_ascii_case(e)))
}

enum Slot {
    Loading,
    Ready(Arc<ColorImage>),
    Failed(String),
}

#[derive(Default)]
struct HeicLoader {
    slots: Arc<Mutex<HashMap<String, Slot>>>,
    busy: Arc<AtomicUsize>,
}

/// Registers the loader of the HEIC pictures
pub fn install(ctx: &egui::Context) {
    ctx.add_image_loader(Arc::new(HeicLoader::default()));
    finder_widgets::thumbnails::set_extra_pictures(&EXTENSIONS);
}

/// The path of a `file://` uri
fn path_of(uri: &str) -> Option<&Path> {
    let rest = uri.strip_prefix("file://")?;
    // `file:///C:/dir` on Windows
    let rest = if cfg!(windows) { rest.strip_prefix('/').unwrap_or(rest) } else { rest };
    let path = Path::new(rest);
    is_heic(path).then_some(path)
}

/// The picture of a file: decoded, then brought down to `MAX_SIDE`
pub fn decode(path: &Path) -> Result<ColorImage, String> {
    use zune_heic::zune_core::bytestream::ZCursor;
    use zune_heic::zune_core::colorspace::ColorSpace;
    use zune_heic::zune_core::options::DecoderOptions;
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let options = DecoderOptions::default().hvec_set_use_videotoolbox(false);
    let mut decoder = zune_heic::HeifDecoder::new_with_options(ZCursor::new(&data), options);
    let pixels = decoder.decode().map_err(|e| format!("{e:?}"))?;
    let (Some(w), Some(h), Some(space)) = (decoder.width(), decoder.height(), decoder.colorspace()) else {
        return Err("no size".into());
    };
    let rgba: Vec<u8> = match space {
        ColorSpace::RGB => pixels.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        ColorSpace::RGBA => pixels,
        ColorSpace::Luma => pixels.iter().flat_map(|&l| [l, l, l, 255]).collect(),
        ColorSpace::LumaA => pixels.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        other => return Err(format!("colors not read: {other:?}")),
    };
    let image = image::RgbaImage::from_raw(w as u32, h as u32, rgba).ok_or("bad size")?;
    let image = if w.max(h) as u32 > MAX_SIDE {
        let scale = MAX_SIDE as f32 / w.max(h) as f32;
        image::imageops::resize(&image, ((w as f32 * scale) as u32).max(1), ((h as f32 * scale) as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        image
    };
    Ok(ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image.as_raw()))
}

impl ImageLoader for HeicLoader {
    fn id(&self) -> &str {
        concat!(module_path!(), "::HeicLoader")
    }

    fn load(&self, ctx: &egui::Context, uri: &str, _size: SizeHint) -> ImageLoadResult {
        let Some(path) = path_of(uri) else { return Err(LoadError::NotSupported) };
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        match slots.get(uri) {
            Some(Slot::Ready(image)) => return Ok(ImagePoll::Ready { image: image.clone() }),
            Some(Slot::Failed(why)) => return Err(LoadError::Loading(why.clone())),
            Some(Slot::Loading) => return Ok(ImagePoll::Pending { size: None }),
            None => {}
        }
        if self.busy.load(Ordering::Relaxed) >= MAX_THREADS {
            // the others wait for a free thread; asked again soon
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
            return Ok(ImagePoll::Pending { size: None });
        }
        slots.insert(uri.to_owned(), Slot::Loading);
        drop(slots);
        self.busy.fetch_add(1, Ordering::Relaxed);
        let (slots, busy, ctx, uri, path) = (self.slots.clone(), self.busy.clone(), ctx.clone(), uri.to_owned(), path.to_path_buf());
        let spawned = std::thread::Builder::new().name("heic".into()).spawn({
            let (slots, busy, ctx, uri) = (slots.clone(), busy.clone(), ctx.clone(), uri.clone());
            move || {
                let slot = match decode(&path) {
                    Ok(image) => Slot::Ready(Arc::new(image)),
                    Err(why) => Slot::Failed(why),
                };
                slots.lock().unwrap_or_else(|e| e.into_inner()).insert(uri, slot);
                busy.fetch_sub(1, Ordering::Relaxed);
                ctx.request_repaint();
            }
        });
        if spawned.is_err() {
            busy.fetch_sub(1, Ordering::Relaxed);
            slots.lock().unwrap_or_else(|e| e.into_inner()).insert(uri, Slot::Failed("no thread".into()));
        }
        Ok(ImagePoll::Pending { size: None })
    }

    fn forget(&self, uri: &str) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).remove(uri);
    }

    fn forget_all(&self) {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn byte_size(&self) -> usize {
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).values().map(|s| if let Slot::Ready(i) = s { i.pixels().len() * 4 } else { 0 }).sum()
    }

    fn has_pending(&self) -> bool {
        self.busy.load(Ordering::Relaxed) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_and_the_uri_say_whether_it_is_a_heic() {
        assert!(is_heic(Path::new("/a/IMG_0001.HEIC")));
        assert!(is_heic(Path::new("b.heif")));
        assert!(!is_heic(Path::new("c.png")));
        assert!(path_of("file:///a/b.heic").is_some() || cfg!(windows));
        assert!(path_of("file:///a/b.png").is_none());
        assert!(path_of("bytes://x.heic").is_none());
    }

    #[test]
    fn a_heic_file_is_decoded_to_its_size_and_colors() {
        // a gradient of 256 x 192 pixels made by the system (red grows to the right, green downwards, blue is 128)
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/gradient.heic");
        let image = decode(&path).expect("decoded");
        assert_eq!(image.resolution(), [256, 192]);
        let at = |x: usize, y: usize| image.pixels()[y * 256 + x];
        assert!(at(0, 0).r() < 12 && at(0, 0).g() < 12, "{:?}", at(0, 0));
        assert!(at(255, 0).r() > 240 && at(255, 0).g() < 12, "{:?}", at(255, 0));
        assert!(at(0, 191).g() > 240, "{:?}", at(0, 191));
        assert!((at(100, 100).b() as i32 - 128).abs() < 12);
    }

    #[test]
    fn a_file_that_is_not_a_picture_gives_an_error() {
        let dir = std::env::temp_dir().join("finder-rs-heic-test");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("broken.heic");
        std::fs::write(&file, b"not a heic").unwrap();
        assert!(decode(&file).is_err());
        assert!(decode(&dir.join("missing.heic")).is_err());
    }
}
