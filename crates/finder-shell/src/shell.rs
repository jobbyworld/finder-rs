//! The shell of a quick app with one look: a sidebar as tall as the window made of a top bar, a body and a bottom
//! bar, then a body column made of a top bar, a body (a dock) and a bottom bar; the bars are `macbar`s (three slots:
//! left, a center that is really centered, right), and the background of a top bar moves the window.
//!
//! The look of the shell is given by the style tokens `shell.*` (see [`set_token`]): the chrome of the window, the
//! place of the window buttons, the background (a native backdrop or a picture) and its effects. A value is looked up
//! in this order ([`resolve`]):
//!
//! 1. the values of the user ([`set_user`]): what the user chose in the app,
//!    kept between two runs by `macshell_state` / `macshell_restore`;
//! 2. the call (`macshell(blur=...)`): the values the app gives at every frame, its defaults;
//! 3. the rules of the shell ([`set_rules`]);
//! 4. the tokens of the theme (`Context.set_style_tokens`, a style sheet);
//! 5. the defaults.
//!
//! [`effective`] gives the values resolved with the last call, what the shell shows.
//!
//! From Rust:
//!
//! ```ignore
//! let shell = finder_shell::shell::resolve(&ShellTokens::default(), ui.visuals().dark_mode);
//! finder_shell::shell::macbar(ui, egui::Id::unique("toolbar"), &BarOptions { drag: true, ..Default::default() },
//!     Some(&mut |ui: &mut egui::Ui| { ui.button("Back"); }),
//!     Some(&mut |ui: &mut egui::Ui| { ui.strong("Title"); }),
//!     None);
//! ```

use std::sync::Mutex;

use egui::{Align, Color32, Id, Layout, Rect, Sense, Ui, UiBuilder, Vec2, ViewportCommand};
use serde_json::Value;

use crate::sheet;

/// Who draws the frame of the window
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Chrome {
    /// the title bar and the frame of the system
    #[default]
    System,
    /// the app draws the whole window: no title bar of the system (on macOS the content goes under a transparent
    /// title bar and the window buttons of the system stay), the top bars move the window, its edges resize it
    Custom,
}

impl Chrome {
    pub fn parse(name: &str) -> Option<Chrome> {
        match name {
            "system" => Some(Chrome::System),
            "custom" => Some(Chrome::Custom),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Chrome::System => "system",
            Chrome::Custom => "custom",
        }
    }
}

/// The names of the native backdrops
pub const BACKDROPS: [&str; 13] = [
    "mica",
    "mica_light",
    "mica_dark",
    "tabbed",
    "tabbed_light",
    "tabbed_dark",
    "acrylic",
    "acrylic_light",
    "acrylic_dark",
    "blur",
    "vibrancy",
    "liquid_glass",
    "liquid_glass_clear",
];

/// The native backdrop of the platform, for `shell.background = "backdrop"`: liquid glass on macOS 26 and newer,
/// vibrancy on an older macOS, mica on Windows, none elsewhere
pub fn platform_backdrop() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some(if macos_major() >= 26 { "liquid_glass" } else { "vibrancy" })
    } else if cfg!(windows) {
        Some("mica")
    } else {
        None
    }
}

/// The major version of macOS (`kern.osproductversion`), 0 when it cannot be read or elsewhere
pub fn macos_major() -> u32 {
    #[cfg(target_os = "macos")]
    {
        static MAJOR: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *MAJOR.get_or_init(|| {
            unsafe extern "C" {
                fn sysctlbyname(name: *const std::ffi::c_char, oldp: *mut std::ffi::c_void, oldlenp: *mut usize, newp: *mut std::ffi::c_void, newlen: usize) -> std::ffi::c_int;
            }
            let mut buffer = [0u8; 32];
            let mut len = buffer.len();
            let ok = unsafe { sysctlbyname(c"kern.osproductversion".as_ptr(), buffer.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) } == 0;
            let text = if ok { String::from_utf8_lossy(&buffer[..len.min(buffer.len())]).trim_end_matches('\0').to_string() } else { String::new() };
            text.split('.').next().and_then(|m| m.parse().ok()).unwrap_or(0)
        })
    }
    #[cfg(not(target_os = "macos"))]
    0
}

/// What is behind the content of the window
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Background {
    /// the shell does not change the background
    #[default]
    None,
    /// a native backdrop, one of [`BACKDROPS`]
    Backdrop(String),
    /// a picture: a path or a `file://` uri
    Image(String),
}

impl Background {
    /// `"none"` or `""`, `"backdrop"` (the one of the platform), the name of a backdrop, else the path of a picture
    pub fn parse(text: &str) -> Background {
        let text = text.trim();
        match text {
            "" | "none" => Background::None,
            "backdrop" => platform_backdrop().map_or(Background::None, |b| Background::Backdrop(b.to_string())),
            name if BACKDROPS.contains(&name) => Background::Backdrop(name.to_string()),
            path => Background::Image(path.to_string()),
        }
    }

    /// The text that [`Background::parse`] reads back, None for no background
    pub fn text(&self) -> Option<&str> {
        match self {
            Background::None => None,
            Background::Backdrop(name) => Some(name),
            Background::Image(path) => Some(path),
        }
    }
}

/// A value with one form for the light theme and one for the dark theme
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Themed<T> {
    pub light: T,
    pub dark: T,
}

impl<T: Copy> Themed<T> {
    pub fn same(value: T) -> Themed<T> {
        Themed { light: value, dark: value }
    }

    pub fn pick(&self, dark: bool) -> T {
        if dark {
            self.dark
        } else {
            self.light
        }
    }
}

/// The values of the shell at one level (the call, the rules, the tokens of a theme). None is not given here.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ShellTokens {
    pub chrome: Option<Chrome>,
    pub controls_offset: Option<Vec2>,
    pub controls_size: Option<f32>,
    pub controls_gap: Option<f32>,
    pub background: Option<Background>,
    pub bar_height: Option<f32>,
    pub tint: Option<Themed<Color32>>,
    pub opacity: Option<f32>,
    pub blur: Option<f32>,
    pub luminance: Option<Themed<f32>>,
    pub contrast: Option<Themed<f32>>,
    pub saturation: Option<Themed<f32>>,
    pub transparency: Option<f32>,
    pub window_shadow: Option<bool>,
}

/// The fields of the shell, as the paths of the tokens after `shell.`, and the keys of the rules (`controls_offset`, `tint`...)
pub const FIELDS: [(&str, &str); 14] = [
    ("chrome", "chrome"),
    ("controls.offset", "controls_offset"),
    ("controls.size", "controls_size"),
    ("controls.gap", "controls_gap"),
    ("background", "background"),
    ("bar_height", "bar_height"),
    ("effect.tint", "tint"),
    ("effect.opacity", "opacity"),
    ("effect.blur", "blur"),
    ("effect.luminance", "luminance"),
    ("effect.contrast", "contrast"),
    ("effect.saturation", "saturation"),
    ("effect.transparency", "transparency"),
    ("window_shadow", "window_shadow"),
];

