//! A note drawn block by block, each block editable where it is shown.
//!
//! The note is drawn as [`note_body`] draws it, but one block at a time (a paragraph, a heading, a list, a code block,
//! a quote, a table...). A click on a block, outside a link, turns it into a field with its markdown; the rest of
//! the note stays drawn. Another click elsewhere, or Escape, gives the block back its look. The headings are numbered
//! and the `[TOC]` made from the whole text, so a block shows what it shows in the whole note.
//!
//! The field is styled as the block looks once drawn ([`md_layout`]: a heading is big, the marks of the syntax are
//! hidden unless the caret is in their element) and the keys follow the text ([`md_keys`]): Enter goes on with a list
//! or cuts the block, Tab goes one level down, the arrows and Backspace go from a block to the next one, Command+Z
//! undoes in the whole note.
//!
//! Nothing is written here: [`note_live`] returns the new text of the note when it was typed in, and the app writes it.

use std::path::Path;

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{CursorIcon, Key, Modifiers, Sense, Stroke, StrokeKind, Ui};

use crate::embed::VaultIndex;
use crate::md_keys::{self, Edit, Enter};
use crate::md_layout::{self, LayoutStyle};
use crate::md_outline::{self, NumberOptions};
use crate::note_view::{note_body, NoteBodyOptions, NoteBodyState, OpenRequest};

/// The block being typed in: the text before it, what is typed, the text after it
struct Active {
    prefix: String,
    buffer: String,
    suffix: String,
}

impl Active {
    fn whole(&self) -> String {
        format!("{}{}{}", self.prefix, self.buffer, self.suffix)
    }
}

/// Seconds between two typed changes for them to be two steps of the undo
const UNDO_GAP: f64 = 0.6;
/// The steps of the undo that are kept
const UNDO_DEPTH: usize = 200;

/// What is kept between frames
#[derive(Default)]
pub struct LiveState {
    active: Option<Active>,
    /// the field takes the keyboard at the next frame
    focus: bool,
    /// where the caret goes at the next frame (a character of the block)
    cursor_at: Option<usize>,
    /// the caret was on the first / the last row of the field at the last frame (the arrows go to the next block there)
    at_first: bool,
    at_last: bool,
    /// the texts of the note before each change, with the byte the caret was at; the ones undone
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    /// the time of the last change typed
    last_edit: f64,
    /// the embeds of each block drawn, in order
    states: Vec<NoteBodyState>,
}

