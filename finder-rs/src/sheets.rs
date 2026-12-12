//! The style sheets of `assets/style_sheets`: the tokens of the sheet go to the
//! framework (`finder_shell::sheet::apply_sheet`), and its "app" section is what the app reads for its own look
//! (the strokes of the boxes, the roundings, the fills under the mouse, the dialogs, the glass, the terminals)
//! through [`stroke`], [`color`], [`number`] and [`select_fill`], with the defaults of the app.
//!
//! Where the sheets are: a folder `style_sheets` next to the executable, `Contents/Resources/style_sheets` in the
//! macOS bundle, `FINDER_SHEETS` if set, `assets/style_sheets` of the repository the app was built in. Without
//! any of them the sheets that were in the repository at build time are embedded in the executable.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use eframe::egui::{self, Color32};
use finder_shell::sheet::{self, StyleSheet};
use serde_json::Value;

/// The sheets of the repository, for an executable that is run without their folder
const EMBEDDED: [(&str, &str); 5] = [
    ("contraste", include_str!("../../assets/style_sheets/contraste.json")),
    ("finder", include_str!("../../assets/style_sheets/finder.json")),
    ("jour-nuit", include_str!("../../assets/style_sheets/jour-nuit.json")),
    ("ocean", include_str!("../../assets/style_sheets/ocean.json")),
    ("papier", include_str!("../../assets/style_sheets/papier.json")),
];

/// The folder of the sheets, if one is found
pub fn folder() -> Option<PathBuf> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Some(dir) = std::env::var_os("FINDER_SHEETS") {
                candidates.push(PathBuf::from(dir));
            }
            if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
                candidates.push(exe_dir.join("style_sheets"));
                candidates.push(exe_dir.join("../Resources/style_sheets"));
            }
            candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../assets/style_sheets"));
            candidates.into_iter().find(|d| d.is_dir())
        })
        .clone()
}

/// The names of the sheets, sorted
pub fn names() -> Vec<String> {
    let found = folder().map(sheet::list).unwrap_or_default();
    if found.is_empty() {
        EMBEDDED.iter().map(|(n, _)| n.to_string()).collect()
    } else {
        found
    }
}

static CACHE: OnceLock<Mutex<HashMap<String, Option<Arc<StyleSheet>>>>> = OnceLock::new();

/// A sheet by its name (read once), None when it is missing or not valid
fn load(name: &str) -> Option<Arc<StyleSheet>> {
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .entry(name.to_owned())
        .or_insert_with(|| {
            let from_folder = folder().map(|d| d.join(format!("{name}.json"))).filter(|p| p.is_file());
            let sheet = match from_folder {
                Some(path) => StyleSheet::load(&path),
                None => EMBEDDED.iter().find(|(n, _)| *n == name).map(|(_, text)| StyleSheet::parse(text)).unwrap_or_else(|| Err("unknown sheet".into())),
            };
            match sheet {
                Ok(s) => Some(Arc::new(s)),
                Err(e) => {
                    eprintln!("style sheet {name}: {e}");
                    None
                }
            }
        })
        .clone()
}

/// Forgets what was read of a sheet, so that it is read again (after the app wrote it)
pub fn forget(name: &str) {
    if let Some(cache) = CACHE.get() {
        cache.lock().unwrap_or_else(|e| e.into_inner()).remove(name);
    }
}

static CURRENT: Mutex<Option<Arc<StyleSheet>>> = Mutex::new(None);

/// The sheet the app is drawn with: "" is none
pub fn set_current(name: &str) {
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = if name.is_empty() { None } else { load(name) };
}

/// When the file of a sheet was last written (None: no such file, e.g. an embedded sheet)
pub fn modified(name: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(folder()?.join(format!("{name}.json"))).and_then(|m| m.modified()).ok()
}

pub fn current() -> Option<Arc<StyleSheet>> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Gives the tokens of the current sheet to the framework (after the accent and the glass are set in the
/// styles of both themes). The tokens of a previous sheet are forgotten, also when there is none now.
pub fn apply(ctx: &egui::Context) {
    match current() {
        Some(s) => {
            for path in sheet::apply_sheet(ctx, &s) {
                eprintln!("style sheet {}: unknown or invalid token {path}", s.name);
            }
        }
        None => sheet::reset_tokens(),
    }
}

/// A value of the "app" section of the current sheet for a theme
fn value(name: &str, dark: bool) -> Option<Value> {
    current().and_then(|s| sheet::app_value(&s, dark, name))
}

/// A stroke of the look of the app: (width, color), none without a sheet
pub fn stroke(name: &str, dark: bool) -> (f32, Color32) {
    value(name, dark).and_then(|v| sheet::stroke(&v).ok()).map(|s| (s.width, s.color)).unwrap_or((0.0, Color32::TRANSPARENT))
}

/// A color of the look of the app, as the sheet gives it (None without one)
pub fn color(name: &str, dark: bool) -> Option<Color32> {
    value(name, dark).and_then(|v| sheet::color(&v).ok())
}

/// A number of the look of the app: a rounding, a margin, a gap, a glass level, a blur (None when the sheet has none)
pub fn try_number(name: &str, dark: bool) -> Option<f32> {
    value(name, dark).and_then(|v| v.as_f64()).map(|v| v as f32)
}


/// A number of the look of the app, 0 when the sheet has none
pub fn number(name: &str, dark: bool) -> f32 {
    try_number(name, dark).unwrap_or(0.0)
}

/// The fill of an item picked or dragged over: the one of the sheet, else the accent at 25 %
pub fn select_fill(accent: Color32, dark: bool) -> Color32 {
    USER_SELECT.lock().unwrap_or_else(|e| e.into_inner())[usize::from(dark)]
        .or_else(|| color("select_fill", dark)).unwrap_or(Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 0x40))
}