/// The path of a field (`controls.offset`) from the name of its keyword argument (`controls_offset`)
pub fn field_of_key(name: &str) -> Option<&'static str> {
    FIELDS.iter().find(|(_, kw)| *kw == name).map(|(path, _)| *path)
}

fn number(value: &Value) -> Result<f32, String> {
    value.as_f64().map(|v| v as f32).ok_or_else(|| format!("expected a number, got {value}"))
}

/// A number, or a pair `[light, dark]`
fn themed_number(value: &Value) -> Result<Themed<f32>, String> {
    match value {
        Value::Array(items) if items.len() == 2 => Ok(Themed { light: number(&items[0])?, dark: number(&items[1])? }),
        _ => number(value).map(Themed::same).map_err(|_| format!("expected a number or a pair (light, dark), got {value}")),
    }
}

/// A color, or a pair `[light color, dark color]` (a color is never an array of two items)
fn themed_color(value: &Value) -> Result<Themed<Color32>, String> {
    match value {
        Value::Array(items) if items.len() == 2 => Ok(Themed { light: sheet::color(&items[0])?, dark: sheet::color(&items[1])? }),
        _ => sheet::color(value).map(Themed::same),
    }
}

impl ShellTokens {
    /// Sets one field by its path (`chrome`, `controls.offset`, `effect.tint`...; see [`FIELDS`]); null forgets it.
    /// Ok(false) when the path is not known, Err when the value is not valid.
    pub fn set(&mut self, path: &str, value: &Value) -> Result<bool, String> {
        let null = value.is_null();
        macro_rules! put {
            ($field:ident, $parse:expr) => {
                self.$field = if null { None } else { Some($parse?) }
            };
        }
        match path {
            "chrome" => put!(
                chrome,
                value
                    .as_str()
                    .and_then(Chrome::parse)
                    .ok_or_else(|| format!("shell.chrome is \"system\" or \"custom\", got {value}"))
            ),
            "controls.offset" => put!(
                controls_offset,
                match value.as_array().map(Vec::as_slice) {
                    Some([x, y]) => Ok(egui::vec2(number(x)?, number(y)?)),
                    _ => Err(format!("shell.controls.offset is (x, y), got {value}")),
                }
            ),
            "controls.size" => put!(controls_size, number(value)),
            "controls.gap" => put!(controls_gap, number(value)),
            "background" => put!(
                background,
                value.as_str().map(Background::parse).ok_or_else(|| format!("shell.background is a text, got {value}"))
            ),
            "bar_height" => put!(bar_height, number(value)),
            "effect.tint" => put!(tint, themed_color(value)),
            "effect.opacity" => put!(opacity, number(value)),
            "effect.blur" => put!(blur, number(value)),
            "effect.luminance" => put!(luminance, themed_number(value)),
            "effect.contrast" => put!(contrast, themed_number(value)),
            "effect.saturation" => put!(saturation, themed_number(value)),
            "effect.transparency" => put!(transparency, number(value)),
            "window_shadow" => put!(
                window_shadow,
                value.as_bool().ok_or_else(|| format!("shell.window_shadow is true or false, got {value}"))
            ),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The value of one field by its path (see [`FIELDS`]), in the JSON form [`ShellTokens::set`] reads back;
    /// None when it is not given here
    pub fn get(&self, path: &str) -> Option<Value> {
        let n = |x: f32| Value::from(short(x));
        let themed_number = |t: &Themed<f32>| if t.light == t.dark { n(t.light) } else { Value::Array(vec![n(t.light), n(t.dark)]) };
        match path {
            "chrome" => self.chrome.map(|c| Value::from(c.name())),
            "controls.offset" => self.controls_offset.map(|o| Value::Array(vec![n(o.x), n(o.y)])),
            "controls.size" => self.controls_size.map(n),
            "controls.gap" => self.controls_gap.map(n),
            "background" => self.background.as_ref().map(|b| Value::from(b.text().unwrap_or("none"))),
            "bar_height" => self.bar_height.map(n),
            "effect.tint" => self.tint.map(|t| {
                if t.light == t.dark {
                    Value::from(t.light.to_hex())
                } else {
                    serde_json::json!([t.light.to_hex(), t.dark.to_hex()])
                }
            }),
            "effect.opacity" => self.opacity.map(n),
            "effect.blur" => self.blur.map(n),
            "effect.luminance" => self.luminance.as_ref().map(themed_number),
            "effect.contrast" => self.contrast.as_ref().map(themed_number),
            "effect.saturation" => self.saturation.as_ref().map(themed_number),
            "effect.transparency" => self.transparency.map(n),
            "window_shadow" => self.window_shadow.map(Value::from),
            _ => None,
        }
    }

    /// The fields given here, by the name of their keyword argument (`controls_offset`, `tint`...), in their JSON
    /// form: what `macshell_state` saves of the values of the user
    pub fn to_keys(&self) -> serde_json::Map<String, Value> {
        FIELDS.iter().filter_map(|(path, kw)| self.get(path).map(|v| (kw.to_string(), v))).collect()
    }

    /// What is given here, completed by what is given in `other`
    pub fn or(&self, other: &ShellTokens) -> ShellTokens {
        ShellTokens {
            chrome: self.chrome.or(other.chrome),
            controls_offset: self.controls_offset.or(other.controls_offset),
            controls_size: self.controls_size.or(other.controls_size),
            controls_gap: self.controls_gap.or(other.controls_gap),
            background: self.background.clone().or_else(|| other.background.clone()),
            bar_height: self.bar_height.or(other.bar_height),
            tint: self.tint.or(other.tint),
            opacity: self.opacity.or(other.opacity),
            blur: self.blur.or(other.blur),
            luminance: self.luminance.or(other.luminance),
            contrast: self.contrast.or(other.contrast),
            saturation: self.saturation.or(other.saturation),
            transparency: self.transparency.or(other.transparency),
            window_shadow: self.window_shadow.or(other.window_shadow),
        }
    }
}

/// An f32 as the f64 of its shortest text (0.2, not 0.20000000298023224), for the values read back
pub fn short(x: f32) -> f64 {
    x.to_string().parse().unwrap_or(f64::from(x))
}

/// The values of the shell for one theme, all set
#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    pub chrome: Chrome,
    /// added to the place of the window buttons
    pub controls_offset: Vec2,
    /// the diameter of the drawn window buttons (custom chrome off macOS)
    pub controls_size: f32,
    /// the space between two window buttons
    pub controls_gap: f32,
    /// the offset or the gap was given: on macOS the buttons of the system are moved
    pub controls_moved: bool,
    /// the gap, when it was given (the system buttons keep their spacing otherwise)
    pub controls_gap_given: Option<f32>,
    pub background: Background,
    /// the height of the four bars
    pub bar_height: f32,
    /// a color laid over the whole window under the content, None for none
    pub tint: Option<Color32>,
    /// the opacity of the picture of the background (0 to 1)
    pub opacity: f32,
    /// the blur of the picture, or of what is behind the window (macOS) for a backdrop
    pub blur: f32,
    pub luminance: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// how much of the sheets of the boxes lets the background through (0 opaque as the rules say, 1 clear)
    pub transparency: f32,
    /// the shadow the system draws around the window (macOS)
    pub window_shadow: bool,
}

pub const DEFAULT_BAR_HEIGHT: f32 = 40.0;
pub const DEFAULT_CONTROLS_SIZE: f32 = 12.0;
pub const DEFAULT_CONTROLS_GAP: f32 = 8.0;

/// The values of the shell: the call, then the rules, then the tokens of the theme, then the defaults
pub fn resolve_with(call: &ShellTokens, rules: &ShellTokens, tokens: &ShellTokens, dark: bool) -> Shell {
    let t = call.or(rules).or(tokens);
    Shell {
        chrome: t.chrome.unwrap_or_default(),
        controls_offset: t.controls_offset.unwrap_or(Vec2::ZERO),
        controls_size: t.controls_size.unwrap_or(DEFAULT_CONTROLS_SIZE).max(6.0),
        controls_gap: t.controls_gap.unwrap_or(DEFAULT_CONTROLS_GAP).max(0.0),
        controls_moved: t.controls_offset.is_some_and(|o| o != Vec2::ZERO) || t.controls_gap.is_some(),
        controls_gap_given: t.controls_gap.map(|g| g.max(0.0)),
        background: t.background.unwrap_or_default(),
        bar_height: t.bar_height.unwrap_or(DEFAULT_BAR_HEIGHT).max(16.0),
        tint: t.tint.map(|c| c.pick(dark)).filter(|c| c.a() > 0),
        opacity: t.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
        blur: t.blur.unwrap_or(0.0).max(0.0),
        luminance: t.luminance.map_or(1.0, |v| v.pick(dark)).clamp(0.0, 4.0),
        contrast: t.contrast.map_or(1.0, |v| v.pick(dark)).clamp(0.0, 2.0),
        saturation: t.saturation.map_or(1.0, |v| v.pick(dark)).clamp(0.0, 4.0),
        transparency: t.transparency.unwrap_or(0.0).clamp(0.0, 1.0),
        window_shadow: t.window_shadow.unwrap_or(true),
    }
}

/// The values of the shell for a call: the values of the user ([`set_user`]) over the call, then the rules
/// ([`set_rules`]), the tokens of the theme ([`set_token`]) and the defaults. The call is remembered for
/// [`effective`].
pub fn resolve(call: &ShellTokens, dark: bool) -> Shell {
    *LAST_CALL.lock().unwrap_or_else(|e| e.into_inner()) = call.clone();
    resolve_stored(call, dark)
}

fn resolve_stored(call: &ShellTokens, dark: bool) -> Shell {
    let rules = rules();
    let tokens = TOKENS.lock().unwrap_or_else(|e| e.into_inner())[usize::from(dark)].clone();
    resolve_with(&user().or(call), &rules, &tokens, dark)
}

/// The values the shell shows: resolved with the last call given to [`resolve`] (none before the first one)
pub fn effective(dark: bool) -> Shell {
    let call = LAST_CALL.lock().unwrap_or_else(|e| e.into_inner()).clone();
    resolve_stored(&call, dark)
}

// ---- the stores: the tokens of each theme and the rules

static TOKENS: Mutex<[ShellTokens; 2]> = Mutex::new([const { empty() }; 2]);
static RULES: Mutex<ShellTokens> = Mutex::new(empty());
static USER: Mutex<ShellTokens> = Mutex::new(empty());
static LAST_CALL: Mutex<ShellTokens> = Mutex::new(empty());

const fn empty() -> ShellTokens {
    ShellTokens {
        chrome: None,
        controls_offset: None,
        controls_size: None,
        controls_gap: None,
        background: None,
        bar_height: None,
        tint: None,
        opacity: None,
        blur: None,
        luminance: None,
        contrast: None,
        saturation: None,
        transparency: None,
        window_shadow: None,
    }
}

/// Sets the token `shell.<path>` of a theme (called by the style sheets for the paths `shell.*`)
pub fn set_token(dark: bool, path: &str, value: &Value) -> Result<bool, String> {
    TOKENS.lock().unwrap_or_else(|e| e.into_inner())[usize::from(dark)].set(path, value)
}

/// The tokens of a theme
pub fn tokens(dark: bool) -> ShellTokens {
    TOKENS.lock().unwrap_or_else(|e| e.into_inner())[usize::from(dark)].clone()
}

/// Forgets the tokens `shell.*`
pub fn reset_tokens() {
    *TOKENS.lock().unwrap_or_else(|e| e.into_inner()) = [empty(), empty()];
}

/// Sets the rules of the shell, between the call and the tokens (`set_layout(shell=dict(...))`)
pub fn set_rules(rules: ShellTokens) {
    *RULES.lock().unwrap_or_else(|e| e.into_inner()) = rules;
}

/// Changes the rules of the shell
pub fn update_rules(f: impl FnOnce(&mut ShellTokens)) {
    f(&mut RULES.lock().unwrap_or_else(|e| e.into_inner()));
}

pub fn rules() -> ShellTokens {
    RULES.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sets the values of the user, over the call (given back by `restore`)
pub fn set_user(values: ShellTokens) {
    *USER.lock().unwrap_or_else(|e| e.into_inner()) = values;
}

/// Changes the values of the user
pub fn update_user(f: impl FnOnce(&mut ShellTokens)) {
    f(&mut USER.lock().unwrap_or_else(|e| e.into_inner()));
}

/// The values of the user
pub fn user() -> ShellTokens {
    USER.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The share of the opacity the sheets of the boxes keep, `1 - transparency` of the shell drawn last (1 without a
/// shell). Read by the layout rules.
static SHEET_FACTOR: Mutex<f32> = Mutex::new(1.0);

pub fn set_sheet_factor(factor: f32) {
    *SHEET_FACTOR.lock().unwrap_or_else(|e| e.into_inner()) = factor.clamp(0.0, 1.0);
}

pub fn sheet_factor() -> f32 {
    *SHEET_FACTOR.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- the layout of the bars and of the columns

/// Where the three slots of a bar are
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarSlots {
    pub left: Rect,
    /// None when there is no room between the left and the right slots
    pub center: Option<Rect>,
    pub right: Rect,
    /// the room between the left and the right slots, where the center may be
    pub free: Rect,
}

/// The slots of a bar from the widths of what they hold: the left one at the left, the right one at the right, the
/// center one in the middle of the bar whatever the widths of the two others, pushed aside only when it would cover
/// one of them, and cut when the room between them is smaller than it.
pub fn bar_slots(bar: Rect, widths: [f32; 3], spacing: f32) -> BarSlots {
    let [left_w, center_w, right_w] = widths.map(|w| w.max(0.0));
    let y = bar.y_range();
    let left_end = (bar.left() + left_w).min(bar.right());
    let right_start = (bar.right() - right_w).max(left_end);
    let left = Rect::from_x_y_ranges(bar.left()..=left_end, y);
    let right = Rect::from_x_y_ranges(right_start..=bar.right(), y);
    let free_l = if left_w > 0.0 { left_end + spacing } else { bar.left() };
    let free_r = if right_w > 0.0 { right_start - spacing } else { bar.right() };
    let free = Rect::from_x_y_ranges(free_l..=free_r.max(free_l), y);
    let center = (free_r - free_l > 0.5).then(|| {
        let x0 = (bar.center().x - center_w / 2.0).clamp(free_l, (free_r - center_w).max(free_l));
        Rect::from_x_y_ranges(x0..=(x0 + center_w).min(free_r), y)
    });
    BarSlots { left, center, right, free }
}

/// A column cut in a top bar, a body and a bottom bar: the bars take their height from the top and from the bottom,
/// the body the rest (never less than nothing)
pub fn column_split(rect: Rect, top: Option<f32>, bottom: Option<f32>) -> (Option<Rect>, Rect, Option<Rect>) {
    let x = rect.x_range();
    let top_h = top.map(|h| h.clamp(0.0, rect.height()));
    let bottom_h = bottom.map(|h| h.clamp(0.0, rect.height() - top_h.unwrap_or(0.0)));
    let body_top = rect.top() + top_h.unwrap_or(0.0);
    let body_bottom = rect.bottom() - bottom_h.unwrap_or(0.0);
    let top = top_h.map(|h| Rect::from_x_y_ranges(x, rect.top()..=rect.top() + h));
    let bottom = bottom_h.map(|h| Rect::from_x_y_ranges(x, rect.bottom() - h..=rect.bottom()));
    (top, Rect::from_x_y_ranges(x, body_top..=body_bottom.max(body_top)), bottom)
}

/// The place of the three buttons of a window: the center of the close button from the left and from the top of the
/// window, the distance between two centers and the width of a button
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buttons {
    pub left: f32,
    pub top: f32,
    pub spacing: f32,
    pub size: f32,
}

/// The buttons of a macOS window without a toolbar, when they cannot be read from the window
pub const MAC_BUTTONS: Buttons = Buttons { left: 14.0, top: 14.0, spacing: 20.0, size: 14.0 };

impl Buttons {
    /// The buttons moved by `offset`, `gap` apart when it is given
    pub fn moved(self, offset: Vec2, gap: Option<f32>) -> Buttons {
        Buttons {
            left: self.left + offset.x,
            top: self.top + offset.y,
            spacing: gap.map_or(self.spacing, |g| self.size + g.max(0.0)),
            size: self.size,
        }
    }

    /// The right edge of the last button, from the left of the window
    pub fn right(&self) -> f32 {
        self.left + 2.0 * self.spacing + self.size / 2.0
    }
}

/// The place of the buttons of the system, read once from the window before they are moved (macOS)
static SYSTEM_BUTTONS: Mutex<Option<Buttons>> = Mutex::new(None);

pub fn set_system_buttons(buttons: Buttons) {
    let mut slot = SYSTEM_BUTTONS.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = Some(buttons);
    }
}

/// The buttons of the system as they were before the shell moved them ([`MAC_BUTTONS`] when not read)
pub fn system_buttons() -> Buttons {
    SYSTEM_BUTTONS.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(MAC_BUTTONS)
}

/// A bar whose top is this close to the top of the window is a top bar: its background moves the window
pub const TOP_BAR_REACH: f32 = 48.0;

pub fn is_top_bar(bar_top: f32, window_top: f32) -> bool {
    bar_top - window_top <= TOP_BAR_REACH
}

// ---- drawing

/// The background of a title bar: dragging it moves the window, a double click does what the system does (zoom on
/// macOS unless the user chose to minimize or to do nothing, maximize or restore elsewhere). Register it before the
/// widgets of the bar: they are over it and keep their clicks.
pub fn drag_background(ui: &mut Ui, rect: Rect, id: Id) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    if response.double_clicked() {
        crate::titlebar::title_bar_double_click(ui.ctx());
    } else if response.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    response
}

/// The options of a [`macbar`]
#[derive(Clone, Copy, Debug, Default)]
pub struct BarOptions {
    /// the height of the bar; None: the height left in the ui when it is a bar's (80 at most), else a row
    pub height: Option<f32>,
    /// the space between the slots; None: the item spacing
    pub spacing: Option<f32>,
    /// the background moves the window
    pub drag: bool,
    /// the space at the left and at the right of the bar
    pub margin: f32,
}

/// A function that draws a slot
pub type Slot<'a> = Option<&'a mut dyn FnMut(&mut Ui)>;

/// A bar of three slots that takes the width of the ui: `left` at the left, `center` in the middle of the bar
/// whatever the widths of the two others, `right` against the right edge. The widgets of a slot are in a row,
/// centered in the height of the bar. With `drag`, every place of the bar that no widget covers moves the window.
/// The width of the center is learned when it is drawn: a frame where it changes is drawn again before it is shown.
/// Returns the rectangle of the bar.
pub fn macbar(ui: &mut Ui, id: Id, options: &BarOptions, left: Slot, center: Slot, right: Slot) -> Rect {
    let height = options.height.unwrap_or_else(|| {
        let left = ui.available_height();
        if left.is_finite() && left > 0.0 && left <= 80.0 {
            left
        } else {
            ui.spacing().interact_size.y
        }
    });
    let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    if options.drag {
        drag_background(ui, bar, id.with("drag"));
    }
    let inner = bar.shrink2(egui::vec2(options.margin.max(0.0), 0.0));
    let spacing = options.spacing.unwrap_or(ui.spacing().item_spacing.x);
    let memory = id.with("center_width");
    let known: Option<f32> = ui.ctx().data(|d| d.get_temp(memory));
    let row = Layout::left_to_right(Align::Center);
    let mut widths = [0.0, known.unwrap_or(0.0), 0.0];

    if let Some(draw) = left {
        let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("left")).max_rect(inner).layout(row));
        draw(&mut child);
        widths[0] = child.min_rect().width();
    }
    if let Some(draw) = right {
        let start = (inner.left() + widths[0] + spacing).min(inner.right());
        let area = Rect::from_x_y_ranges(start..=inner.right(), inner.y_range());
        let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("right")).max_rect(area).layout(Layout::right_to_left(Align::Center)));
        draw(&mut child);
        widths[2] = child.min_rect().width();
    }
    if let Some(draw) = center {
        let slots = bar_slots(inner, widths, spacing);
        if let Some(slot) = slots.center {
            // the content may take all the room up to the right slot; what goes over it is cut
            let area = Rect::from_x_y_ranges(slot.left()..=slots.free.right().max(slot.left() + 1.0), inner.y_range());
            let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("center")).max_rect(area).layout(row));
            child.shrink_clip_rect(slots.free);
            draw(&mut child);
            let width = child.min_rect().width();
            if known.is_none_or(|w| (w - width).abs() > 0.5) {
                ui.ctx().data_mut(|d| d.insert_temp(memory, width));
                ui.ctx().request_discard("macbar: the width of the center changed");
            }
        }
    }
    bar
}

