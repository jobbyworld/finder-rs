//! The style of a tab: [`TabStyle`] is computed for one tab in one state ([`TabState`]) from the classes of the ui
//! the tab is drawn in ([`PILL`], [`JOINED`], [`SEPARATE`]), the options of the call (`given`), the tokens of the style
//! sheet (`tabs.*`, `pill_tabs.*`, see [`crate::tabs`]) and the visuals of the theme. It is the shape of the `ButtonStyle` of
//! egui 0.38 (a style provider that reads classes and a state, and gives the values already chosen), kept here because
//! the tabs of a dock are not egui buttons: `egui_tiles` calls the dock, which paints them with
//! [`crate::tab_paint::paint_tab`].
//!
//! The classes are the ones of egui ([`egui::class`]): a class put on a [`egui::UiBuilder`] is seen by every tab
//! drawn in that ui or in a ui below it ([`scope`]). The lookup order of a value is: the option of the call, the token
//! of the theme, the class, the default.
//!
//! ```ignore
//! tab_style::scope(ui, tab_style::PILL, |ui| tab_view(ui, &titles, active, &opts, content));
//! let style = TabStyle::resolve(&TabArgs::in_ui(ui).state(TabState { active: true, ..Default::default() }));
//! ```

use egui::class::{ClassName, Classes, HasClasses};
use egui::{Color32, Stroke, Ui, UiBuilder, Visuals};

use crate::dock_draw::{tab_foot, TAB_TOP_GAP};
use crate::tabs::{tokens, TabOutline, TabSet};

/// Pill tabs: a capsule floating in the bar, with the tokens `pill_tabs.*`
pub const PILL: ClassName = ClassName::from_static("finder::tab::pill");
/// The outline of the tab joined to its pane (the dock of finder-rs), unless a token or an option says otherwise
pub const JOINED: ClassName = ClassName::from_static("finder::tab::joined");
/// The outline of two open lines that meet at the bottom of the bar, unless a token or an option says otherwise
pub const SEPARATE: ClassName = ClassName::from_static("finder::tab::separate");

/// Runs `add` in a child ui that carries `class`: the tabs drawn in it have that class
pub fn scope<R>(ui: &mut Ui, class: ClassName, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    ui.scope_builder(UiBuilder::new().with_class(class), add)
}

/// What a tab is doing this frame
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct TabState {
    pub active: bool,
    /// the mouse is on the tab
    pub hovered: bool,
    /// the tab is dragged: nothing is drawn where it was
    pub dragging: bool,
    pub closable: bool,
}

/// What [`TabStyle::resolve`] reads
#[derive(Clone, Debug)]
pub struct TabArgs<'a> {
    pub visuals: &'a Visuals,
    pub classes: Classes,
    pub state: TabState,
    /// the options of the call, that win over the tokens
    pub given: TabSet,
}

impl<'a> TabArgs<'a> {
    /// No class, a tab at rest, nothing given
    pub fn new(visuals: &'a Visuals) -> Self {
        Self { visuals, classes: Classes::default(), state: TabState::default(), given: TabSet::default() }
    }

    /// The classes the ui and the uis above it carry (the nearest class of outline wins)
    pub fn in_ui(ui: &'a Ui) -> Self {
        let mut args = Self::new(ui.visuals());
        let stack = ui.stack();
        if stack.has_class(PILL.as_str()) {
            args.classes.add_class(PILL);
        }
        let outline = stack.iter().find_map(|node| node.classes.iter().rev().find(|c| c.as_str() == JOINED.as_str() || c.as_str() == SEPARATE.as_str()));
        if let Some(class) = outline {
            args.classes.add_class(class.clone());
        }
        args
    }

    pub fn class(mut self, class: ClassName) -> Self {
        self.classes.add_class(class);
        self
    }

    pub fn state(mut self, state: TabState) -> Self {
        self.state = state;
        self
    }

    pub fn given(mut self, given: TabSet) -> Self {
        self.given = given;
        self
    }

    pub fn has_class(&self, class: &ClassName) -> bool {
        self.classes.iter().any(|c| c == class)
    }

    /// The outline a class asks for (the last one added wins)
    fn outline_class(&self) -> Option<TabOutline> {
        self.classes.iter().rev().find_map(|c| {
            if *c == JOINED {
                Some(TabOutline::Joined)
            } else if *c == SEPARATE {
                Some(TabOutline::Separate)
            } else {
                None
            }
        })
    }
}

/// A light outline that contrasts with the theme
pub(crate) fn border(dark: bool, alpha: u8) -> Color32 {
    if dark {
        Color32::from_white_alpha(alpha)
    } else {
        Color32::from_black_alpha(alpha)
    }
}

