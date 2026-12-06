//! Widgets that show where a path is: `breadcrumb` (the folders from the root, the ancestors
//! shortened when room is missing) and `combo` (the name of the folder, a menu of its ancestors).
//! Shared by the Python extension (`path_breadcrumb`, `path_combo`) and the Rust applications.

use std::path::{Component, Path, PathBuf};
use std::sync::RwLock;

use egui::{
    self, pos2, vec2, Align2, Color32, FontId, Id, LayerId, Order, Rect, Sense, Stroke, TextStyle, TextWrapMode,
};

use finder_widgets::icons::icon_uri;
use crate::watcher::expand;

static BREADCRUMB_SIZE: RwLock<[Option<f32>; 2]> = RwLock::new([None, None]);

pub fn breadcrumb_size(dark: bool) -> Option<f32> {
    BREADCRUMB_SIZE.read().unwrap_or_else(|e| e.into_inner())[usize::from(dark)]
}

pub fn update_breadcrumb_size(dark: bool, size: Option<f32>) {
    BREADCRUMB_SIZE.write().unwrap_or_else(|e| e.into_inner())[usize::from(dark)] = size;
}

pub fn reset_tokens() {
    *BREADCRUMB_SIZE.write().unwrap_or_else(|e| e.into_inner()) = [None, None];
}

pub struct BreadcrumbOptions {
    /// the first folder shown, an ancestor of the path (default: the root of the disk)
    pub root: Option<PathBuf>,
    /// the widest it can be
    pub max_width: f32,
    pub icons: bool,
    /// needed when there are several in the same ui
    pub id: String,
    /// a click on the last element (the folder or the file itself) turns the breadcrumb into a field with the
    /// whole path selected: Enter goes to the path (see [`Elements::clicked`]), Escape or a click elsewhere gives
    /// it up. The last element has the pointing hand. Default true
    pub edit_on_last_click: bool,
    /// a small "…" button at the end that does the same (the old way). Its width is part of `max_width`: the
    /// breadcrumb never draws wider, the button included. Default false
    pub edit_button: bool,
}

impl Default for BreadcrumbOptions {
    fn default() -> Self {
        BreadcrumbOptions { root: None, max_width: f32::INFINITY, icons: true, id: String::new(), edit_on_last_click: true, edit_button: false }
    }
}

pub struct ComboOptions {
    pub size: f32,
    pub root: Option<PathBuf>,
    pub max_width: Option<f32>,
    pub id: String,
    /// the icon of the folder and the arrow of the menu are always shown (not only under the mouse)
    pub always_icon: bool,
}

impl Default for ComboOptions {
    fn default() -> Self {
        ComboOptions { size: 17.0, root: None, max_width: None, id: String::new(), always_icon: false }
    }
}

/// What a path widget returns: the path clicked (or chosen in the list of the combo), and the
/// response of each of its elements, to read the other buttons and show a context menu
#[derive(Default)]
pub struct Elements {
    /// the path clicked, or typed in the field and found on the disk (Enter)
    pub clicked: Option<String>,
    pub hits: Vec<(String, egui::Response)>,
    /// the breadcrumb is a field at the end of this frame
    pub editing: bool,
    /// the field was opened during this frame (the click on the last element or on the button): not a navigation
    pub edit_started: bool,
    /// the field was closed during this frame: by Enter on a path that exists (`clicked` has it), by Escape or
    /// by a click elsewhere
    pub edit_finished: bool,
    /// Enter was pressed on a path that does not exist: the field stays open, its text in the error color
    pub invalid: bool,
}

/// What the field of the path keeps between frames, in the memory of egui under the id of the breadcrumb
#[derive(Clone)]
struct EditState {
    text: String,
    /// 0 nothing to do, 1 take the focus, 2 take the focus and select all the text
    focus: u8,
    error: bool,
}