/// The three window buttons drawn by the app (custom chrome off macOS), in a bar: the left edge of the close button
/// at `left` plus the offset, centered in the height of the bar plus the offset. Returns where the room after them
/// begins.
pub fn draw_window_controls(ui: &mut Ui, bar: Rect, left: f32, offset: Vec2, size: f32, gap: f32) -> f32 {
    let width = 3.0 * size + 2.0 * gap;
    let min = egui::pos2(left + offset.x, bar.center().y - size / 2.0 + offset.y);
    let rect = Rect::from_min_size(min, egui::vec2(width, size));
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    crate::titlebar::window_controls(&mut child, size, gap);
    rect.right()
}

// ---- the whole window

/// What the window buttons ask of a bar
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Controls {
    /// no window buttons in the bar
    None,
    /// the buttons of the system are over the bar (macOS, content under the title bar): their room is kept
    System,
    /// the app draws the buttons (custom chrome off macOS)
    Drawn,
}

/// What a bar of the shell holds: one function drawn in a row, or the three slots of a [`macbar`]
pub enum BarContent<'a> {
    Function(&'a mut dyn FnMut(&mut Ui)),
    Slots(Slot<'a>, Slot<'a>, Slot<'a>),
}

/// where the window buttons of the system are wanted this frame (macOS), None: where the system puts them
static BUTTONS_WANTED: Mutex<Option<Buttons>> = Mutex::new(None);
/// A width of the sidebar to apply at the next [`show`]
static PENDING_WIDTH: Mutex<Option<f32>> = Mutex::new(None);
/// The id of the panel of the sidebar drawn last
static SIDEBAR_ID: Mutex<Option<Id>> = Mutex::new(None);

/// Where the shell wants the buttons of the system this frame (set by [`show`])
pub fn buttons_wanted() -> Option<Buttons> {
    *BUTTONS_WANTED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks for the buttons of the system to be where `buttons` says this frame (macOS)
pub fn set_buttons_wanted(buttons: Buttons) {
    *BUTTONS_WANTED.lock().unwrap_or_else(|e| e.into_inner()) = Some(buttons);
}

/// Forgets what the shell asked for the buttons (at the start of a frame)
pub fn reset_buttons_wanted() {
    *BUTTONS_WANTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The id of the panel of the sidebar drawn last, to read its width back
pub fn sidebar_id() -> Option<Id> {
    *SIDEBAR_ID.lock().unwrap_or_else(|e| e.into_inner())
}

/// Gives the sidebar this width when the shell is drawn next
pub fn set_pending_sidebar_width(width: f32) {
    *PENDING_WIDTH.lock().unwrap_or_else(|e| e.into_inner()) = Some(width);
}

/// What [`show`] draws: the slots, and how the sidebar is sized
pub struct ShellContent<'a> {
    /// prefix of the ids of the panels
    pub id: &'a str,
    /// the sidebar is shown when `*sidebar_shown` is true
    pub sidebar_shown: Option<&'a mut bool>,
    pub sidebar_width: f32,
    pub sidebar_min: f32,
    pub sidebar_max: f32,
    pub sidebar_resizable: bool,
    pub sidetopbar: Option<BarContent<'a>>,
    pub sidebody: Slot<'a>,
    pub sidebottombar: Option<BarContent<'a>>,
    pub bodytopbar: Option<BarContent<'a>>,
    pub bodybottombar: Option<BarContent<'a>>,
    /// the body: the dock, drawn in the central area (in the root ui)
    pub body: Slot<'a>,
}

impl Default for ShellContent<'_> {
    fn default() -> Self {
        ShellContent {
            id: "macshell",
            sidebar_shown: None,
            sidebar_width: 240.0,
            sidebar_min: 180.0,
            sidebar_max: 480.0,
            sidebar_resizable: true,
            sidetopbar: None,
            sidebody: None,
            sidebottombar: None,
            bodytopbar: None,
            bodybottombar: None,
            body: None,
        }
    }
}

/// A bar of the shell in `rect`: the background moves the window for a top bar, the room of the window buttons is
/// kept (or the buttons drawn), then the content in a row centered in the height of the bar
#[allow(clippy::too_many_arguments)]
fn draw_bar(ui: &mut Ui, rect: Rect, margin: f32, content: Option<BarContent<'_>>, drag: bool, controls: Controls, shell: &Shell, id: Id) {
    if drag {
        drag_background(ui, rect, id.with("drag"));
    }
    let mut start = rect.left() + margin;
    match controls {
        Controls::System => {
            let buttons = buttons_wanted().unwrap_or_else(system_buttons);
            start = start.max(ui.ctx().content_rect().left() + buttons.right() + 10.0);
        }
        Controls::Drawn => {
            start = draw_window_controls(ui, rect, start, shell.controls_offset, shell.controls_size, shell.controls_gap) + 10.0;
        }
        Controls::None => {}
    }
    let area = Rect::from_x_y_ranges(start..=(rect.right() - margin).max(start), rect.y_range());
    let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("slot")).max_rect(area).layout(Layout::left_to_right(Align::Center)));
    child.shrink_clip_rect(rect);
    match content {
        Some(BarContent::Function(f)) => f(&mut child),
        Some(BarContent::Slots(left, center, right)) => {
            let options = BarOptions { height: Some(area.height()), drag: false, ..Default::default() };
            macbar(&mut child, id.with("bar"), &options, left, center, right);
        }
        None => {}
    }
}

