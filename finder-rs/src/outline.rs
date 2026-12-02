//! The "Sommaire" pane: the headings of the markdown note shown, to reach one with a click

use eframe::egui;

use crate::app::FinderApp;

/// The settings of the numbering and of the `[TOC]`, then the headings in a tree by their level
pub fn pane(app: &mut FinderApp, ui: &mut egui::Ui) {
    ui.checkbox(&mut app.md_number, "Numéroter les titres").on_hover_text("1, 1.1, 1.2… à l'affichage ; le fichier ne change pas");
    ui.checkbox(&mut app.md_toc, "Table des matières à la place de [TOC]").on_hover_text("[TOC], [[_TOC_]] ou <!-- toc --> seul sur une ligne");
    ui.separator();
    let headings = app.md_outline();
    if headings.is_empty() {
        ui.weak(if app.viewer_path().is_some() { "Aucun titre" } else { "Aucune note ouverte" });
        return;
    }
    let top = headings.iter().map(|h| h.level).min().unwrap_or(1);
    let mut go: Option<(String, usize)> = None;
    for h in &headings {
        let label = if h.number.is_empty() { h.text.clone() } else { format!("{} {}", h.number, h.text) };
        let label = if label.is_empty() { "(sans titre)".to_owned() } else { label };
        ui.horizontal(|ui| {
            ui.add_space((h.level - top) as f32 * 14.0);
            let text = if h.level == top { egui::RichText::new(label).strong() } else { egui::RichText::new(label) };
            if ui.add(egui::Button::new(text).frame(false).wrap_mode(egui::TextWrapMode::Truncate)).clicked() {
                go = Some((h.slug.clone(), h.line));
            }
        });
    }
    if let Some((slug, line)) = go {
        app.md_goto(&slug, line);
    }
}