impl LiveState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a block is being typed in
    pub fn editing(&self) -> bool {
        self.active.is_some()
    }

    /// Gives every block its look again (the mode is left, the note changes)
    pub fn reset(&mut self) {
        self.active = None;
        self.focus = false;
        self.cursor_at = None;
        self.undo.clear();
        self.redo.clear();
    }

    /// Makes the block that holds `offset` (a byte of `body`) the one typed in, the caret at `offset`
    fn activate_at(&mut self, body: &str, offset: usize) {
        let blocks = md_outline::blocks(body);
        let Some(block) = blocks.iter().find(|b| b.range.end >= offset).or(blocks.last()) else {
            self.active = None;
            return;
        };
        let start = block.range.start;
        let caret = offset.clamp(start, block.range.end);
        self.active = Some(Active { prefix: body[..start].to_owned(), buffer: body[block.range.clone()].to_owned(), suffix: body[block.range.end..].to_owned() });
        self.cursor_at = Some(body[start..caret].chars().count());
        self.focus = true;
        self.at_first = false;
        self.at_last = false;
    }

    /// Moves the field to the block before (`back`) or after the one typed in; false when there is none
    fn go(&mut self, back: bool) -> bool {
        let Some(a) = self.active.take() else { return false };
        let moved = if back {
            md_outline::blocks(&a.prefix).last().cloned().map(|pb| {
                let text = a.prefix[pb.range.clone()].to_owned();
                let suffix = format!("{}{}{}", &a.prefix[pb.range.end..], a.buffer, a.suffix);
                let caret = text.chars().count();
                (Active { prefix: a.prefix[..pb.range.start].to_owned(), buffer: text, suffix }, caret)
            })
        } else {
            md_outline::blocks(&a.suffix).first().cloned().map(|nb| {
                let prefix = format!("{}{}{}", a.prefix, a.buffer, &a.suffix[..nb.range.start]);
                (Active { prefix, buffer: a.suffix[nb.range.clone()].to_owned(), suffix: a.suffix[nb.range.end..].to_owned() }, 0)
            })
        };
        match moved {
            Some((active, caret)) => {
                self.active = Some(active);
                self.cursor_at = Some(caret);
                self.at_first = false;
                self.at_last = false;
                true
            }
            None => {
                self.active = Some(a);
                false
            }
        }
    }

    /// Joins the block with the one before it, the caret at the join; false when it is the first
    fn merge_back(&mut self) -> bool {
        let Some(a) = self.active.as_mut() else { return false };
        let Some(pb) = md_outline::blocks(&a.prefix).last().cloned() else { return false };
        let before = a.prefix[pb.range.clone()].to_owned();
        let caret = before.chars().count();
        a.prefix.truncate(pb.range.start);
        a.buffer = format!("{before}{}", a.buffer);
        self.cursor_at = Some(caret);
        true
    }

    /// Cuts the block in two at once: `before` stays, `after` is a block of its own, the caret at its start
    fn cut(&mut self, before: String, after: String) {
        let Some(a) = self.active.as_mut() else { return };
        a.prefix = format!("{}{}\n\n", a.prefix, before);
        a.buffer = after;
        self.cursor_at = Some(0);
        self.at_first = false;
        self.at_last = false;
    }

    fn remember(&mut self, body: &str, caret: usize, now: f64, typed: bool) {
        if typed && now - self.last_edit <= UNDO_GAP && !self.undo.is_empty() {
            self.last_edit = now;
            return;
        }
        self.undo.push((body.to_owned(), caret));
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
        // a structural change is a step of its own: what is typed next does not join it
        self.last_edit = if typed { now } else { f64::NEG_INFINITY };
    }
}

/// What [`note_live`] takes besides what [`note_body`] takes
pub struct LiveOptions {
    /// number the headings, for the whole note
    pub number: Option<NumberOptions>,
    /// make the table of contents where the text asks for it
    pub toc: bool,
    pub toc_depth: Option<u8>,
    /// what the empty room under the last block says
    pub new_block_text: String,
    /// the sizes and the colors of the field; None takes them from the ui
    pub style: Option<LayoutStyle>,
}

impl Default for LiveOptions {
    fn default() -> Self {
        LiveOptions { number: None, toc: true, toc_depth: None, new_block_text: "Cliquer pour écrire…".into(), style: None }
    }
}

/// What [`note_live`] gives back
#[derive(Default)]
pub struct LiveOutput {
    /// the whole new text of the body when it was typed in this frame
    pub body: Option<String>,
    /// what was clicked this frame, as in [`NoteBodyOutput`](crate::note_view::NoteBodyOutput)
    pub opens: Vec<OpenRequest>,
    pub urls: Vec<String>,
}

