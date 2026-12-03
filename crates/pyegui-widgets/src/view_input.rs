//! What the lists, the trees and the grids share, without the files: the keys of a view, the arrows locked while it
//! has the focus, the colors of a selected item and the dots of the badges.

use egui::{pos2, Color32, EventFilter, Id, Key};

/// The colors of a selected item: full when the view has the keyboard, faint otherwise
pub fn selection_colors(ui: &egui::Ui, focused: bool) -> (Color32, Color32) {
    let v = ui.visuals();
    if focused {
        (v.selection.bg_fill, v.selection.stroke.color)
    } else {
        (v.text_color().gamma_multiply(0.15), v.strong_text_color())
    }
}

/// The keys of a view, read once per frame when it has the focus
#[derive(Default)]
pub struct Keys {
    pub down: bool,
    pub up: bool,
    pub left: bool,
    pub right: bool,
    pub home: bool,
    pub end: bool,
    pub page_up: bool,
    pub page_down: bool,
    pub enter: bool,
    pub select_all: bool,
    pub parent: bool,
    pub shift: bool,
    pub text: String,
}

pub fn read_keys(ui: &egui::Ui) -> Keys {
    ui.input(|i| {
        let m = i.modifiers;
        let mut keys = Keys {
            down: i.key_pressed(Key::ArrowDown) && !m.command,
            up: i.key_pressed(Key::ArrowUp) && !m.command,
            left: i.key_pressed(Key::ArrowLeft),
            right: i.key_pressed(Key::ArrowRight),
            home: i.key_pressed(Key::Home),
            end: i.key_pressed(Key::End),
            page_up: i.key_pressed(Key::PageUp),
            page_down: i.key_pressed(Key::PageDown),
            // Cmd+Down opens like Enter, as in the Finder
            enter: i.key_pressed(Key::Enter) || (m.command && i.key_pressed(Key::ArrowDown)),
            select_all: m.command && i.key_pressed(Key::A),
            parent: m.command && i.key_pressed(Key::ArrowUp),
            shift: m.shift,
            text: String::new(),
        };
        if !m.command && !m.ctrl {
            for event in &i.events {
                if let egui::Event::Text(t) = event {
                    keys.text.push_str(t);
                }
            }
        }
        keys
    })
}

/// The view takes the arrows while it has the focus, Tab still moves to the next widget
pub fn lock_arrows(ui: &egui::Ui, id: Id) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                tab: false,
                escape: false,
                horizontal_arrows: true,
                vertical_arrows: true,
            },
        )
    });
}

/// The dots of the badges, from `left` to the right, centered on `y`
pub fn paint_dots(ui: &egui::Ui, colors: &[Color32], left: f32, y: f32, size: f32) {
    for (i, color) in colors.iter().enumerate() {
        let center = pos2(left + size / 2.0 + i as f32 * (size + 3.0), y);
        ui.painter().circle_filled(center, size / 2.0, *color);
    }
}

pub fn dots_width(colors: &[Color32], size: f32) -> f32 {
    if colors.is_empty() {
        0.0
    } else {
        colors.len() as f32 * (size + 3.0) - 3.0
    }
}

static FOCUSED_TERMINAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A terminal that has the keyboard tells it here, so that the views leave it the keys (see `terminal_focused`)
pub fn set_focused_terminal(id: u64) {
    FOCUSED_TERMINAL.store(id, std::sync::atomic::Ordering::Relaxed);
}

/// True when a terminal has the keyboard focus
pub fn terminal_focused(ctx: &egui::Context) -> bool {
    let id = FOCUSED_TERMINAL.load(std::sync::atomic::Ordering::Relaxed);
    id != 0 && ctx.memory(|m| m.focused()).map(|focused| focused.value()) == Some(id)
}
