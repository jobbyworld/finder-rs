//! A title bar drawn by the app: the three buttons of the window at the left (close,
//! minimize, maximize) like macOS, and the resize of a window without a title bar of the system by its
//! edges.

use egui::{Color32, Sense, ViewportCommand};

/// Width of the zone along the edges of the window that resizes it
const EDGE: f32 = 5.0;

/// The window is maximized (or fullscreen)
pub fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false))
}

/// Maximizes the window, or restores the size and position it had before
pub fn toggle_maximized(ctx: &egui::Context) {
    let now = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!now));
}

/// What a double click on a title bar does: on macOS what the user chose in the settings of the system (the
/// `AppleActionOnDoubleClick` default: zoom, minimize or nothing), elsewhere maximize or restore
pub fn title_bar_double_click(ctx: &egui::Context) {
    #[cfg(target_os = "macos")]
    match crate::window::double_click_action() {
        crate::window::DoubleClick::Minimize => return ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
        crate::window::DoubleClick::Nothing => return,
        crate::window::DoubleClick::Zoom => {}
    }
    toggle_maximized(ctx);
}

/// Resize of the window by its edges: the cursor and `BeginResize`, to call once per frame for a window
/// without a title bar of the system. Does nothing when the window is maximized.
pub fn edge_resize(ctx: &egui::Context) {
    use egui::viewport::ResizeDirection as D;
    use egui::CursorIcon;
    if maximized(ctx) {
        return;
    }
    let rect = ctx.content_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    if !rect.contains(pos) {
        return;
    }
    let left = pos.x - rect.min.x < EDGE;
    let right = rect.max.x - pos.x < EDGE;
    let top = pos.y - rect.min.y < EDGE;
    let bottom = rect.max.y - pos.y < EDGE;
    let (dir, icon) = match (left, right, top, bottom) {
        (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeNeSw),
        (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeNwSe),
        (true, ..) => (D::West, CursorIcon::ResizeHorizontal),
        (_, true, ..) => (D::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (D::North, CursorIcon::ResizeVertical),
        (_, _, _, true) => (D::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(icon);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}

/// The three buttons of the window, like macOS: close (red), minimize (yellow) and maximize or restore
/// (green), `size` points wide with `gap` between them. Their symbols appear when the pointer is over
/// them; a window that is not active shows grey buttons.
pub fn window_controls(ui: &mut egui::Ui, size: f32, gap: f32) {
    let ctx = ui.ctx().clone();
    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    let is_max = maximized(&ctx);
    let dark = ui.visuals().dark_mode;
    let pixel = 1.0 / ctx.pixels_per_point();

    let total = egui::vec2(size * 3.0 + gap * 2.0, size);
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let group_hover = ui.rect_contains_pointer(rect);

    let buttons = [(Button::Close, &CLOSE), (Button::Minimize, &MINIMIZE), (Button::Zoom, &ZOOM)];
    for (n, (button, colors)) in buttons.into_iter().enumerate() {
        let center = egui::pos2(rect.min.x + size / 2.0 + n as f32 * (size + gap), rect.center().y);
        let hit = egui::Rect::from_center_size(center, egui::Vec2::splat(size));
        let response = ui.interact(hit, ui.scope_id().with(("window_controls", button)), Sense::click());
        let name = match button {
            Button::Close => "Fermer la fenêtre",
            Button::Minimize => "Réduire la fenêtre",
            Button::Zoom => "Agrandir la fenêtre",
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        let colors = if focused || group_hover { *colors } else if dark { INACTIVE_DARK } else { INACTIVE_LIGHT };
        let colors = if response.is_pointer_button_down_on() { colors.pressed() } else { colors };
        let painter = ui.painter();
        painter.add(egui::Shape::mesh(button_mesh(center, size / 2.0, &colors, pixel)));
        if !dark && !(focused || group_hover) {
            // a grey of a light theme on a light bar: a faint edge keeps the disc visible
            painter.circle_stroke(center, size / 2.0 - pixel / 2.0, egui::Stroke::new(pixel, Color32::from_black_alpha(26)));
        }
        if group_hover {
            symbol(painter, button, is_max, center, size);
        }
        if response.clicked() {
            match button {
                Button::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
                Button::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                Button::Zoom => toggle_maximized(&ctx),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq)]
enum Button {
    Close,
    Minimize,
    Zoom,
}

/// The colors of a window button, read from the buttons of macOS 26 (premultiplied: the grey ones are veils of
/// white or black over the bar). From the top: `top` at the edge, `body` from a third of the height, `bottom` at the
/// lower edge; `glow` lights the lower half from a point under the center (the light that goes through a glass
/// bead); `rim` is the thin light ring, bright at the top and the bottom, gone on the sides
#[derive(Clone, Copy, Debug)]
struct Colors {
    top: Color32,
    body: Color32,
    bottom: Color32,
    glow: Option<Color32>,
    rim: Color32,
}

impl Colors {
    /// darker while the button is held
    fn pressed(self) -> Colors {
        let dim = |c: Color32| {
            let k = 0.82;
            Color32::from_rgba_premultiplied((c.r() as f32 * k) as u8, (c.g() as f32 * k) as u8, (c.b() as f32 * k) as u8, c.a())
        };
        Colors { top: dim(self.top), body: dim(self.body), bottom: dim(self.bottom), glow: self.glow.map(dim), rim: dim(self.rim) }
    }
}

const CLOSE: Colors = Colors {
    top: Color32::from_rgb(232, 111, 98),
    body: Color32::from_rgb(227, 93, 77),
    bottom: Color32::from_rgb(227, 93, 77),
    glow: Some(Color32::from_rgb(224, 116, 105)),
    rim: Color32::from_rgb(255, 166, 154),
};
const MINIMIZE: Colors = Colors {
    top: Color32::from_rgb(239, 186, 58),
    body: Color32::from_rgb(240, 182, 0),
    bottom: Color32::from_rgb(240, 182, 0),
    glow: Some(Color32::from_rgb(248, 211, 90)),
    rim: Color32::from_rgb(255, 232, 110),
};
const ZOOM: Colors = Colors {
    top: Color32::from_rgb(109, 196, 68),
    body: Color32::from_rgb(78, 186, 0),
    bottom: Color32::from_rgb(78, 186, 0),
    glow: Some(Color32::from_rgb(116, 196, 84)),
    rim: Color32::from_rgb(160, 240, 124),
};
/// a window that is not active, dark theme: a veil of white, lighter at the top
const INACTIVE_DARK: Colors = Colors {
    top: Color32::from_rgba_premultiplied(50, 50, 50, 50),
    body: Color32::from_rgba_premultiplied(48, 48, 48, 48),
    bottom: Color32::from_rgba_premultiplied(38, 38, 38, 38),
    glow: None,
    rim: Color32::from_rgba_premultiplied(185, 185, 185, 185),
};
/// a window that is not active, light theme: a veil of black, the rim white
const INACTIVE_LIGHT: Colors = Colors {
    top: Color32::from_black_alpha(26),
    body: Color32::from_black_alpha(30),
    bottom: Color32::from_black_alpha(40),
    glow: None,
    rim: Color32::from_rgba_premultiplied(230, 230, 230, 230),
};

/// The symbols, as on macOS: a dark tint of the color of the button
const CLOSE_SYMBOL: Color32 = Color32::from_rgb(137, 0, 0);
const MINIMIZE_SYMBOL: Color32 = Color32::from_rgb(172, 59, 0);
const ZOOM_SYMBOL: Color32 = Color32::from_rgb(0, 87, 0);

/// The color of the button at `(u, v)`, a point of the unit disc (v down)
fn shade(colors: &Colors, u: f32, v: f32) -> Color32 {
    let t = (v + 1.0) / 2.0;
    let mut color = if t < 0.3 { colors.top.lerp_to_gamma(colors.body, t / 0.3) } else { colors.body.lerp_to_gamma(colors.bottom, (t - 0.3) / 0.7) };
    if let Some(glow) = colors.glow {
        let distance = (u * u * 1.1 + (v - 0.5) * (v - 0.5) * 1.6).sqrt();
        let g = (1.0 - distance / 0.95).clamp(0.0, 1.0);
        color = color.lerp_to_gamma(glow, (g * g * (3.0 - 2.0 * g)).min(1.0));
    }
    // the rim: a band along the edge, two pixels at the size of macOS, its light follows the height (none on the
    // sides); the outer pixel is paler still
    let rho = (u * u + v * v).sqrt();
    let height = v.abs().powf(1.6);
    let band = ((rho - 0.82) / 0.07).clamp(0.0, 1.0);
    let color = color.lerp_to_gamma(colors.rim, band * band * (3.0 - 2.0 * band) * height);
    let a = colors.rim.a();
    let outer = ((rho - 0.93) / 0.04).clamp(0.0, 1.0);
    color.lerp_to_gamma(Color32::from_rgba_premultiplied(a, a, a, a), 0.35 * outer * height)
}

/// The disc of a button: rings of vertices whose colors are those of [`shade`], and a band one pixel wide at the edge
/// that fades out (the antialiasing of egui, which a mesh does not get)
fn button_mesh(center: egui::Pos2, radius: f32, colors: &Colors, pixel: f32) -> egui::Mesh {
    const SIDES: u32 = 64;
    let edge = (1.0 - pixel / (2.0 * radius)).max(0.5);
    let outer = 1.0 + pixel / (2.0 * radius);
    let rings = [0.25, 0.45, 0.6, 0.72, 0.8, 0.86, 0.9, 0.94, 0.97, edge];
    let mut mesh = egui::Mesh::default();
    let at = |rho: f32, k: u32| {
        let angle = k as f32 / SIDES as f32 * std::f32::consts::TAU;
        (rho * angle.cos(), rho * angle.sin())
    };
    let vertex = |mesh: &mut egui::Mesh, u: f32, v: f32, color: Color32| {
        mesh.colored_vertex(center + egui::vec2(u, v) * radius, color);
    };
    vertex(&mut mesh, 0.0, 0.0, shade(colors, 0.0, 0.0));
    for &rho in rings.iter().filter(|r| **r < edge).chain(std::iter::once(&edge)) {
        for k in 0..SIDES {
            let (u, v) = at(rho, k);
            vertex(&mut mesh, u, v, shade(colors, u, v));
        }
    }
    for k in 0..SIDES {
        let (u, v) = at(outer, k);
        vertex(&mut mesh, u, v, Color32::TRANSPARENT);
    }
    let ring_count = (mesh.vertices.len() as u32 - 1) / SIDES;
    for k in 0..SIDES {
        let next = (k + 1) % SIDES;
        mesh.add_triangle(0, 1 + k, 1 + next);
        for ring in 0..ring_count - 1 {
            let (a, b) = (1 + ring * SIDES, 1 + (ring + 1) * SIDES);
            mesh.add_triangle(a + k, b + k, b + next);
            mesh.add_triangle(a + k, b + next, a + next);
        }
    }
    mesh
}

/// The symbol of a button, `size` the width of the button: × to close, − to minimize, two triangles to zoom (pointing
/// out, or in when the window is maximized)
fn symbol(painter: &egui::Painter, button: Button, maximized: bool, center: egui::Pos2, size: f32) {
    let p = |x: f32, y: f32| center + egui::vec2(x, y) * size;
    match button {
        Button::Close => {
            let stroke = egui::Stroke::new(0.17 * size, CLOSE_SYMBOL);
            painter.line_segment([p(-0.18, -0.18), p(0.18, 0.18)], stroke);
            painter.line_segment([p(-0.18, 0.18), p(0.18, -0.18)], stroke);
        }
        Button::Minimize => {
            let rect = egui::Rect::from_center_size(center, egui::vec2(0.57, 0.14) * size);
            painter.rect_filled(rect, 0.07 * size, MINIMIZE_SYMBOL);
        }
        Button::Zoom => {
            let fill = |points: Vec<egui::Pos2>| {
                painter.add(egui::Shape::convex_polygon(points, ZOOM_SYMBOL, egui::Stroke::NONE));
            };
            let (s, l) = (0.214, 0.286);
            if maximized {
                // restore: the right angles toward the center
                let (g, l) = (0.06, 0.25);
                fill(vec![p(-g, -g), p(-g - l, -g), p(-g, -g - l)]);
                fill(vec![p(g, g), p(g + l, g), p(g, g + l)]);
            } else {
                fill(vec![p(-s, -s), p(-s + l, -s), p(-s, -s + l)]);
                fill(vec![p(s, s), p(s - l, s), p(s, s - l)]);
            }
        }
    }
}