/// The fill of the selected rows that the user chose, by theme (light, dark): it comes before the sheet
static USER_SELECT: std::sync::Mutex<[Option<Color32>; 2]> = std::sync::Mutex::new([None; 2]);

pub fn set_user_select(dark: bool, fill: Option<Color32>) {
    USER_SELECT.lock().unwrap_or_else(|e| e.into_inner())[usize::from(dark)] = fill;
}

/// The fill of the dialogs, the one of the sheet (None without one)
pub fn dialog_fill(dark: bool) -> Option<Color32> {
    color("dialog_fill", dark)
}

/// The colors of the terminals (light, dark) that the sheet gives under "terminal", None for the default ones
#[cfg(feature = "terminal")]
pub fn terminal(dark: bool) -> Option<Value> {
    value("terminal", dark).filter(Value::is_object)
}

/// The fill a region of the window takes from the sheet (`layout.<region>.sheet`, then `layout.sheet`)
pub fn layout_sheet(region: &str, dark: bool) -> Option<Color32> {
    // the rules of the region (what the user chose in the Appearance panel) come before the tokens of the sheet
    finder_shell::layout::resolve_for(region, Some(dark)).sheet_set(dark)
}

#[cfg(test)]
mod tests {
    use super::*;
    use finder_style::contrast::worst_over_any;
    use finder_style::style;

    /// The texts of the window against the surfaces they are drawn on, for a sheet and a theme: the worst contrast
    /// whatever is behind the window (a black or a white desktop, a picture), as `(what, ratio, least asked)`
    fn contrasts(name: &str, dark: bool) -> Vec<(String, f32, f32)> {
        set_current(name);
        style::set_text_floor(try_number("glass_floor", dark).unwrap_or(style::DEFAULT_TEXT_FLOOR));
        let levels = style::GlassLevels {
            scale: try_number("glass_opacity", dark).unwrap_or(1.0),
            central: try_number("glass_central", dark),
            dock: try_number("glass_dock", dark),
            sidebar: try_number("glass_sidebar", dark),
            bars: try_number("glass_bars", dark),
            ..style::GlassLevels::DEFAULT
        };
        if let Ok(mut state) = style::THEME.lock() {
            *state = style::ThemeState { accent: Some(style::DEFAULT_ACCENT), glass: Some(style::GlassMode::Full), levels, tint: None };
        }
        let ctx = egui::Context::default();
        let theme = if dark { egui::Theme::Dark } else { egui::Theme::Light };
        for t in [egui::Theme::Light, egui::Theme::Dark] {
            let mut s = style::default_style(t);
            style::modern_glass_style(&mut s, None, style::DEFAULT_ACCENT, style::GlassMode::Full, levels);
            ctx.set_style_of(t, s);
        }
        apply(&ctx);
        let visuals = ctx.style_of(theme).visuals.clone();
        let mut out = vec![];
        for region in ["sidebar", "topbar", "bottombar", "central", "dock"] {
            let surface = match region {
                "sidebar" | "topbar" | "bottombar" => finder_shell::layout::resolve_for(region, Some(dark)).sheet_fill(&visuals),
                _ => crate::app::region_fill(style::Layer::Active, region, &visuals),
            };
            out.push((format!("{region}: texte"), worst_over_any(visuals.text_color(), surface), 4.5));
            out.push((format!("{region}: texte secondaire"), worst_over_any(visuals.weak_text_color(), surface), 3.0));
        }
        out
    }

    /// Every sheet keeps its texts readable over any desktop: 4.5:1 for the text, 3:1 for the weak text (WCAG AA
    /// and its large-text level), on every surface that holds text, in both themes
    #[test]
    fn every_sheet_keeps_its_texts_readable_over_any_background() {
        let mut failures = vec![];
        for (name, _) in EMBEDDED {
            for dark in [false, true] {
                for (what, ratio, least) in contrasts(name, dark) {
                    if ratio < least {
                        failures.push(format!("{name} {}: {what} {ratio:.2} < {least}", if dark { "sombre" } else { "clair" }));
                    }
                }
            }
        }
        set_current("");
        style::set_text_floor(style::DEFAULT_TEXT_FLOOR);
        assert!(failures.is_empty(), "contrastes insuffisants :\n{}", failures.join("\n"));
    }
}