/// The whole window: a sidebar as tall as the window with its two bars inside its box, then the body column (a top
/// bar, the body and a bottom bar), the boxes being the regions of the layout rules (`finder_shell::layout`: sidebar,
/// topbar, bottombar). `root` is the ui of the window; draw the panels first, before any other widget. `shell` is
/// what [`resolve`] gives, `controls` who draws the window buttons.
pub fn show(root: &mut Ui, shell: &Shell, controls: Controls, mut content: ShellContent<'_>) {
    use crate::layout::{self, RegionBox, Side, Tokens};
    let ctx = root.ctx().clone();
    let bar_height = shell.bar_height;
    let prefix = content.id.to_string();

    // the sidebar, as tall as the window: first, so that the bars of the body are at its right
    let has_sidebar = content.sidetopbar.is_some() || content.sidebody.is_some() || content.sidebottombar.is_some();
    let shown = content.sidebar_shown.as_deref().copied().unwrap_or(true);
    let controls_in_sidebar = has_sidebar && shown;
    if has_sidebar {
        let salt = format!("{prefix}.sidebar");
        let panel_id = root.scope_id().with_salt(egui::IdSalt::new(salt.as_str()));
        *SIDEBAR_ID.lock().unwrap_or_else(|e| e.into_inner()) = Some(panel_id);
        if let Some(width) = PENDING_WIDTH.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let rect = Rect::from_min_size(root.max_rect().min, egui::vec2(width, root.max_rect().height()));
            ctx.data_mut(|d| d.insert_persisted(panel_id, egui::containers::panel::PanelState { outer_rect: rect }));
        }
        let panel = egui::Panel::left(salt.as_str())
            .resizable(content.sidebar_resizable)
            .default_size(content.sidebar_width)
            .min_size(content.sidebar_min)
            .max_size(content.sidebar_max);
        let margin = layout::resolve("sidebar", &Tokens::default()).inner_margin;
        let options = RegionBox { expanded: content.sidebar_shown.take(), inner_margin: Some(egui::Margin::ZERO), ..Default::default() };
        let top_controls = if controls_in_sidebar { controls } else { Controls::None };
        let id = Id::unique((prefix.as_str(), "sidebar"));
        let (sidetop, sidebody, sidebottom) = (content.sidetopbar.take(), content.sidebody.take(), content.sidebottombar.take());
        layout::show_region(root, panel, Side::Left, "sidebar", &Tokens::default(), options, |ui| {
            let full = ui.max_rect();
            let top = (sidetop.is_some() || top_controls != Controls::None).then_some(bar_height);
            let bottom = sidebottom.is_some().then_some(bar_height);
            let (top_rect, body_rect, bottom_rect) = column_split(full, top, bottom);
            if let Some(rect) = top_rect {
                draw_bar(ui, rect, margin, sidetop, true, top_controls, shell, id.with("top"));
            }
            if let Some(f) = sidebody {
                let inner = egui::Margin {
                    left: margin as i8,
                    right: margin as i8,
                    top: if top_rect.is_some() { 0 } else { margin as i8 },
                    bottom: if bottom_rect.is_some() { 0 } else { margin as i8 },
                };
                let area = body_rect - inner;
                let mut child = ui.new_child(UiBuilder::new().id_salt(id.with("body")).max_rect(area).layout(Layout::top_down(Align::Min)));
                child.shrink_clip_rect(body_rect);
                f(&mut child);
            }
            if let Some(rect) = bottom_rect {
                draw_bar(ui, rect, margin, sidebottom, false, Controls::None, shell, id.with("bottom"));
            }
        });
    }

    // the bars of the body column
    let body_controls = if controls_in_sidebar { Controls::None } else { controls };
    let bars = [
        (content.bodytopbar.take(), Side::Top, "topbar", body_controls),
        (content.bodybottombar.take(), Side::Bottom, "bottombar", Controls::None),
    ];
    for (bar, side, region, controls) in bars {
        if bar.is_none() && controls == Controls::None {
            continue;
        }
        let salt = format!("{prefix}.{region}");
        let panel = match side {
            Side::Top => egui::Panel::top(salt.as_str()),
            _ => egui::Panel::bottom(salt.as_str()),
        };
        let margin = layout::resolve(region, &Tokens::default()).inner_margin;
        let options = RegionBox { inner_margin: Some(egui::Margin::ZERO), content_height: Some(bar_height), ..Default::default() };
        let top = side == Side::Top;
        let id = Id::unique((prefix.as_str(), region));
        layout::show_region(root, panel, side, region, &Tokens::default(), options, |ui| {
            let size = egui::vec2(ui.available_width(), bar_height);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            draw_bar(ui, rect, margin, bar, top, controls, shell, id);
        });
    }

    // the body: the dock, in the central area
    if let Some(body) = content.body {
        body(root);
    }
}