/// The tint of the inactive tabs, which sets them apart from the active one
pub(crate) fn inactive_tint(dark: bool, hovered: bool) -> Color32 {
    let alpha = match (dark, hovered) {
        (true, false) => 70,
        (true, true) => 35,
        (false, false) => 20,
        (false, true) => 10,
    };
    Color32::from_black_alpha(alpha)
}

/// Every value of the look of a tab in one state, with the defaults in the places that nothing gives. `fill`,
/// `stroke` and `text` are the ones of `state`; the rest does not depend on it.
#[derive(Clone, Copy, Debug)]
pub struct TabStyle {
    /// the state this style was computed for
    pub state: TabState,
    pub pill: bool,
    pub fill: Color32,
    pub stroke: Stroke,
    /// the color of the title and of the icon
    pub text: Color32,
    /// background of the bar the tabs are in
    pub bar_fill: Color32,
    pub spacing: f32,
    pub title_spacing: f32,
    pub bar_height: f32,
    pub outline: TabOutline,
    pub radius: f32,
    /// none: [`tab_foot`] of the radius of the tab
    pub foot: Option<f32>,
    pub top_gap: f32,
    pub icon_size: f32,
    /// none: the caller's default text style
    pub font_size: Option<f32>,
    /// none: the stroke of the widgets of the theme for the state of the cross
    pub close_stroke: Option<Stroke>,
    /// none: the fills of the buttons of the theme
    pub arrow_hovered_fill: Option<Color32>,
    pub arrow_active_fill: Option<Color32>,
}

impl TabStyle {
    /// The radius of the feet of a tab whose corners have the radius `r`
    pub fn foot(&self, r: u8) -> f32 {
        self.foot.unwrap_or_else(|| tab_foot(r))
    }

