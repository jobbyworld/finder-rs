//! The help of the application: short pages for the users, in French, written in `assets/help/*.md` and compiled into
//! the executable (no file beside the bundle: the help works offline). The pane of the dock ([`crate::dock::Pane::Help`])
//! lists the pages and draws the one chosen with egui-md, read only, as the body of a note. A link
//! `help:<page>#<chapitre>` opens another page at a chapter; a link to the web opens in the browser.
//!
//! A page can show a picture compiled in (`WINDOW_DIAGRAM`).
//!
//! Each page says which section of the specifications (`docs/`) it sums up, so that both are changed together.

use eframe::egui;
use finder_text::markdown::{self, MarkdownOptions};

/// A page of the help
pub struct Page {
    /// what a link `help:<key>` names
    pub key: &'static str,
    /// the title in the list of the pane
    pub title: &'static str,
    /// the markdown
    pub text: &'static str,
}

/// The address of the diagram of the window (`assets/help/fenetre.svg`) for the pages: the markdown names it as
/// `![](bytes://help/fenetre.svg)`, and [`pane`] gives its bytes to the image loaders of egui (no file beside the bundle)
pub const WINDOW_DIAGRAM: &str = "bytes://help/fenetre.svg";
static WINDOW_DIAGRAM_SVG: &[u8] = include_bytes!("../../assets/help/fenetre.svg");

/// The pages, in the order of the list; the first one is shown first
pub static PAGES: &[Page] = &[
    Page { key: "accueil", title: "Accueil", text: include_str!("../../assets/help/accueil.md") },
    Page { key: "fenetre", title: "Les parties de la fenêtre", text: include_str!("../../assets/help/fenetre.md") },
    Page { key: "barre-d-outils", title: "La barre d’outils", text: include_str!("../../assets/help/barre-d-outils.md") },
    Page { key: "barre-laterale", title: "La barre latérale", text: include_str!("../../assets/help/barre-laterale.md") },
    Page { key: "dock", title: "La vue centrale et le dock", text: include_str!("../../assets/help/dock.md") },
    Page { key: "vues-de-fichiers", title: "Liste, arbre, icônes", text: include_str!("../../assets/help/vues-de-fichiers.md") },
    Page { key: "barre-de-vue", title: "La barre de vue", text: include_str!("../../assets/help/barre-de-vue.md") },
    Page { key: "filtres", title: "Les filtres", text: include_str!("../../assets/help/filtres.md") },
    Page { key: "expressions", title: "Les expressions", text: include_str!("../../assets/help/expressions.md") },
    Page { key: "vues", title: "Les fichiers .vues", text: include_str!("../../assets/help/vues.md") },
    Page { key: "notes", title: "Les notes Markdown", text: include_str!("../../assets/help/notes.md") },
    Page { key: "taches", title: "Les tâches et les mentions", text: include_str!("../../assets/help/taches.md") },
    Page { key: "pdf", title: "Les PDF", text: include_str!("../../assets/help/pdf.md") },
    Page { key: "panneau-de-droite", title: "Le panneau de droite", text: include_str!("../../assets/help/panneau-de-droite.md") },
    Page { key: "terminal", title: "Le terminal", text: include_str!("../../assets/help/terminal.md") },
    Page { key: "barre-du-bas", title: "La barre du bas", text: include_str!("../../assets/help/barre-du-bas.md") },
];

/// The place of a page in [`PAGES`] by its key
pub fn page(key: &str) -> Option<usize> {
    PAGES.iter().position(|p| p.key == key)
}

/// A link of the help, `help:<page>#<chapitre>`: the page and the chapter (None for the top of the page). The page may
/// be left out (`help:#chapitre`) for a chapter of the page shown
pub fn parse_link(url: &str) -> Option<(&str, Option<&str>)> {
    let rest = url.trim().strip_prefix("help:")?;
    let (page, chapter) = match rest.split_once('#') {
        Some((p, c)) => (p, Some(c).filter(|c| !c.is_empty())),
        None => (rest, None),
    };
    Some((page.trim_matches('/'), chapter))
}