// ---- what the shell asks of the window

use crate::backdrop_image::{self, Fit, Lum};

/// a native backdrop requested ("liquid_glass", "vibrancy"... or "none" to remove it), applied by [`apply_pending`]
pub static PENDING_BACKDROP: Mutex<Option<String>> = Mutex::new(None);
/// the shadow of the window requested, applied by [`apply_pending`]
pub static PENDING_SHADOW: Mutex<Option<bool>> = Mutex::new(None);
/// the blur, the contrast and the saturation of what is behind the window (macOS) requested
pub static PENDING_FILTER: Mutex<Option<(u32, f32, f32)>> = Mutex::new(None);

/// Gives the window what the shell asked for since the last frame (the native backdrop, its filter and the shadow):
/// call it once per frame with the window of the app, a log of the failures goes to `log::warn`
pub fn apply_pending(window: &impl raw_window_handle::HasWindowHandle) {
    if let Some(filter) = PENDING_FILTER.lock().ok().and_then(|mut b| b.take()) {
        #[cfg(target_os = "macos")]
        if let Err(err) = crate::window::set_window_filter(window, filter.0, filter.1, filter.2) {
            log::warn!("Cannot blur the backdrop: {err}");
        }
        #[cfg(not(target_os = "macos"))]
        let _ = filter;
    }
    if let Some(shown) = PENDING_SHADOW.lock().ok().and_then(|mut b| b.take()) {
        if let Err(err) = crate::window::set_window_shadow(window, shown) {
            log::warn!("Cannot change the shadow of the window: {err}");
        }
    }
    if let Some(backdrop) = PENDING_BACKDROP.lock().ok().and_then(|mut b| b.take()) {
        if let Err(err) = crate::window::apply_backdrop(window, &backdrop) {
            log::warn!("Cannot apply backdrop '{backdrop}': {err}");
        }
    }
}