/// Opens the field of the breadcrumb `id` of this ui with `text` selected (the same as a click on its last
/// element). `id` is the one of [`BreadcrumbOptions::id`]
pub fn begin_edit(ui: &egui::Ui, id: &str, text: &str) {
    let key = ui.make_persistent_id(("path_breadcrumb", id.to_owned()));
    ui.data_mut(|d| d.insert_temp(key, EditState { text: text.to_owned(), focus: 2, error: false }));
    ui.ctx().request_repaint();
}

/// Whether the field of the breadcrumb `id` of this ui is open
pub fn is_editing(ui: &egui::Ui, id: &str) -> bool {
    let key = ui.make_persistent_id(("path_breadcrumb", id.to_owned()));
    ui.data(|d| d.get_temp::<EditState>(key)).is_some()
}

/// Closes the field of the breadcrumb `id` without going anywhere
pub fn end_edit(ui: &egui::Ui, id: &str) {
    let key = ui.make_persistent_id(("path_breadcrumb", id.to_owned()));
    ui.data_mut(|d| d.remove::<EditState>(key));
}

/// Draws the field of the path. Enter on a path that exists (a folder or a file) gives it back in `clicked`
fn edit_field(ui: &mut egui::Ui, key: Id, mut st: EditState, width: f32) -> Elements {
    let field = key.with("field");
    let mut out = Elements { editing: true, ..Elements::default() };
    let mut edit = egui::TextEdit::singleline(&mut st.text).id(field).desired_width(width);
    if st.error {
        edit = edit.text_color(ui.visuals().error_fg_color);
    }
    let was_focused = st.focus == 0;
    let mut output = edit.show(ui);
    if st.focus != 0 {
        output.response.request_focus();
        if st.focus == 2 {
            output.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(st.text.chars().count()),
            )));
            output.state.store(ui.ctx(), field);
        }
        st.focus = 0;
    }
    if output.response.changed() {
        st.error = false;
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let mut done = false;
    if enter && (output.response.has_focus() || output.response.lost_focus()) {
        let typed = expand(Path::new(st.text.trim()));
        if !st.text.trim().is_empty() && std::fs::metadata(&typed).is_ok() {
            out.clicked = Some(typed.to_string_lossy().into_owned());
            done = true;
        } else {
            // a path that does not exist stays to be fixed: the field took no more focus than the Enter gave away
            st.error = true;
            st.focus = 1;
            out.invalid = true;
        }
    } else if escape || (output.response.lost_focus() && was_focused) {
        done = true;
    }
    if done {
        ui.data_mut(|d| d.remove::<EditState>(key));
        out.editing = false;
        out.edit_finished = true;
    } else {
        ui.data_mut(|d| d.insert_temp(key, st));
    }
    out
}

/// The name shown for the root of the disk: the name of the volume on macOS, like the Finder
fn root_name(path: &Path) -> String {
    #[cfg(target_os = "macos")]
    if path == Path::new("/") {
        if let Ok(volumes) = std::fs::read_dir("/Volumes") {
            for volume in volumes.flatten() {
                if std::fs::canonicalize(volume.path()).is_ok_and(|p| p == Path::new("/")) {
                    return volume.file_name().to_string_lossy().into_owned();
                }
            }
        }
    }
    // "/" stays "/", "C:\\" shows as "C:"
    let text = path.to_string_lossy();
    let trimmed = text.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() { text.into_owned() } else { trimmed.to_string() }
}

/// The folders from the root (or from `from`) down to the path, with the name each one shows
fn steps(path: &Path, from: Option<&Path>) -> Vec<(PathBuf, String)> {
    let mut steps = vec![];
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component);
        let name = match component {
            Component::Normal(name) => name.to_string_lossy().into_owned(),
            Component::Prefix(_) => continue, // "C:" shows with the root that follows it
            _ => root_name(&current),
        };
        steps.push((current.clone(), name));
    }
    if let Some(from) = from {
        if let Some(i) = steps.iter().position(|(p, _)| p == from) {
            steps.drain(..i);
        }
    }
    steps
}

