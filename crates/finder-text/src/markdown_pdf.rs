//! A note in PDF: the rendering of egui-md (`egui-md-pdf`), the one of the editor, cut into pages, with a cover, a table
//! of contents, bookmarks and links.

use std::path::Path;

pub use egui_md_pdf::{Bar, Cover, Geo, Options, Pdf, Theme};

/// The PDF of a note: its relative images, links and embeds are taken from its folder; the overdue tasks are those of
/// today (local time).
pub fn note_to_pdf(text: &str, path: Option<&Path>, options: &Options) -> Result<Pdf, String> {
    let mut editor = egui_md::MarkdownEditor::new(text);
    if let Some(p) = path {
        if let Some(dir) = p.parent() {
            editor.set_base_dir(dir);
        }
        editor.set_document_path(p.to_path_buf());
    }
    editor.set_today(Some(&crate::markdown::today()));
    egui_md_pdf::build(&mut editor, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_gives_a_pdf_with_a_cover_a_table_of_contents_and_its_body() {
        let dir = std::env::temp_dir().join(format!("finder-text-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let note = dir.join("note.md");
        let text = "# Note\n\n- [ ] à faire 📅 2020-01-01\n\n## Partie\n\n[retour](#Note)\n";
        let options = Options { cover: Some(Cover::default()), toc: Some(("Table des matières".into(), 3)), system_fonts: false, ..Options::default() };
        let pdf = note_to_pdf(text, Some(&note), &options).expect("a PDF");
        assert!(pdf.bytes.starts_with(b"%PDF"));
        assert_eq!(pdf.pages, 3);
        // every letter has its font (the emoji need the fonts of the system, off here)
        assert!(pdf.skipped.iter().all(|(what, _)| what.contains("U+1F")), "{:?}", pdf.skipped);
        if let Ok(out) = std::env::var("FINDER_PDF_OUT") {
            std::fs::write(out, &pdf.bytes).unwrap();
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