/// The effects given to the window last, to change them only when they change
#[derive(Clone, PartialEq)]
pub struct Effects {
    background: Background,
    dark: bool,
    /// per theme: opacity, blur, luminance, contrast, saturation
    light_values: [f32; 5],
    dark_values: [f32; 5],
}

static EFFECTS: Mutex<Option<Effects>> = Mutex::new(None);
/// the background shown by the shell, for macshell_state
static SHOWN_BACKGROUND: Mutex<Option<String>> = Mutex::new(None);

fn values(s: &Shell) -> [f32; 5] {
    [s.opacity, s.blur, s.luminance, s.contrast, s.saturation]
}

/// The background and its effects: a picture (set_backdrop_image), a native backdrop (set_backdrop) and the blur,
/// contrast and saturation of what is behind the window (macOS)
pub fn apply_effects(light: &Shell, dark_shell: &Shell, dark: bool) {
    let current = if dark { dark_shell } else { light };
    let wanted = Effects { background: current.background.clone(), dark, light_values: values(light), dark_values: values(dark_shell) };
    *SHOWN_BACKGROUND.lock().unwrap_or_else(|e| e.into_inner()) = current.background.text().map(str::to_string);
    let mut slot = EFFECTS.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref() == Some(&wanted) {
        return;
    }
    let before = slot.replace(wanted.clone());
    let had_image = matches!(before.as_ref().map(|e| &e.background), Some(Background::Image(_)));
    let had_filter = before.as_ref().is_some_and(|e| !matches!(e.background, Background::Image(_)));
    let filter = |radius: f32, contrast: f32, saturation: f32| {
        *PENDING_FILTER.lock().unwrap_or_else(|e| e.into_inner()) = Some((radius.round() as u32, contrast, saturation));
    };
    let no_image = || backdrop_image::set(None, (Lum::Value(1.0), Lum::Value(1.0)), (1.0, 1.0), 0.0, (1.0, 1.0), (0.0, 0.0), Color32::TRANSPARENT, 1.0, Fit::Cover);
    match &wanted.background {
        Background::Image(path) => {
            if had_filter {
                filter(0.0, 1.0, 1.0);
                *PENDING_BACKDROP.lock().unwrap_or_else(|e| e.into_inner()) = Some("none".to_string());
            }
            backdrop_image::set(
                Some(path),
                (Lum::Value(light.luminance), Lum::Value(dark_shell.luminance)),
                (light.saturation, dark_shell.saturation),
                current.blur,
                (light.contrast, dark_shell.contrast),
                (0.0, 0.0),
                Color32::TRANSPARENT, // the tint of the shell is painted by macshell
                current.opacity,
                Fit::Cover,
            );
        }
        Background::Backdrop(name) => {
            if had_image {
                no_image();
            }
            if before.as_ref().map(|e| &e.background) != Some(&wanted.background) {
                *PENDING_BACKDROP.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.clone());
            }
            filter(current.blur, current.contrast, current.saturation);
        }
        Background::None => {
            if had_image {
                no_image();
            }
            if matches!(before.as_ref().map(|e| &e.background), Some(Background::Backdrop(_))) {
                *PENDING_BACKDROP.lock().unwrap_or_else(|e| e.into_inner()) = Some("none".to_string());
            }
            let neutral = current.blur == 0.0 && current.contrast == 1.0 && current.saturation == 1.0;
            if had_filter || !neutral {
                filter(current.blur, current.contrast, current.saturation);
            }
        }
    }
}