fn paint_icon(ui: &egui::Ui, painter: &egui::Painter, path: &Path, rect: Rect) {
    match icon_uri(ui.ctx(), &path.to_string_lossy(), rect.width()) {
        Some(uri) => {
            let image = egui::Image::new(uri);
            // painted with the painter given, which may be a layer above the ui
            if let Ok(egui::load::TexturePoll::Ready { texture }) =
                image.load_for_size(ui.ctx(), rect.size())
            {
                painter.image(texture.id, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            } else {
                ui.ctx().request_repaint();
            }
        }
        None => {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if path.is_dir() { "📁" } else { "📄" },
                FontId::proportional(rect.height() * 0.8),
                ui.visuals().text_color(),
            );
        }
    }
}

fn breadcrumb_font(ui: &egui::Ui) -> FontId {
    let mut font = TextStyle::Body.resolve(ui.style());
    if let Some(size) = breadcrumb_size(ui.visuals().dark_mode) {
        font.size = size;
    }
    font
}

fn breadcrumb_galley(ui: &egui::Ui, text: &str, width: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    galley_with_font(ui, text, width, color, breadcrumb_font(ui))
}

fn galley_with_font(
    ui: &egui::Ui,
    text: &str,
    width: f32,
    color: Color32,
    font: FontId,
) -> std::sync::Arc<egui::Galley> {
    egui::WidgetText::from(egui::RichText::new(text).color(color)).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        width.max(1.0),
        font,
    )
}

/// Paints the chevron of a menu: a small "v"
fn paint_chevron(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    let s = 3.5;
    painter.line(
        vec![center + vec2(-s, -s * 0.5), center + vec2(0.0, s * 0.5), center + vec2(s, -s * 0.5)],
        Stroke::new(1.5, color),
    );
}

/// The widest an ancestor can be so the breadcrumb fits: the long names are cut first, down to
/// `min` each. None when everything fits
fn cap(widths: &[f32], available: f32, min: f32) -> Option<f32> {
    if widths.iter().sum::<f32>() <= available {
        return None;
    }
    let (mut low, mut high) = (min, widths.iter().cloned().fold(min, f32::max));
    for _ in 0..30 {
        let mid = (low + high) / 2.0;
        if widths.iter().map(|w| w.min(mid)).sum::<f32>() > available {
            high = mid;
        } else {
            low = mid;
        }
    }
    Some(low)
}