    /// The style of a tab: the `given` set wins over the tokens of the theme, which win over the classes, which win
    /// over the defaults. The defaults depend on the outline (`Separate` when nothing gives it): `Separate` gives the
    /// first look of the dock, `Joined` the one of the dock of finder-rs (no tint on the inactive tabs, a light hover,
    /// the corners rounded by at least 6, a gap above the tabs).
    pub fn resolve(args: &TabArgs<'_>) -> TabStyle {
        let visuals = args.visuals;
        let pill = args.has_class(&PILL);
        let dark = visuals.dark_mode;
        let set = args.given.or(tokens(dark, pill));
        let outline = set.outline.or_else(|| args.outline_class()).unwrap_or_default();
        let joined = outline == TabOutline::Joined && !pill;
        let text = visuals.widgets.noninteractive.text_color();
        // pill: the active tab is the selection color and the others are bare; classic: the active tab has the
        // background of its pane (transparent), the others a dark tint. Joined: the active tab is the sheet of its
        // pane, the others show the bar through
        let active_fill = set.active_fill.unwrap_or(if pill {
            visuals.selection.bg_fill
        } else if joined {
            visuals.panel_fill
        } else {
            Color32::TRANSPARENT
        });
        let default_hovered = if pill {
            visuals.widgets.hovered.weak_bg_fill
        } else if joined {
            if dark { Color32::from_white_alpha(14) } else { active_fill.gamma_multiply(0.4) }
        } else {
            inactive_tint(dark, true)
        };
        let default_inactive_text = if joined {
            visuals.weak_text_color().gamma_multiply(if dark { 1.0 } else { 0.85 })
        } else {
            text.gamma_multiply(0.75)
        };
        let default_active_text = if pill {
            visuals.selection.stroke.color
        } else if joined {
            visuals.text_color()
        } else {
            visuals.widgets.active.text_color()
        };
        let inactive_fill = set.inactive_fill.unwrap_or(if pill || joined { Color32::TRANSPARENT } else { inactive_tint(dark, false) });
        let hovered_fill = set.hovered_fill.unwrap_or(default_hovered);
        let active_text = set.active_text.unwrap_or(default_active_text);
        let inactive_text = set.inactive_text.unwrap_or(default_inactive_text);
        let active_stroke = set.active_stroke.unwrap_or(if pill { Stroke::NONE } else { Stroke::new(1.0, border(dark, 45)) });
        let inactive_stroke = set.inactive_stroke.unwrap_or(if pill { Stroke::NONE } else { Stroke::new(1.0, border(dark, 25)) });
        let state = args.state;
        let (fill, stroke, text) = if state.active {
            (active_fill, active_stroke, active_text)
        } else if state.hovered {
            (hovered_fill, inactive_stroke, inactive_text)
        } else {
            (inactive_fill, inactive_stroke, inactive_text)
        };
        let theme_radius = f32::from(visuals.widgets.inactive.corner_radius.nw);
        TabStyle {
            state,
            pill,
            fill,
            stroke,
            text,
            bar_fill: set.bar_fill.unwrap_or(Color32::TRANSPARENT),
            spacing: set.spacing.unwrap_or(if pill { 4.0 } else { 2.0 }),
            title_spacing: set.title_spacing.unwrap_or(8.0),
            bar_height: set.bar_height.unwrap_or(24.0),
            outline,
            radius: set.radius.unwrap_or(if joined { theme_radius.max(6.0) } else { theme_radius }),
            foot: set.foot,
            top_gap: set.top_gap.unwrap_or(if joined { TAB_TOP_GAP } else { 0.0 }),
            icon_size: set.icon_size.unwrap_or(14.0),
            font_size: set.font_size,
            close_stroke: set.close_stroke,
            arrow_hovered_fill: set.arrow_hovered_fill.or(joined.then(|| Color32::from_white_alpha(20))),
            arrow_active_fill: set.arrow_active_fill.or(joined.then(|| Color32::from_white_alpha(32))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::{reset_tokens, update_tokens};

    /// the tokens are global: the tests that change them run one after the other
    use finder_style::TOKENS_TEST_LOCK as ONE_AT_A_TIME;

    fn active() -> TabState {
        TabState { active: true, ..Default::default() }
    }

    fn hovered() -> TabState {
        TabState { hovered: true, ..Default::default() }
    }

    #[test]
    fn given_wins_over_token_over_default() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let visuals = Visuals::dark();
        assert_eq!(TabStyle::resolve(&TabArgs::new(&visuals)).spacing, 2.0);
        assert_eq!(TabStyle::resolve(&TabArgs::new(&visuals).class(PILL)).spacing, 4.0);
        update_tokens(true, false, |t| t.spacing = Some(7.0));
        assert_eq!(TabStyle::resolve(&TabArgs::new(&visuals)).spacing, 7.0);
        let given = TabSet { spacing: Some(11.0), ..TabSet::default() };
        assert_eq!(TabStyle::resolve(&TabArgs::new(&visuals).given(given)).spacing, 11.0);
        reset_tokens();
    }

    #[test]
    fn the_state_picks_the_fill_the_stroke_and_the_text() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let v = Visuals::dark();
        let given = TabSet {
            active_fill: Some(Color32::RED),
            hovered_fill: Some(Color32::GREEN),
            inactive_fill: Some(Color32::BLUE),
            active_text: Some(Color32::WHITE),
            inactive_text: Some(Color32::GRAY),
            active_stroke: Some(Stroke::new(2.0, Color32::WHITE)),
            inactive_stroke: Some(Stroke::new(1.0, Color32::GRAY)),
            ..TabSet::default()
        };
        let of = |state| TabStyle::resolve(&TabArgs::new(&v).given(given).state(state));
        let (a, h, i) = (of(active()), of(hovered()), of(TabState::default()));
        assert_eq!((a.fill, h.fill, i.fill), (Color32::RED, Color32::GREEN, Color32::BLUE));
        assert_eq!((a.stroke.width, h.stroke.width, i.stroke.width), (2.0, 1.0, 1.0));
        assert_eq!((a.text, h.text, i.text), (Color32::WHITE, Color32::GRAY, Color32::GRAY));
        // the active one wins over the mouse on it
        assert_eq!(of(TabState { active: true, hovered: true, ..Default::default() }).fill, Color32::RED);
        // what does not depend on the state does not change with it
        assert_eq!((a.spacing, a.radius, a.bar_height), (i.spacing, i.radius, i.bar_height));
        assert!(a.state.active && !i.state.active);
    }

    #[test]
    fn the_outline_token_picks_the_defaults_of_its_variant() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let dark = Visuals::dark();
        let separate = TabStyle::resolve(&TabArgs::new(&dark));
        assert_eq!(separate.outline, TabOutline::Separate);
        assert_eq!(separate.top_gap, 0.0);
        assert_eq!(separate.fill, inactive_tint(true, false));
        assert_eq!(separate.arrow_hovered_fill, None);
        update_tokens(true, false, |t| t.outline = Some(TabOutline::Joined));
        let joined = TabStyle::resolve(&TabArgs::new(&dark));
        assert_eq!(joined.outline, TabOutline::Joined);
        assert_eq!(joined.fill, Color32::TRANSPARENT);
        assert_eq!(TabStyle::resolve(&TabArgs::new(&dark).state(hovered())).fill, Color32::from_white_alpha(14));
        assert_eq!(joined.arrow_hovered_fill, Some(Color32::from_white_alpha(20)));
        assert_eq!(joined.arrow_active_fill, Some(Color32::from_white_alpha(32)));
        assert_eq!(joined.top_gap, TAB_TOP_GAP);
        assert!(joined.radius >= 6.0);
        // light: the hover is the sheet of the active tab, fainter
        let light = Visuals::light();
        let given = TabSet { outline: Some(TabOutline::Joined), active_fill: Some(Color32::from_rgb(200, 100, 50)), ..TabSet::default() };
        assert_eq!(TabStyle::resolve(&TabArgs::new(&light).given(given).state(hovered())).fill, Color32::from_rgb(200, 100, 50).gamma_multiply(0.4));
        // the option of a call wins over the token
        let given = TabSet { outline: Some(TabOutline::Separate), ..TabSet::default() };
        assert_eq!(TabStyle::resolve(&TabArgs::new(&dark).given(given)).outline, TabOutline::Separate);
        reset_tokens();
    }