/// The background the shell shows (a backdrop name or the path of a picture), None for no background
pub fn shown_background() -> Option<String> {
    SHOWN_BACKGROUND.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Why the background of the shell cannot be shown, or None: the picture could not be read or its file does not
/// exist; None for a backdrop or no background
pub fn background_error() -> Option<String> {
    let shown = EFFECTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|e| e.background.clone());
    match shown {
        Some(Background::Image(path)) => {
            let file = backdrop_image::to_path(&path);
            if !std::path::Path::new(&file).exists() {
                Some(format!("{file}: no such file"))
            } else {
                backdrop_image::error()
            }
        }
        _ => None,
    }
}

/// What the shell does to the window at the start of a frame, before the panels: the background and its effects
/// ([`apply_effects`]), the shadow of the window when `shell.window_shadow` changes, the transparency of the sheets
/// and the tint laid over the whole window. `light` and `dark_shell` are what [`resolve`] gives for each theme, `dark`
/// the theme of the frame.
pub fn prepare(root: &mut Ui, light: &Shell, dark_shell: &Shell) {
    let dark = root.visuals().dark_mode;
    let shell = if dark { dark_shell } else { light };
    apply_effects(light, dark_shell, dark);
    {
        // the shadow of the window follows shell.window_shadow when it changes
        static SHADOW: Mutex<Option<bool>> = Mutex::new(None);
        let wanted = shell.window_shadow;
        let mut last = SHADOW.lock().unwrap_or_else(|e| e.into_inner());
        if *last != Some(wanted) && (last.is_some() || !wanted) {
            *PENDING_SHADOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(wanted);
        }
        *last = Some(wanted);
    }
    set_sheet_factor(1.0 - shell.transparency);
}