/// The anchor of a heading, as the links write it: lower case, the accents left out, a `-` for what is not a letter
/// or a digit ("Les filtres épinglés" is `les-filtres-epingles`)
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars().flat_map(char::to_lowercase) {
        let c = match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ÿ' => 'y',
            'œ' => {
                out.push('o');
                'e'
            }
            'æ' => {
                out.push('a');
                'e'
            }
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// What the pane keeps: the page shown, and the chapter to scroll to
#[derive(Default)]
pub struct HelpState {
    /// the place of the page in [`PAGES`]
    pub page: usize,
    /// the chapter asked by a link, until its heading is found on the page drawn
    chapter: Option<String>,
    /// the scroll to give to the page at the next frame
    scroll: Option<f32>,
}

impl HelpState {
    /// Shows the page of `key` (the first page for a key that does not exist), at its `chapter` or at its top
    pub fn open(&mut self, key: &str, chapter: Option<&str>) {
        if !key.is_empty() {
            self.page = page(key).unwrap_or(0);
        }
        self.chapter = chapter.map(str::to_owned);
        self.scroll = Some(0.0);
    }

    /// Follows a link clicked on a page: a page of the help, else an address given to the system
    fn follow(&mut self, ctx: &egui::Context, url: &str) {
        match parse_link(url) {
            Some((key, chapter)) => self.open(key, chapter),
            None if url.contains("://") || url.starts_with("mailto:") => finder_style::links::open_link(ctx, url),
            // a link to a file of the repository (the sources of a page) means nothing here
            None => {}
        }
    }
}

/// A number of the sheet for the help, with its value when the sheet has none
fn sheet_number(name: &str, dark: bool, default: f32) -> f32 {
    crate::sheets::try_number(name, dark).unwrap_or(default)
}

/// The pane: the list of the pages at the left, the page at the right
pub fn pane(state: &mut HelpState, ui: &mut egui::Ui) {
    let dark = ui.visuals().dark_mode;
    let list_width = sheet_number("help_list_width", dark, 210.0);
    let text_width = sheet_number("help_text_width", dark, 680.0);
    let page = state.page.min(PAGES.len() - 1);
    // the pictures of the pages are compiled in: their bytes are known to the loaders under a `bytes://` address
    ui.ctx().include_bytes(WINDOW_DIAGRAM, WINDOW_DIAGRAM_SVG);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(list_width);
            for (n, p) in PAGES.iter().enumerate() {
                // the title at the left (a grow atom after it), cut short with an ellipsis and read whole under the pointer
                let item = egui::Button::selectable(n == page, (p.title, egui::Atom::grow())).truncate().min_size(egui::vec2(list_width, 0.0));
                if ui.add(item).on_hover_text(p.title).clicked() && n != page {
                    state.open(p.key, None);
                }
            }
        });
        ui.separator();
        ui.vertical(|ui| page_ui(state, ui, page, text_width));
    });
}