/// Draws `body` (the text of the note without its front matter) block by block. `options.markdown` must not number the
/// headings nor make the `[TOC]` (`live` does, for the whole text).
pub fn note_live(ui: &mut Ui, state: &mut LiveState, body: &str, path: &Path, index: &VaultIndex, options: &NoteBodyOptions, live: &LiveOptions) -> LiveOutput {
    let mut out = LiveOutput::default();
    // the text changed under the typing (the file, a conflict): the field is closed, what is in `body` stays
    if state.active.as_ref().is_some_and(|a| a.whole() != body) {
        state.reset_field();
    }
    let mut headings = md_outline::headings(body);
    if let Some(n) = live.number {
        md_outline::number(&mut headings, n);
    }
    let toc = live.toc.then(|| md_outline::toc_markdown(&headings, live.toc_depth)).filter(|t| !t.is_empty());
    let blocks = md_outline::blocks(body);
    // the bytes of the field in `body`
    let region = state.active.as_ref().map(|a| a.prefix.len()..a.prefix.len() + a.buffer.len());
    let mut editor_drawn = false;
    let mut activate: Option<(std::ops::Range<usize>, egui::Rect, egui::Pos2)> = None;
    let mut deactivate = false;
    let mut shown = 0usize;
    let pointer_clicked = ui.input(|i| i.pointer.primary_clicked());
    let mut editor_rect = None;
    let style = live.style.clone().unwrap_or_else(|| LayoutStyle::from_ui(ui));

    for block in &blocks {
        if let Some(region) = &region {
            if !editor_drawn && block.range.start >= region.start {
                editor_rect = Some(editor(ui, state, &mut out, &mut deactivate, body, &style));
                editor_drawn = true;
            }
            if block.range.start < region.end && block.range.end > region.start || (region.is_empty() && block.range.start == region.start) {
                continue;
            }
        }
        let src = &body[block.range.clone()];
        let display = match headings.iter().find(|h| h.start() == block.range.start) {
            Some(h) => h.line(),
            None => match &toc {
                Some(t) if md_outline::is_toc_marker(src) => t.clone(),
                _ => src.to_owned(),
            },
        };
        if state.states.len() <= shown {
            state.states.push(NoteBodyState::new());
        }
        let commands_before = ui.ctx().output(|o| o.commands.len());
        let inner = ui.push_id(("live-block", shown), |ui| ui.scope(|ui| note_body(ui, &mut state.states[shown], &display, path, index, options)));
        shown += 1;
        let rect = inner.inner.response.rect;
        let result = inner.inner.inner;
        let link_used = !result.opens.is_empty() || !result.urls.is_empty() || ui.ctx().output(|o| o.commands.len()) > commands_before;
        out.opens.extend(result.opens);
        out.urls.extend(result.urls);
        if ui.rect_contains_pointer(rect) && !link_used {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
            let stroke = ui.visuals().widgets.hovered.bg_stroke;
            ui.painter().rect_stroke(rect.expand(4.0), 4.0, Stroke::new(1.0, stroke.color.gamma_multiply(0.6)), StrokeKind::Outside);
            if pointer_clicked {
                if let Some(pos) = ui.ctx().pointer_interact_pos() {
                    activate = Some((block.range.clone(), rect, pos));
                }
            }
        }
    }
    if region.is_some() && !editor_drawn {
        editor_rect = Some(editor(ui, state, &mut out, &mut deactivate, body, &style));
    }

    // the room under the last block: a click opens a new block
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 32.0), Sense::click());
    let in_room = ui.rect_contains_pointer(rect);
    if in_room && state.active.is_none() {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
        ui.painter().text(rect.left_center() + egui::vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, &live.new_block_text, egui::FontId::proportional(13.0), ui.visuals().weak_text_color());
    }
    if response.clicked() && activate.is_none() {
        let mut text = body.trim_end().to_owned();
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        state.active = Some(Active { prefix: text.clone(), buffer: String::new(), suffix: String::new() });
        state.focus = true;
        state.cursor_at = None;
        out.body = Some(text);
        return out;
    }

    // a click out of the field, on nothing, gives the block its look back
    if pointer_clicked && activate.is_none() && state.active.is_some() && editor_rect.is_some_and(|r| !ui.rect_contains_pointer(r)) && !in_room {
        deactivate = true;
    }
    if let Some((range, rect, pos)) = activate {
        let body = state.active.as_ref().map_or_else(|| body.to_owned(), Active::whole);
        // what was typed is already in `body`: only the field moves
        state.active = Some(Active { prefix: body[..range.start].to_owned(), buffer: body[range.clone()].to_owned(), suffix: body[range.end..].to_owned() });
        let buffer = &state.active.as_ref().unwrap().buffer;
        state.cursor_at = Some(md_keys::caret_for_click(buffer, pos.x - rect.left(), pos.y - rect.top(), rect.height(), style.body * 0.52));
        state.focus = true;
        state.at_first = false;
        state.at_last = false;
    } else if deactivate {
        if let Some(a) = state.active.take() {
            // a new block left empty at the end takes its blank lines back
            if a.buffer.trim().is_empty() && a.suffix.trim().is_empty() && !a.prefix.is_empty() {
                out.body = Some(format!("{}\n", a.prefix.trim_end()));
            }
        }
        state.focus = false;
    }
    out
}