/// The tint of the window (the color "Fond"), laid over the picture of the background and under the panels: call it
/// after `backdrop_image::paint`, which draws on the same layer
pub fn paint_tint(ctx: &egui::Context, area: Rect, light: &Shell, dark_shell: &Shell) {
    let shell = if ctx.global_style().visuals.dark_mode { dark_shell } else { light };
    if let Some(tint) = shell.tint {
        ctx.layer_painter(egui::LayerId::background()).with_clip_rect(area).rect_filled(area, 0.0, tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};
    use serde_json::json;

    fn bar() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 40.0))
    }

    #[test]
    fn the_center_is_centered_whatever_the_sides() {
        let s = bar_slots(bar(), [300.0, 100.0, 50.0], 8.0);
        assert_eq!(s.left.x_range(), (0.0..=300.0));
        assert_eq!(s.right.x_range(), (950.0..=1000.0));
        assert_eq!(s.center.unwrap().x_range(), (450.0..=550.0));
        // no left nor right: still in the middle
        let s = bar_slots(bar(), [0.0, 200.0, 0.0], 8.0);
        assert_eq!(s.center.unwrap().x_range(), (400.0..=600.0));
    }

    #[test]
    fn the_center_is_pushed_aside_then_cut() {
        // it would cover the left slot: it starts after it
        let s = bar_slots(bar(), [480.0, 100.0, 0.0], 10.0);
        assert_eq!(s.center.unwrap().x_range(), (490.0..=590.0));
        // it would cover the right slot: it ends before it
        let s = bar_slots(bar(), [0.0, 100.0, 480.0], 10.0);
        assert_eq!(s.center.unwrap().x_range(), (410.0..=510.0));
        // too wide for the room between them: cut to the room
        let s = bar_slots(bar(), [400.0, 300.0, 400.0], 10.0);
        assert_eq!(s.center.unwrap().x_range(), (410.0..=590.0));
        // no room at all
        let s = bar_slots(bar(), [600.0, 100.0, 600.0], 10.0);
        assert!(s.center.is_none());
        assert!(s.right.left() >= s.left.right());
    }

    #[test]
    fn a_column_is_cut_in_three() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 500.0));
        let (top, body, bottom) = column_split(r, Some(40.0), Some(30.0));
        assert_eq!(top.unwrap().y_range(), (20.0..=60.0));
        assert_eq!(body.y_range(), (60.0..=490.0));
        assert_eq!(bottom.unwrap().y_range(), (490.0..=520.0));
        assert_eq!(body.x_range(), r.x_range());
        let (top, body, bottom) = column_split(r, None, None);
        assert_eq!((top, body, bottom), (None, r, None));
        // bars taller than the column: the body is empty, never negative
        let (_, body, bottom) = column_split(r, Some(400.0), Some(400.0));
        assert_eq!(body.height(), 0.0);
        assert_eq!(bottom.unwrap().height(), 100.0);
    }

    #[test]
    fn the_buttons_move_by_the_offset() {
        let b = MAC_BUTTONS.moved(vec2(6.0, 4.0), None);
        assert_eq!((b.left, b.top, b.spacing), (20.0, 18.0, 20.0));
        assert_eq!(b.right(), 20.0 + 40.0 + 7.0);
        let b = MAC_BUTTONS.moved(Vec2::ZERO, Some(10.0));
        assert_eq!(b.spacing, 24.0);
        assert!(is_top_bar(16.0, 0.0));
        assert!(!is_top_bar(300.0, 0.0));
    }

    #[test]
    fn values_by_call_rules_tokens_then_defaults() {
        let mut call = ShellTokens::default();
        let mut rules = ShellTokens::default();
        let mut tokens = ShellTokens::default();
        // the defaults
        let s = resolve_with(&call, &rules, &tokens, false);
        assert_eq!((s.chrome, s.background.clone(), s.bar_height, s.opacity, s.transparency), (Chrome::System, Background::None, 40.0, 1.0, 0.0));
        assert!(!s.controls_moved);
        // the tokens
        assert!(tokens.set("chrome", &json!("custom")).unwrap());
        assert!(tokens.set("controls.offset", &json!([6, 4])).unwrap());
        assert!(tokens.set("background", &json!("wall.jpg")).unwrap());
        assert!(tokens.set("effect.luminance", &json!([1.2, 0.6])).unwrap());
        assert!(tokens.set("effect.tint", &json!(["#ffffff20", "#00000040"])).unwrap());
        assert!(tokens.set("effect.blur", &json!(12)).unwrap());
        assert!(!tokens.set("effect.nothing", &json!(1)).unwrap());
        assert!(tokens.set("chrome", &json!("glass")).is_err());
        assert!(tokens.set("controls.offset", &json!(3)).is_err());
        let s = resolve_with(&call, &rules, &tokens, true);
        assert_eq!(s.chrome, Chrome::Custom);
        assert_eq!(s.controls_offset, vec2(6.0, 4.0));
        assert!(s.controls_moved);
        assert_eq!(s.background, Background::Image("wall.jpg".into()));
        assert_eq!(s.luminance, 0.6);
        assert_eq!(s.tint, Some(Color32::from_rgba_unmultiplied(0, 0, 0, 0x40)));
        assert_eq!(resolve_with(&call, &rules, &tokens, false).luminance, 1.2);
        // the rules over the tokens, the call over the rules
        rules.set("blur", &json!(1)).unwrap(); // not a path: the rules take paths too
        assert_eq!(rules.blur, None);
        rules.set("effect.blur", &json!(20)).unwrap();
        rules.set("background", &json!("vibrancy")).unwrap();
        call.set("effect.blur", &json!(4)).unwrap();
        let s = resolve_with(&call, &rules, &tokens, true);
        assert_eq!(s.blur, 4.0);
        assert_eq!(s.background, Background::Backdrop("vibrancy".into()));
        // null forgets
        call.set("effect.blur", &Value::Null).unwrap();
        assert_eq!(resolve_with(&call, &rules, &tokens, true).blur, 20.0);
        // the names of the keyword arguments
        assert_eq!(field_of_key("controls_offset"), Some("controls.offset"));
        assert_eq!(field_of_key("tint"), Some("effect.tint"));
        assert_eq!(field_of_key("nope"), None);
    }

    #[test]
    fn backgrounds() {
        assert_eq!(Background::parse("none"), Background::None);
        assert_eq!(Background::parse(" mica_dark "), Background::Backdrop("mica_dark".into()));
        assert_eq!(Background::parse("/tmp/a.png"), Background::Image("/tmp/a.png".into()));
        assert_eq!(Background::parse("backdrop").text().is_some(), platform_backdrop().is_some());
        if cfg!(target_os = "macos") {
            assert!(macos_major() >= 10, "{}", macos_major());
        }
    }

    #[test]
    fn the_shell_tokens_come_from_the_style_sheets() {
        let _guard = finder_style::TOKENS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let ctx = egui::Context::default();
        sheet::reset_tokens();
        let tokens = json!({"shell.chrome": "custom", "shell.effect.transparency": 0.4, "shell.controls.gap": 6, "shell.what": 1});
        let unknown = sheet::apply_tokens(&ctx, egui::Theme::Dark, tokens.as_object().unwrap());
        assert_eq!(unknown, vec!["shell.what".to_string()]);
        let s = resolve(&ShellTokens::default(), true);
        assert_eq!((s.chrome, s.transparency, s.controls_gap), (Chrome::Custom, 0.4, 6.0));
        assert_eq!(resolve(&ShellTokens::default(), false).chrome, Chrome::System);
        assert!(sheet::try_apply_tokens(&ctx, egui::Theme::Dark, json!({"shell.chrome": 3}).as_object().unwrap()).is_err());
        sheet::reset_tokens();
        assert_eq!(tokens_of_dark(), ShellTokens::default());
    }

    #[test]
    fn the_user_comes_before_the_call_and_reads_back() {
        let _guard = finder_style::TOKENS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut call = ShellTokens::default();
        call.set("background", &json!("vibrancy")).unwrap();
        call.set("effect.blur", &json!(4)).unwrap();
        set_user(ShellTokens::default());
        assert_eq!(resolve(&call, false).background, Background::Backdrop("vibrancy".into()));
        // the user (a value restored, or Context.set_shell) wins over what the app passes at every frame
        update_user(|u| {
            u.set("background", &json!("/tmp/wall.jpg")).unwrap();
        });
        let s = resolve(&call, false);
        assert_eq!((s.background.clone(), s.blur), (Background::Image("/tmp/wall.jpg".into()), 4.0));
        // effective: with the last call
        assert_eq!(effective(false), s);
        // the values of the user read back as keys, and set back the same
        let mut u = user();
        u.set("effect.tint", &json!(["#ffffff20", "#00000040"])).unwrap();
        u.set("effect.luminance", &json!(0.8)).unwrap();
        u.set("controls.offset", &json!([3, 2])).unwrap();
        u.set("chrome", &json!("custom")).unwrap();
        let keys = u.to_keys();
        assert_eq!(keys["background"], json!("/tmp/wall.jpg"));
        assert_eq!(keys["tint"], json!(["#ffffff20", "#00000040"]));
        assert_eq!(keys["controls_offset"], json!([3.0, 2.0]));
        let mut back = ShellTokens::default();
        for (kw, value) in &keys {
            assert!(back.set(field_of_key(kw).unwrap(), value).unwrap());
        }
        assert_eq!(back, u);
        set_user(ShellTokens::default());
        assert_eq!(resolve(&call, false).background, Background::Backdrop("vibrancy".into()));
        *LAST_CALL.lock().unwrap() = ShellTokens::default();
    }

    fn tokens_of_dark() -> ShellTokens {
        tokens(true)
    }

    #[test]
    fn a_bar_lays_its_slots_out() {
        let ctx = egui::Context::default();
        let mut rects = (Rect::NOTHING, Rect::NOTHING, Rect::NOTHING);
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let options = BarOptions { height: Some(40.0), drag: true, ..Default::default() };
                macbar(
                    ui,
                    Id::unique("bar"),
                    &options,
                    Some(&mut |ui: &mut Ui| rects.0 = ui.add_sized(vec2(120.0, 20.0), egui::Label::new("left")).rect),
                    Some(&mut |ui: &mut Ui| rects.1 = ui.add_sized(vec2(100.0, 20.0), egui::Label::new("center")).rect),
                    Some(&mut |ui: &mut Ui| rects.2 = ui.add_sized(vec2(60.0, 20.0), egui::Label::new("right")).rect),
                );
            });
            output.textures_delta.clear();
        }
        let screen = ctx.content_rect();
        assert!((rects.1.center().x - screen.center().x).abs() < 1.0, "{:?} in {:?}", rects.1, screen);
        assert!((rects.2.right() - screen.right()).abs() < 9.0, "{:?}", rects.2);
        assert!(rects.0.left() < 9.0);
    }
}
