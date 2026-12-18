//! A note in PDF: the rendering of egui-md (`egui-md-pdf`), the one of the editor, cut into pages, with a cover, a table
//! of contents, bookmarks and links.

use std::path::Path;

pub use egui_md_pdf::{Bar, Cover, Geo, Options, Pdf, Theme};

/// The PDF of a note: its relative images, links and embeds are taken from its folder; the overdue tasks are those of
/// today (local time). `heading_numbers`: the headings are numbered (1, 1.1…) as in the editor, the number before the
/// title (a page has no margin for it).
pub fn note_to_pdf(text: &str, path: Option<&Path>, options: &Options, heading_numbers: bool) -> Result<Pdf, String> {
    let mut editor = egui_md::MarkdownEditor::new(text);
    editor.set_heading_numbers(heading_numbers);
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
        let pdf = note_to_pdf(text, Some(&note), &options, false).expect("a PDF");
        assert!(pdf.bytes.starts_with(b"%PDF"));
        assert_eq!(pdf.pages, 3);
        // every letter has its font (the emoji need the fonts of the system, off here)
        assert!(pdf.skipped.iter().all(|(what, _)| what.contains("U+1F")), "{:?}", pdf.skipped);
        if let Ok(out) = std::env::var("FINDER_PDF_OUT") {
            std::fs::write(out, &pdf.bytes).unwrap();
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_headings_are_numbered_when_asked() {
        let text = "# Note\n\nTexte.\n\n## Partie\n\nTexte.\n\n## Suite\n";
        let options = Options { toc: Some(("Table des matières".into(), 3)), system_fonts: false, ..Options::default() };
        let plain = note_to_pdf(text, None, &options, false).expect("a PDF");
        let numbered = note_to_pdf(text, None, &options, true).expect("a PDF");
        // the numbers take glyphs the plain PDF does not have (the digits)
        assert_ne!(plain.bytes, numbered.bytes);
        if let Ok(out) = std::env::var("FINDER_PDF_NUMBERED_OUT") {
            std::fs::write(out, &numbered.bytes).unwrap();
        }
    }
}