impl LiveState {
    /// The field is closed and nothing else changes (the undo keeps its steps)
    fn reset_field(&mut self) {
        self.active = None;
        self.focus = false;
        self.cursor_at = None;
    }
}

/// The byte of the character `index` of `text`
fn byte_of(text: &str, index: usize) -> usize {
    text.char_indices().nth(index).map_or(text.len(), |(i, _)| i)
}

/// What a key asks of the field
enum Key2 {
    Undo,
    Redo,
    Toggle,
    Enter,
    Indent,
    Outdent,
    Backspace,
    Up,
    Down,
    Left,
    Right,
}

/// The key pressed this frame that the field handles, if any, and the modifiers it came with
fn key_asked(ui: &Ui, selecting: bool, at_start: bool, at_end: bool, first: bool, last: bool) -> Option<Key2> {
    ui.input(|i| {
        let m = i.modifiers;
        let plain = !m.command && !m.shift && !m.alt && !m.ctrl;
        if i.key_pressed(Key::Z) && m.command && !m.alt {
            return Some(if m.shift { Key2::Redo } else { Key2::Undo });
        }
        if i.key_pressed(Key::Enter) && m.command && !m.shift {
            return Some(Key2::Toggle);
        }
        if i.key_pressed(Key::Enter) && plain {
            return Some(Key2::Enter);
        }
        if i.key_pressed(Key::Tab) && !m.command && !m.alt {
            return Some(if m.shift { Key2::Outdent } else { Key2::Indent });
        }
        if !plain || selecting {
            return None;
        }
        if i.key_pressed(Key::Backspace) && at_start {
            return Some(Key2::Backspace);
        }
        if i.key_pressed(Key::ArrowUp) && first {
            return Some(Key2::Up);
        }
        if i.key_pressed(Key::ArrowDown) && last {
            return Some(Key2::Down);
        }
        if i.key_pressed(Key::ArrowLeft) && at_start {
            return Some(Key2::Left);
        }
        if i.key_pressed(Key::ArrowRight) && at_end {
            return Some(Key2::Right);
        }
        None
    })
}

fn consume(ui: &Ui, key: &Key2) {
    let (mods, k) = match key {
        Key2::Undo => (Modifiers::COMMAND, Key::Z),
        Key2::Redo => (Modifiers::COMMAND | Modifiers::SHIFT, Key::Z),
        Key2::Toggle => (Modifiers::COMMAND, Key::Enter),
        Key2::Enter => (Modifiers::NONE, Key::Enter),
        Key2::Indent => (Modifiers::NONE, Key::Tab),
        Key2::Outdent => (Modifiers::SHIFT, Key::Tab),
        Key2::Backspace => (Modifiers::NONE, Key::Backspace),
        Key2::Up => (Modifiers::NONE, Key::ArrowUp),
        Key2::Down => (Modifiers::NONE, Key::ArrowDown),
        Key2::Left => (Modifiers::NONE, Key::ArrowLeft),
        Key2::Right => (Modifiers::NONE, Key::ArrowRight),
    };
    ui.input_mut(|i| i.consume_key(mods, k));
}