/// The page, read only, in its scroll; a chapter asked is scrolled to once its heading is placed
fn page_ui(state: &mut HelpState, ui: &mut egui::Ui, page: usize, text_width: f32) {
    let options = MarkdownOptions {
        id: format!("help-{}", PAGES[page].key),
        open_links: false,
        max_width: Some(text_width),
        // the headings and their place on the screen are given back (`toc_take`): what a chapter scrolls to
        floating_toc: true,
        ..MarkdownOptions::default()
    };
    let mut area = egui::ScrollArea::vertical().id_salt(("help-page", page)).auto_shrink([false, false]);
    if let Some(y) = state.scroll.take() {
        area = area.vertical_scroll_offset(y);
    }
    let clicked = area
        .show(ui, |ui| {
            let top = ui.cursor().top();
            // the headings of the texts drawn before are not this page's
            let _ = markdown::toc_take();
            let clicked = markdown::show(ui, PAGES[page].text, &options);
            let headings = markdown::toc_take();
            if let Some(chapter) = state.chapter.as_deref() {
                let wanted = slug(chapter);
                if let Some(h) = headings.iter().find(|h| slug(&h.text) == wanted) {
                    state.scroll = Some((h.y - top).max(0.0));
                    state.chapter = None;
                    ui.ctx().request_repaint();
                } else if !headings.is_empty() {
                    // the page is placed and has no such chapter: it stays at its top
                    state.chapter = None;
                }
            }
            clicked
        })
        .inner;
    if let Some(url) = clicked {
        state.follow(ui.ctx(), &url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_name_a_page_and_a_chapter() {
        assert_eq!(parse_link("help:filtres#les-operateurs"), Some(("filtres", Some("les-operateurs"))));
        assert_eq!(parse_link("help:vues"), Some(("vues", None)));
        assert_eq!(parse_link("help:#les-groupes"), Some(("", Some("les-groupes"))));
        assert_eq!(parse_link("https://example.org"), None);
    }

    #[test]
    fn the_diagram_of_the_window_is_named_by_its_pages() {
        assert!(PAGES.iter().any(|p| p.text.contains(&format!("({WINDOW_DIAGRAM})"))), "a page shows the diagram");
        assert!(std::str::from_utf8(WINDOW_DIAGRAM_SVG).is_ok_and(|s| s.trim_start().starts_with("<svg")), "an SVG");
    }

    #[test]
    fn a_slug_folds_the_accents() {
        assert_eq!(slug("Les filtres épinglés"), "les-filtres-epingles");
        assert_eq!(slug("Dans un fichier .vues"), "dans-un-fichier-vues");
        assert_eq!(slug("Le menu Champs de l’en-tête"), "le-menu-champs-de-l-en-tete");
    }

    #[test]
    fn the_keys_are_unique_and_the_links_lead_somewhere() {
        for (n, p) in PAGES.iter().enumerate() {
            assert_eq!(page(p.key), Some(n), "the key {} is used twice", p.key);
            assert!(p.text.starts_with("# "), "the page {} starts with its title", p.key);
        }
        // the first page leads to every other one
        for p in &PAGES[1..] {
            assert!(PAGES[0].text.contains(&format!("(help:{})", p.key)), "{} links to {}", PAGES[0].key, p.key);
        }
        // every link `help:` of a page names a page that exists, and a chapter that is one of its headings
        for p in PAGES {
            // the links of the text, and those of the nodes of a mermaid diagram (`click A href "help:…"`)
            let links = p.text.match_indices("(help:").map(|(at, _)| (at + 1, ')')).chain(p.text.match_indices("href \"help:").map(|(at, _)| (at + 6, '"')));
            for (at, end) in links {
                let url = &p.text[at..];
                let url = &url[..url.find(end).expect("a closed link")];
                let (key, chapter) = parse_link(url).expect("a link of the help");
                let target = if key.is_empty() { p } else { &PAGES[page(key).unwrap_or_else(|| panic!("{}: no page {key}", p.key))] };
                if let Some(chapter) = chapter {
                    let found = target.text.lines().filter_map(|l| l.strip_prefix('#')).map(|l| slug(l.trim_start_matches('#'))).any(|s| s == chapter);
                    assert!(found, "{}: no chapter {chapter} in {}", p.key, target.key);
                }
            }
        }
    }

    /// The diagram of the window links each part to its page (a chapter for the sections), and every link leads
    /// somewhere
    #[test]
    fn the_parts_of_the_diagram_lead_to_their_page() {
        let svg = std::str::from_utf8(WINDOW_DIAGRAM_SVG).unwrap();
        let mut keys = Vec::new();
        for (at, _) in svg.match_indices("href=\"") {
            let url = &svg[at + 6..];
            let url = &url[..url.find('"').unwrap()];
            let (key, chapter) = parse_link(url).unwrap_or_else(|| panic!("{url}: a link of the help"));
            let target = &PAGES[page(key).unwrap_or_else(|| panic!("{url}: no page {key}"))];
            if let Some(chapter) = chapter {
                let found = target.text.lines().filter_map(|l| l.strip_prefix('#')).map(|l| slug(l.trim_start_matches('#'))).any(|s| s == chapter);
                assert!(found, "{url}: no chapter {chapter} in {}", target.key);
            }
            keys.push(key);
        }
        for key in ["barre-d-outils", "barre-laterale", "vues-de-fichiers", "barre-de-vue", "terminal", "dock", "panneau-de-droite", "barre-du-bas"] {
            assert!(keys.contains(&key), "the diagram links to {key}");
        }
    }

    #[test]
    fn a_page_is_drawn_and_a_chapter_is_scrolled_to() {
        let ctx = egui::Context::default();
        let mut state = HelpState::default();
        state.open("filtres", Some("les-valeurs-comprises"));
        let input = || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 500.0))), ..Default::default() };
        let mut scrolled = None;
        for _ in 0..4 {
            let mut output = ctx.run_ui(input(), |ui| {
                pane(&mut state, ui);
            });
            output.textures_delta.clear();
            if let Some(y) = state.scroll {
                scrolled = Some(y);
            }
        }
        assert_eq!(state.page, page("filtres").expect("the page"));
        assert!(state.chapter.is_none(), "the chapter was found");
        assert!(scrolled.is_some_and(|y| y > 0.0), "the page is scrolled down to the chapter: {scrolled:?}");
    }
}