    #[test]
    fn a_class_gives_the_outline_under_the_token_and_the_option() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let dark = Visuals::dark();
        let outline = |args: TabArgs| TabStyle::resolve(&args).outline;
        assert_eq!(outline(TabArgs::new(&dark).class(JOINED)), TabOutline::Joined);
        assert_eq!(outline(TabArgs::new(&dark).class(SEPARATE)), TabOutline::Separate);
        // the last class wins
        assert_eq!(outline(TabArgs::new(&dark).class(SEPARATE).class(JOINED)), TabOutline::Joined);
        // the class brings the defaults of its variant
        assert_eq!(TabStyle::resolve(&TabArgs::new(&dark).class(JOINED)).top_gap, TAB_TOP_GAP);
        // the token wins over the class, the option over the token
        update_tokens(true, false, |t| t.outline = Some(TabOutline::Separate));
        assert_eq!(outline(TabArgs::new(&dark).class(JOINED)), TabOutline::Separate);
        let given = TabSet { outline: Some(TabOutline::Joined), ..TabSet::default() };
        assert_eq!(outline(TabArgs::new(&dark).class(SEPARATE).given(given)), TabOutline::Joined);
        reset_tokens();
    }

    #[test]
    fn the_ui_classes_reach_the_tabs_below_them() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let ctx = egui::Context::default();
        let seen = std::cell::RefCell::new(Vec::new());
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let outline = |ui: &Ui| TabStyle::resolve(&TabArgs::in_ui(ui));
            seen.borrow_mut().push((outline(ui).pill, outline(ui).outline));
            scope(ui, PILL, |ui| seen.borrow_mut().push((outline(ui).pill, outline(ui).outline)));
            scope(ui, JOINED, |ui| {
                seen.borrow_mut().push((outline(ui).pill, outline(ui).outline));
                // the nearest class of outline wins, a pill class farther up is still seen
                scope(ui, SEPARATE, |ui| seen.borrow_mut().push((outline(ui).pill, outline(ui).outline)));
                scope(ui, PILL, |ui| seen.borrow_mut().push((outline(ui).pill, outline(ui).outline)));
            });
        });
        output.textures_delta.clear();
        assert_eq!(
            seen.into_inner(),
            vec![
                (false, TabOutline::Separate),
                (true, TabOutline::Separate),
                (false, TabOutline::Joined),
                (false, TabOutline::Separate),
                (true, TabOutline::Joined),
            ]
        );
        reset_tokens();
    }

    #[test]
    fn the_new_tokens_follow_the_lookup_order() {
        let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        reset_tokens();
        let v = Visuals::light();
        let style = |given: TabSet| TabStyle::resolve(&TabArgs::new(&v).given(given));
        assert_eq!(style(TabSet::default()).icon_size, 14.0);
        assert_eq!(style(TabSet::default()).foot, None);
        assert_eq!(style(TabSet::default()).foot(6), tab_foot(6));
        update_tokens(false, false, |t| {
            t.radius = Some(10.0);
            t.foot = Some(5.0);
            t.top_gap = Some(3.0);
            t.icon_size = Some(16.0);
            t.font_size = Some(13.0);
            t.close_stroke = Some(Stroke::new(1.5, Color32::RED));
        });
        let l = style(TabSet::default());
        assert_eq!((l.radius, l.foot(6), l.top_gap, l.icon_size), (10.0, 5.0, 3.0, 16.0));
        assert_eq!(l.font_size, Some(13.0));
        assert_eq!(l.close_stroke, Some(Stroke::new(1.5, Color32::RED)));
        let l = style(TabSet { radius: Some(2.0), icon_size: Some(12.0), font_size: Some(15.0), ..TabSet::default() });
        assert_eq!((l.radius, l.icon_size, l.top_gap), (2.0, 12.0, 3.0));
        assert_eq!(l.font_size, Some(15.0));
        // the pill tabs have their own tokens
        assert_eq!(TabStyle::resolve(&TabArgs::new(&v).class(PILL)).radius, f32::from(v.widgets.inactive.corner_radius.nw));
        reset_tokens();
    }
}