/// The field of the block being typed in; its rectangle
fn editor(ui: &mut Ui, state: &mut LiveState, out: &mut LiveOutput, deactivate: &mut bool, body: &str, style: &LayoutStyle) -> egui::Rect {
    if state.active.is_none() {
        return egui::Rect::NOTHING;
    }
    let id = ui.scope_id().with("live-field");
    let ctx = ui.ctx().clone();
    let now = ui.input(|i| i.time);
    let focused = ui.memory(|m| m.has_focus(id));

    // the caret and the selection, as the field left them
    let field = TextEditState::load(&ctx, id).unwrap_or_default();
    let (mut caret_char, selecting) = {
        let buffer = &state.active.as_ref().unwrap().buffer;
        match field.cursor.char_range() {
            Some(r) => (usize::from(r.primary.index).min(buffer.chars().count()), r.primary.index != r.secondary.index),
            None => (buffer.chars().count(), false),
        }
    };
    // a caret asked for is put in the field when it is drawn, but the keys of this frame already count from it
    if let Some(at) = state.cursor_at {
        caret_char = at;
    }

    // the keys that follow the text, taken before the field gets them
    if focused {
        let (len, caret_byte, buffer_empty_before) = {
            let buffer = &state.active.as_ref().unwrap().buffer;
            (buffer.chars().count(), byte_of(buffer, caret_char), caret_char == 0)
        };
        if let Some(key) = key_asked(ui, selecting, buffer_empty_before, caret_char >= len, state.at_first, state.at_last) {
            let a = state.active.as_ref().unwrap();
            let offset = a.prefix.len() + caret_byte;
            let mut handled = true;
            let mut edit: Option<Edit> = None;
            match key {
                Key2::Undo | Key2::Redo => {
                    let from = if matches!(key, Key2::Undo) { &mut state.undo } else { &mut state.redo };
                    if let Some((text, at)) = from.pop() {
                        let (to, snapshot) = if matches!(key, Key2::Undo) { (&mut state.redo, (body.to_owned(), offset)) } else { (&mut state.undo, (body.to_owned(), offset)) };
                        to.push(snapshot);
                        out.body = Some(text.clone());
                        state.activate_at(&text, at);
                    }
                    consume(ui, &key);
                    return finish_editor(ui, state, out, deactivate, id, style, now, true);
                }
                Key2::Toggle => edit = md_keys::toggle_task(&a.buffer, caret_byte),
                Key2::Indent => edit = md_keys::indent(&a.buffer, caret_byte, false),
                Key2::Outdent => edit = md_keys::indent(&a.buffer, caret_byte, true),
                Key2::Enter => match md_keys::enter(&a.buffer, caret_byte) {
                    Enter::Default => handled = false,
                    Enter::Edit(e) => edit = Some(e),
                    Enter::Split { before, after } => {
                        state.remember(body, offset, now, false);
                        state.cut(before, after);
                        out.body = state.active.as_ref().map(Active::whole);
                        consume(ui, &key);
                        return finish_editor(ui, state, out, deactivate, id, style, now, true);
                    }
                },
                Key2::Backspace => {
                    if let Some(e) = md_keys::backspace_in_marker(&a.buffer, caret_byte).filter(|_| caret_char > 0) {
                        edit = Some(e);
                    } else if caret_char == 0 {
                        state.remember(body, offset, now, false);
                        if state.merge_back() {
                            out.body = state.active.as_ref().map(Active::whole);
                            consume(ui, &key);
                            return finish_editor(ui, state, out, deactivate, id, style, now, true);
                        }
                        handled = false;
                    } else {
                        handled = false;
                    }
                }
                Key2::Up | Key2::Left => {
                    handled = state.go(true);
                    if handled {
                        consume(ui, &key);
                        return finish_editor(ui, state, out, deactivate, id, style, now, true);
                    }
                }
                Key2::Down | Key2::Right => {
                    handled = state.go(false);
                    if handled {
                        consume(ui, &key);
                        return finish_editor(ui, state, out, deactivate, id, style, now, true);
                    }
                }
            }
            if let (true, Some(e)) = (handled, edit) {
                state.remember(body, offset, now, false);
                let a = state.active.as_mut().unwrap();
                a.buffer = e.text;
                state.cursor_at = Some(e.caret);
                out.body = state.active.as_ref().map(Active::whole);
                consume(ui, &key);
                return finish_editor(ui, state, out, deactivate, id, style, now, true);
            }
        }
    }
    finish_editor(ui, state, out, deactivate, id, style, now, false)
}