/// Shows a path as the list of its folders from the root, like the path bar of the Finder: the
/// icon and the name of each one, separated by ›. When the room is missing the ancestors are
/// shortened, the longest names first. A click on a folder returns its path.
pub fn breadcrumb(ui: &mut egui::Ui, path: &Path, options: &BreadcrumbOptions) -> Elements {
    let path = expand(path);
    let root = options.root.as_ref().map(|r| expand(r));
    let with_icons = options.icons;
    let id = ui.make_persistent_id(("path_breadcrumb", options.id.clone()));
    let available = options.max_width.min(ui.available_width());
    if let Some(st) = ui.data(|d| d.get_temp::<EditState>(id)) {
        return edit_field(ui, id, st, available.max(40.0));
    }

    let steps = steps(&path, root.as_deref());
    if steps.is_empty() {
        return Elements::default();
    }
    let height = ui.spacing().interact_size.y.max(breadcrumb_font(ui).size + 4.0).max(20.0);
    let side = 16.0;
    let (pad, gap) = (5.0, 4.0);
    // the button "…", part of the room given: what the steps get is what is left
    let button_w = if options.edit_button { breadcrumb_galley(ui, "…", 100.0, ui.visuals().text_color()).size().x + pad * 2.0 } else { 0.0 };
    let available = (available - button_w).max(0.0);
    let text_color = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let separator = breadcrumb_galley(ui, "›", 100.0, weak);
    let sep_w = separator.size().x + 6.0;
    let icon_w = if with_icons { side + gap } else { 0.0 };

    // what each folder takes in full, and the narrowest an ancestor gets: its icon and a few letters
    let full: Vec<f32> = steps
        .iter()
        .map(|(_, name)| pad * 2.0 + icon_w + breadcrumb_galley(ui, name, f32::INFINITY, text_color).size().x)
        .collect();
    let min = pad * 2.0 + icon_w + breadcrumb_galley(ui, "abc…", f32::INFINITY, text_color).size().x;
    let seps = sep_w * (steps.len() - 1) as f32;
    let last = *full.last().unwrap();
    let ancestors = &full[..full.len() - 1];
    let limit = cap(ancestors, (available - seps - last).max(0.0), min);
    let mut widths: Vec<f32> = ancestors.iter().map(|w| limit.map_or(*w, |c| w.min(c))).collect();
    // the folder itself is shortened only when even the shortened ancestors leave no room for it
    let room = available - seps - widths.iter().sum::<f32>();
    widths.push(last.min(room.max(min)));

    // never wider than the room given: the ancestors that do not fit even shortened are left out,
    // from the root, and the folder itself is cut last. A breadcrumb wider than max_width would
    // push what follows it out of the row, and a row that measures itself would never settle
    let mut first = 0;
    let mut total = widths.iter().sum::<f32>() + seps;
    while total > available && first < steps.len() - 1 {
        total -= widths[first] + sep_w;
        first += 1;
        let room = available - (total - widths[widths.len() - 1]);
        let end = widths.len() - 1;
        widths[end] = last.min(room.max(min));
        total = widths[first..].iter().sum::<f32>() + sep_w * (steps.len() - 1 - first) as f32;
    }
    if total > available {
        let end = widths.len() - 1;
        widths[end] = (widths[end] - (total - available)).max(0.0);
        total = available.max(0.0);
    }

    let (rect, _) = ui.allocate_exact_size(vec2(total + button_w, height), Sense::hover());
    let mut out = Elements::default();
    let edit_text = path.to_string_lossy().into_owned();
    let mut x = rect.left();
    for (i, ((step, name), width)) in steps.iter().zip(&widths).enumerate().skip(first) {
        let item = Rect::from_min_size(pos2(x, rect.top()), vec2(*width, height));
        x += width;
        let response = ui.interact(item, id.with(i), Sense::click());
        let is_last = i == steps.len() - 1;
        if is_last && options.edit_on_last_click {
            // the folder or the file itself: it is not a place to go to, it is the path to edit
            response.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                begin_edit(ui, &options.id, &edit_text);
                out.edit_started = true;
            }
        } else if response.clicked() {
            out.clicked = Some(step.to_string_lossy().into_owned());
        }
        out.hits.push((step.to_string_lossy().into_owned(), response.clone()));
        let shortened = *width < full[i] - 0.5;
        let color = if is_last { ui.visuals().strong_text_color() } else { text_color };

        // a shortened folder under the mouse is drawn in full above its neighbours
        let (painter, item) = if response.hovered() && shortened {
            let mut wide = Rect::from_min_size(item.min, vec2(full[i], height));
            let clip = ui.clip_rect();
            if wide.right() > clip.right() {
                wide = wide.translate(vec2(clip.right() - wide.right(), 0.0));
            }
            let painter = ui.ctx().layer_painter(LayerId::new(Order::Foreground, id.with("full")));
            painter.rect_filled(wide, 5.0, ui.visuals().window_fill);
            (painter, wide)
        } else {
            (ui.painter().clone(), item)
        };
        if response.hovered() {
            painter.rect_filled(item, 5.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let mut left = item.left() + pad;
        if with_icons {
            paint_icon(ui, &painter, step, Rect::from_center_size(pos2(left + side / 2.0, item.center().y), vec2(side, side)));
            left += side + gap;
        }
        let text = breadcrumb_galley(ui, name, item.right() - pad - left, color);
        painter.galley(pos2(left, item.center().y - text.size().y / 2.0), text, color);

        if !is_last {
            ui.painter().galley(
                pos2(x + 3.0, rect.center().y - separator.size().y / 2.0),
                separator.clone(),
                weak,
            );
            x += sep_w;
        }
    }
    if options.edit_button {
        let item = Rect::from_min_size(pos2(rect.right() - button_w, rect.top()), vec2(button_w, height));
        let response = ui.interact(item, id.with("edit"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.hovered() {
            ui.painter().rect_filled(item, 5.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let dots = breadcrumb_galley(ui, "…", 100.0, text_color);
        ui.painter().galley(pos2(item.left() + pad, item.center().y - dots.size().y / 2.0), dots, text_color);
        if response.clicked() {
            begin_edit(ui, &options.id, &edit_text);
            out.edit_started = true;
        }
    }
    out.editing = out.edit_started;
    out
}

/// Shows the name of a folder as a title that is also a menu of its ancestors, like the title of
/// a Finder window: a click opens the list of the folder and its ancestors up to the root.
pub fn combo(ui: &mut egui::Ui, path: &Path, options: &ComboOptions) -> Elements {
    let path = expand(path);
    let root = options.root.as_ref().map(|r| expand(r));
    let size = options.size;
    let id: Id = ui.make_persistent_id(("path_combo", options.id.clone()));

    let mut steps = steps(&path, root.as_deref());
    let Some((_, name)) = steps.last().cloned() else { return Elements::default() };
    steps.reverse(); // the folder first, then its parents

    let font = FontId::proportional(size);
    let strong = ui.visuals().strong_text_color();
    let side = (size * 1.05).round();
    let (pad, gap, chevron) = (6.0, 6.0, 12.0);
    let room = options.max_width.unwrap_or_else(|| ui.available_width());
    let text_room = (room - (pad + side + gap + gap + chevron + pad)).max(24.0);
    let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font.clone(), strong);
    job.wrap.max_width = text_room;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    let title = ui.painter().layout_job(job);
    let cut = title.rows.first().map_or(false, |r| r.ends_with_newline) || title.size().x >= text_room - 0.5;
    let height = (title.size().y + 8.0).max(side + 8.0);
    // the room of the icon and of the arrow is always kept, so nothing moves under the mouse
    let width = pad + side + gap + title.size().x + gap + chevron + pad;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let response = if cut { response.on_hover_text(name.clone()) } else { response };
    let mut out = Elements::default();
    out.hits.push((path.to_string_lossy().into_owned(), response.clone()));

    let popup = egui::Popup::menu(&response).style(finder_style::style::menu_style()).id(id.with("menu"));
    let open = egui::Popup::is_id_open(ui.ctx(), id.with("menu"));
    let painter = ui.painter();
    let text_y = rect.center().y - title.size().y / 2.0;
    if response.hovered() || open || options.always_icon {
        if response.hovered() || open {
            painter.rect_filled(rect, 8.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let icon = Rect::from_center_size(pos2(rect.left() + pad + side / 2.0, rect.center().y), vec2(side, side));
        paint_icon(ui, painter, &path, icon);
        painter.galley(pos2(icon.right() + gap, text_y), title.clone(), strong);
        paint_chevron(painter, pos2(rect.right() - pad - chevron / 2.0, rect.center().y), ui.visuals().text_color());
    } else {
        painter.galley(pos2(rect.left() + pad, text_y), title.clone(), strong);
    }

    // the list of the folder and its ancestors
    let row_h = 26.0;
    let body = TextStyle::Body.resolve(ui.style());
    let list_w = steps
        .iter()
        .map(|(_, n)| ui.painter().layout_no_wrap(n.clone(), body.clone(), strong).size().x)
        .fold(0.0, f32::max)
        + 22.0 + 18.0 + 8.0 + 24.0;
    let mut chosen = None;
    popup.width(list_w.max(width)).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, (step, step_name)) in steps.iter().enumerate() {
            let (row, row_response) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
            let hovered = row_response.hovered();
            let color = if hovered { ui.visuals().selection.stroke.color } else { ui.visuals().text_color() };
            if hovered {
                ui.painter().rect_filled(row, finder_style::style::fit_radius(ui.visuals(), 6.0), ui.visuals().selection.bg_fill);
            }
            if i == 0 {
                ui.painter().text(pos2(row.left() + 11.0, row.center().y), Align2::CENTER_CENTER, "✓", body.clone(), color);
            }
            let icon = Rect::from_center_size(pos2(row.left() + 22.0 + 9.0, row.center().y), vec2(18.0, 18.0));
            paint_icon(ui, ui.painter(), step, icon);
            ui.painter().text(pos2(icon.right() + 8.0, row.center().y), Align2::LEFT_CENTER, step_name, body.clone(), color);
            if row_response.clicked() && i > 0 {
                chosen = Some(step.to_string_lossy().into_owned());
            }
        }
    });
    out.clicked = chosen;
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    struct Run {
        ctx: egui::Context,
        pos: egui::Pos2,
    }

    impl Run {
        fn new() -> Self {
            Run { ctx: egui::Context::default(), pos: pos2(0.0, 0.0) }
        }

        /// One frame; `start` opens the field with that text first. Returns what the breadcrumb gave and its width
        fn frame(&mut self, events: Vec<egui::Event>, path: &Path, options: &BreadcrumbOptions, start: Option<&str>) -> (Elements, f32) {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 100.0))),
                events,
                ..Default::default()
            };
            let (mut out, mut width) = (Elements::default(), 0.0);
            let mut output = self.ctx.run_ui(input, |ui| {
                if let Some(text) = start {
                    begin_edit(ui, &options.id, text);
                }
                let before = ui.min_rect().width();
                out = breadcrumb(ui, path, options);
                width = ui.min_rect().width() - before;
            });
            output.textures_delta.clear();
            (out, width)
        }

        fn click(&mut self, at: egui::Pos2, path: &Path, options: &BreadcrumbOptions) -> Elements {
            use egui::{Event, PointerButton};
            let mods = egui::Modifiers::NONE;
            self.pos = at;
            self.frame(vec![Event::PointerMoved(at)], path, options, None);
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: mods }], path, options, None);
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: mods }], path, options, None).0
        }

        fn key(&mut self, key: egui::Key, path: &Path, options: &BreadcrumbOptions) -> Elements {
            let e = egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
            self.frame(vec![e], path, options, None).0
        }
    }

    fn temp() -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("finder-path-{}", std::process::id())).join("dossier");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("note.md");
        std::fs::write(&file, "x").unwrap();
        (dir, file)
    }

    fn options() -> BreadcrumbOptions {
        BreadcrumbOptions { icons: false, ..Default::default() }
    }

    #[test]
    fn a_click_on_the_last_element_edits_the_path_and_another_navigates() {
        let (dir, file) = temp();
        for path in [&dir, &file] {
            let o = options();
            let mut run = Run::new();
            let (out, _) = run.frame(vec![], path, &o, None);
            run.frame(vec![], path, &o, None);
            let (first, last) = (out.hits[out.hits.len() - 2].1.rect, out.hits.last().unwrap().1.rect);
            assert!(out.hits.last().unwrap().0.ends_with(path.file_name().unwrap().to_str().unwrap()));
            // a folder of the path: navigates
            let out = run.click(first.center(), path, &o);
            assert_eq!(out.clicked.as_deref(), Some(out.hits[out.hits.len() - 2].0.as_str()));
            assert!(!out.edit_started && !is_editing_after(&run, &o));
            // the last element: the field, no navigation
            let out = run.click(last.center(), path, &o);
            assert!(out.clicked.is_none() && out.edit_started && out.editing);
            let (out, _) = run.frame(vec![], path, &o, None);
            assert!(out.editing && out.hits.is_empty());
            // Escape gives it up
            run.frame(vec![], path, &o, None);
            let out = run.key(egui::Key::Escape, path, &o);
            assert!(out.edit_finished && !out.editing && out.clicked.is_none());
            assert!(!run.frame(vec![], path, &o, None).0.editing);
        }
    }

    fn is_editing_after(run: &Run, o: &BreadcrumbOptions) -> bool {
        let mut editing = false;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 100.0))), ..Default::default() };
        let mut output = run.ctx.run_ui(input, |ui| editing = is_editing(ui, &o.id));
        output.textures_delta.clear();
        editing
    }

    #[test]
    fn enter_goes_to_an_existing_folder_or_file_and_refuses_the_rest() {
        let (dir, file) = temp();
        let o = options();
        let shown = dir.join("sous");
        for (typed, ok) in [(file.to_string_lossy().into_owned(), true), (dir.to_string_lossy().into_owned(), true), (shown.to_string_lossy().into_owned(), false), (String::new(), false), ("   ".into(), false)] {
            let mut run = Run::new();
            run.frame(vec![], &dir, &o, Some(&typed));
            run.frame(vec![], &dir, &o, None);
            let out = run.key(egui::Key::Enter, &dir, &o);
            if ok {
                assert_eq!(out.clicked.as_deref(), Some(typed.as_str()));
                assert!(out.edit_finished && !out.invalid);
            } else {
                // nothing happens but the error, and the field stays
                assert!(out.clicked.is_none() && out.invalid && out.editing && !out.edit_finished, "{typed:?}");
                let (again, _) = run.frame(vec![], &dir, &o, None);
                assert!(again.editing);
                let out = run.key(egui::Key::Escape, &dir, &o);
                assert!(out.edit_finished);
            }
        }
    }

    #[test]
    fn the_button_is_inside_max_width_and_the_last_click_costs_nothing() {
        let (_, file) = temp();
        let long = file.join("a-very-long-folder-name/another-long-folder-name/and-a-last-one-that-is-long");
        for (button, max) in [(false, 300.0), (true, 300.0), (true, 120.0), (false, 120.0)] {
            let o = BreadcrumbOptions { edit_button: button, max_width: max, icons: false, ..Default::default() };
            let mut run = Run::new();
            let (_, width) = run.frame(vec![], &long, &o, None);
            let (_, width2) = run.frame(vec![], &long, &o, None);
            assert!(width2 <= max + 0.01, "button {button}: {width} {width2} > {max}");
        }
        // without the button the steps get all of the room; with it, less
        let fits = |button: bool| {
            let o = BreadcrumbOptions { edit_button: button, max_width: 5000.0, icons: false, ..Default::default() };
            let mut run = Run::new();
            let short = Path::new("/a/b");
            run.frame(vec![], short, &o, None);
            run.frame(vec![], short, &o, None).1
        };
        assert!(fits(true) > fits(false), "{} {}", fits(true), fits(false));
        // the button opens the field
        let o = BreadcrumbOptions { edit_button: true, edit_on_last_click: false, icons: false, ..Default::default() };
        let mut run = Run::new();
        let (out, w) = run.frame(vec![], &file, &o, None);
        run.frame(vec![], &file, &o, None);
        let last = out.hits.last().unwrap().1.rect;
        let out = run.click(pos2(last.right() + 3.0, last.center().y), &file, &o);
        assert!(out.edit_started, "{w}");
        // without edit_on_last_click the last element navigates
        let mut run = Run::new();
        let o = BreadcrumbOptions { edit_on_last_click: false, icons: false, ..Default::default() };
        let (out, _) = run.frame(vec![], &file, &o, None);
        run.frame(vec![], &file, &o, None);
        let out = run.click(out.hits.last().unwrap().1.rect.center(), &file, &o);
        assert!(out.clicked.is_some() && !out.edit_started);
    }
}