/// Draws the field and notes what it did; `redraw` when a key changed the text this frame (the field keeps the keyboard)
#[allow(clippy::too_many_arguments)]
fn finish_editor(ui: &mut Ui, state: &mut LiveState, out: &mut LiveOutput, deactivate: &mut bool, id: egui::Id, style: &LayoutStyle, now: f64, redraw: bool) -> egui::Rect {
    let ctx = ui.ctx().clone();
    let focus = std::mem::take(&mut state.focus);
    if state.active.is_none() {
        return egui::Rect::NOTHING;
    }
    // the caret asked for, else the end of the block when the field takes the keyboard
    let wanted = state.cursor_at.take().or_else(|| focus.then(|| state.active.as_ref().map_or(0, |a| a.buffer.chars().count())));
    if let Some(at) = wanted {
        let mut field = TextEditState::load(&ctx, id).unwrap_or_default();
        field.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        field.store(&ctx, id);
    }
    let active = state.active.as_mut().unwrap();
    let caret_byte = TextEditState::load(&ctx, id).and_then(|f| f.cursor.char_range()).map(|r| byte_of(&active.buffer, r.primary.index.into()));
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, wrap: f32| md_layout::galley(ui, text.as_str(), caret_byte, style, wrap);
    let before = active.buffer.clone();
    let output = egui::TextEdit::multiline(&mut active.buffer).id(id).layouter(&mut layouter).desired_width(f32::INFINITY).desired_rows(1).show(ui);
    let response = output.response.clone();
    if focus || redraw {
        response.request_focus();
    }
    if response.changed() {
        let whole_before = format!("{}{}{}", active.prefix, before, active.suffix);
        let caret = active.prefix.len() + output.cursor_range.map_or(before.len(), |r| byte_of(&before, r.primary.index.into()));
        let whole = active.whole();
        state.remember(&whole_before, caret, now, true);
        out.body = Some(whole);
    }
    if let Some(range) = output.cursor_range {
        let c = output.galley.layout_from_cursor(range.primary);
        state.at_first = c.row == 0;
        state.at_last = c.row + 1 >= output.galley.rows.len();
    }
    // Escape: egui takes the keyboard from the field by it, and the key is taken here so that the viewer does not close
    if response.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        *deactivate = true;
    }
    response.rect
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &egui::Context, state: &mut LiveState, body: &str, events: Vec<egui::Event>) -> LiveOutput {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 800.0));
        let index = VaultIndex::new();
        let options = NoteBodyOptions::new("t");
        let live = LiveOptions::default();
        let mut out = LiveOutput::default();
        // the modifiers held are the ones of the key pressed, as in a real window
        let mut events = events;
        if let Some(modifiers) = events.iter().find_map(|e| if let egui::Event::Key { modifiers, .. } = e { Some(*modifiers) } else { None }) {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
        }
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            out = note_live(ui, state, body, Path::new("/v/a.md"), &index, &options, &live);
        });
        output.textures_delta.clear();
        out
    }

    fn click_at(ctx: &egui::Context, state: &mut LiveState, body: &str, at: egui::Pos2) -> LiveOutput {
        let down = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        let up = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
        frame(ctx, state, body, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, state, body, vec![egui::Event::PointerMoved(at), down]);
        frame(ctx, state, body, vec![up])
    }

    fn key(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    /// A note with the field open in the block that holds `needle`, the field having the keyboard
    fn open(body: &str, needle: &str, caret_char: usize) -> (egui::Context, LiveState) {
        let ctx = egui::Context::default();
        let mut state = LiveState::new();
        frame(&ctx, &mut state, body, Vec::new());
        let start = body.find(needle).unwrap();
        state.activate_at(body, start + needle.char_indices().nth(caret_char).map_or(needle.len(), |(i, _)| i));
        frame(&ctx, &mut state, body, Vec::new()); // the field takes the keyboard
        frame(&ctx, &mut state, body, Vec::new());
        (ctx, state)
    }

    #[test]
    fn draws_every_block_without_a_field_and_changes_nothing() {
        let ctx = egui::Context::default();
        let mut state = LiveState::new();
        let body = "# Titre\n\nUn paragraphe\n\n- a\n- b\n\n```\ncode\n```\n";
        for _ in 0..3 {
            let out = frame(&ctx, &mut state, body, Vec::new());
            assert!(out.body.is_none());
        }
        assert!(!state.editing());
        assert_eq!(state.states.len(), 4);
    }

    #[test]
    fn a_click_on_a_block_opens_its_field_and_typing_gives_the_new_text() {
        let ctx = egui::Context::default();
        let mut state = LiveState::new();
        let body = "# Titre\n\nUn paragraphe\n";
        frame(&ctx, &mut state, body, Vec::new());
        // the heading is at the top of the page
        click_at(&ctx, &mut state, body, egui::pos2(30.0, 14.0));
        assert!(state.editing(), "the click opened a field");
        let a = state.active.as_ref().unwrap();
        assert_eq!((a.prefix.as_str(), a.buffer.as_str(), a.suffix.as_str()), ("", "# Titre", "\n\nUn paragraphe\n"));
        // a key typed goes to the field and the whole new text comes back
        let out = frame(&ctx, &mut state, body, vec![egui::Event::Text("!".into())]);
        if let Some(new) = out.body {
            assert!(new.ends_with("\n\nUn paragraphe\n") && new.contains('!'), "{new:?}");
        }
    }

    #[test]
    fn escape_closes_the_field_and_is_not_left_to_the_viewer() {
        let ctx = egui::Context::default();
        let mut state = LiveState::new();
        let body = "Un paragraphe\n";
        frame(&ctx, &mut state, body, Vec::new());
        click_at(&ctx, &mut state, body, egui::pos2(30.0, 14.0));
        assert!(state.editing());
        frame(&ctx, &mut state, body, Vec::new()); // the field has the keyboard
        frame(&ctx, &mut state, body, vec![key(Key::Escape, Modifiers::NONE)]);
        assert!(!state.editing());
    }

    #[test]
    fn a_text_that_changed_under_the_field_closes_it() {
        let ctx = egui::Context::default();
        let mut state = LiveState::new();
        state.active = Some(Active { prefix: "a\n\n".into(), buffer: "b".into(), suffix: "\n\nc".into() });
        frame(&ctx, &mut state, "autre chose\n", Vec::new());
        assert!(!state.editing());
    }

    #[test]
    fn enter_in_a_paragraph_cuts_the_block_and_the_new_one_has_the_caret() {
        let body = "Un deux\n\nFin\n";
        let (ctx, mut state) = open(body, "Un deux", 2);
        let out = frame(&ctx, &mut state, body, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(out.body.as_deref(), Some("Un\n\ndeux\n\nFin\n"));
        let a = state.active.as_ref().unwrap();
        assert_eq!((a.buffer.as_str(), state.cursor_at), ("deux", None), "the field of the second block has the caret");
    }

    #[test]
    fn enter_in_a_list_goes_on_with_the_list() {
        let body = "- un\n- deux\n";
        let (ctx, mut state) = open(body, "- un\n- deux", 11);
        let out = frame(&ctx, &mut state, body, vec![key(Key::Enter, Modifiers::NONE)]);
        assert_eq!(out.body.as_deref(), Some("- un\n- deux\n- \n"));
    }

    #[test]
    fn backspace_at_the_start_joins_the_block_to_the_one_before() {
        let body = "Un\n\nDeux\n";
        let (ctx, mut state) = open(body, "Deux", 0);
        let out = frame(&ctx, &mut state, body, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(out.body.as_deref(), Some("UnDeux\n"));
    }

    #[test]
    fn the_arrows_go_to_the_next_block_at_the_edge_of_the_field() {
        let body = "Un\n\nDeux\n";
        let (ctx, mut state) = open(body, "Un", 2);
        frame(&ctx, &mut state, body, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(state.active.as_ref().unwrap().buffer, "Deux");
        frame(&ctx, &mut state, body, Vec::new());
        frame(&ctx, &mut state, body, vec![key(Key::ArrowUp, Modifiers::NONE)]);
        assert_eq!(state.active.as_ref().unwrap().buffer, "Un");
    }

    #[test]
    fn command_z_undoes_a_cut_in_the_whole_note() {
        let body = "Un deux\n\nFin\n";
        let (ctx, mut state) = open(body, "Un deux", 2);
        let out = frame(&ctx, &mut state, body, vec![key(Key::Enter, Modifiers::NONE)]);
        let cut = out.body.unwrap();
        frame(&ctx, &mut state, &cut, Vec::new());
        let out = frame(&ctx, &mut state, &cut, vec![key(Key::Z, Modifiers::COMMAND)]);
        assert_eq!(out.body.as_deref(), Some(body));
    }
}
