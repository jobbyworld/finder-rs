//! The actions: one registry read by the Actions pane, the context menu and the keyboard, so an
//! action is declared once.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

use crate::app::{FinderApp, ThemeChoice, ViewMode};
use crate::openapps;

pub struct Action {
    pub label: &'static str,
    pub icon: &'static str,
    pub shortcut: Option<KeyboardShortcut>,
    pub enabled: fn(&FinderApp) -> bool,
    pub run: fn(&mut FinderApp, &egui::Context),
}

const fn cmd(key: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(Modifiers::COMMAND, key))
}

fn always(_: &FinderApp) -> bool {
    true
}
fn has_selection(app: &FinderApp) -> bool {
    !app.selected.is_empty()
}
fn one_selected(app: &FinderApp) -> bool {
    app.selected.len() == 1
}
/// one picture selected, that the background of the app can show
fn one_picture(app: &FinderApp) -> bool {
    app.selected.len() == 1 && app.selected.iter().all(|p| crate::app::is_image(p))
}
/// a terminal is open (the actions act on the one in front, else the last one that was: the Actions pane has the
/// focus when it is used, not a terminal)
#[cfg(feature = "terminal")]
fn terminal_shown(app: &FinderApp) -> bool {
    app.current_terminal().is_some()
}
fn can_paste(app: &FinderApp) -> bool {
    app.clipboard.as_ref().is_some_and(|(paths, _)| !paths.is_empty()) || finder_widgets::clipboard::has_files()
}

/// Ctrl+Cmd+N on macOS, Cmd+Alt+N elsewhere
#[cfg(target_os = "macos")]
const GROUP_MODIFIERS: Modifiers = Modifiers { ctrl: true, mac_cmd: true, command: true, ..Modifiers::NONE };
#[cfg(not(target_os = "macos"))]
const GROUP_MODIFIERS: Modifiers = Modifiers::COMMAND.plus(Modifiers::ALT);

/// a selection, all of it in the current folder
fn can_group(app: &FinderApp) -> bool {
    !app.selected.is_empty() && app.selected.iter().all(|p| p.parent() == Some(app.folder()))
}

/// the selected folder, the folder of the selected file, or the current folder
fn target_directory(app: &FinderApp) -> PathBuf {
    match app.selected_paths().first() {
        Some(p) if p.is_dir() => p.clone(),
        Some(p) => p.parent().map(Path::to_path_buf).unwrap_or_else(|| app.folder().to_path_buf()),
        None => app.folder().to_path_buf(),
    }
}

/// what Typora opens: the markdown files and folders selected, else the markdown read in the
/// central view, else the current folder
fn typora_targets(app: &FinderApp) -> Vec<PathBuf> {
    let mut items: Vec<PathBuf> = app.selected_paths().into_iter().filter(|p| p.is_dir() || openapps::is_markdown(p)).collect();
    if items.is_empty() {
        if let Some(p) = app.viewer_path().filter(|p| openapps::is_markdown(p)) {
            items.push(p.to_path_buf());
        }
    }
    if items.is_empty() {
        items.push(app.folder().to_path_buf());
    }
    items
}

fn zed_available(_: &FinderApp) -> bool {
    openapps::zed_command().is_some()
}
fn typora_available(_: &FinderApp) -> bool {
    openapps::typora_command().is_some()
}
fn claude_available(_: &FinderApp) -> bool {
    openapps::claude_available()
}

/// The label of the action that makes a note: in the palette, the entry of the page of the templates
pub const NEW_NOTE: &str = "Nouvelle note";
/// The label of the action that opens a terminal: in the palette, the entry of the page of the terminals
pub const OPEN_TERMINAL: &str = "Ouvrir un terminal";

pub static ACTIONS: &[Action] = &[
    Action { label: "Ouvrir", icon: "open", shortcut: cmd(Key::ArrowDown), enabled: has_selection, run: |app, _| {
        for path in app.selected_paths() { app.open(&path); }
    }},
    Action { label: "Ouvrir avec l'app système", icon: "open", shortcut: None, enabled: |a| a.system_target().is_some(), run: |app, _| app.open_in_system() },
    Action { label: "Ouvrir avec le terminal système", icon: "terminal", shortcut: None, enabled: always, run: |app, _| {
        openapps::open_terminal(&target_directory(app));
    }},
    Action { label: "Ouvrir avec Zed", icon: "zed", shortcut: Some(KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Z)), enabled: zed_available, run: |app, _| {
        if let Some(command) = openapps::zed_command() {
            let targets = if app.selected.is_empty() { vec![app.folder().to_path_buf()] } else { app.selected_paths() };
            openapps::launch(command, &targets);
        }
    }},
    Action { label: "Ouvrir avec Typora", icon: "document", shortcut: None, enabled: typora_available, run: |app, _| {
        if let Some(command) = openapps::typora_command() { openapps::launch(command, &typora_targets(app)); }
    }},
    Action { label: "Ouvrir avec Claude (Code)", icon: "claude", shortcut: None, enabled: claude_available, run: |app, _ctx| {
        openapps::open_url(&openapps::claude_url("code", &target_directory(app)));
    }},
    Action { label: "Ouvrir avec Claude (Cowork)", icon: "claude", shortcut: None, enabled: claude_available, run: |app, _ctx| {
        openapps::open_url(&openapps::claude_url("cowork", &target_directory(app)));
    }},
    Action { label: "Ajouter aux favoris", icon: "bookmark", shortcut: None, enabled: always, run: |app, _| app.add_favorites() },
    Action { label: "Nouvelle fenêtre", icon: "dock", shortcut: cmd(Key::N), enabled: always, run: |app, _| app.new_window = Some(app.new_target()) },
    Action { label: "Nouvel onglet", icon: "dock", shortcut: Some(KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::T)), enabled: always, run: |app, _| app.open_in_new_tab(app.new_target()) },
    Action { label: "Nouveau dossier", icon: "folder-plus", shortcut: Some(KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::N)), enabled: always, run: |app, _| app.new_folder() },
    Action { label: "Numéroter les titres des notes (oui/non)", icon: "document", shortcut: None, enabled: always, run: |_, _| {
        crate::notes::set_heading_numbers(!crate::notes::heading_numbers());
    }},
    Action { label: "Replier les sections des notes (oui/non)", icon: "document", shortcut: None, enabled: always, run: |_, _| {
        crate::notes::set_fold_sections(!crate::notes::fold_sections());
    }},
    Action { label: "Sommaire flottant des notes (oui/non)", icon: "document", shortcut: None, enabled: always, run: |_, _| {
        crate::notes::set_floating_toc(!crate::notes::floating_toc());
    }},
    // the size of the text of the notes, as the menu beside the modes of a note in the topbar
    Action { label: "Petites polices (notes)", icon: "text-size", shortcut: None, enabled: always, run: |_, _| finder_text::markdown::set_text_scale(finder_text::markdown::TextScale::Small) },
    Action { label: "Polices normales (notes)", icon: "text-size", shortcut: None, enabled: always, run: |_, _| finder_text::markdown::set_text_scale(finder_text::markdown::TextScale::Normal) },
    Action { label: "Grandes polices (notes)", icon: "text-size", shortcut: None, enabled: always, run: |_, _| finder_text::markdown::set_text_scale(finder_text::markdown::TextScale::Large) },
    // the palette shows it as a page: an empty note or a template, and the name of the note (`palette.rs`)
    Action { label: NEW_NOTE, icon: "document", shortcut: None, enabled: always, run: |app, _| app.new_note() },
    Action { label: "Note journalière", icon: "calendar", shortcut: None, enabled: always, run: |app, _| app.daily_note() },
    Action { label: "Regrouper dans un dossier", icon: "group", shortcut: Some(KeyboardShortcut::new(GROUP_MODIFIERS, Key::N)), enabled: can_group, run: |app, _| app.group_selection() },
    Action { label: "Renommer", icon: "rename", shortcut: Some(KeyboardShortcut::new(Modifiers::NONE, Key::F2)), enabled: one_selected, run: |app, _| {
        if let Some(p) = app.selected_paths().first() { app.start_rename(p.clone()); }
    }},
    Action { label: "Dupliquer", icon: "duplicate", shortcut: cmd(Key::D), enabled: has_selection, run: |app, _| {
        let folder = app.folder().to_path_buf();
        app.transfer.start(app.selected_paths(), folder, false);
    }},
    // the Finder of macOS: Option+Cmd+Delete deletes at once; elsewhere it is Shift+Delete, read by the app itself
    Action { label: "Supprimer définitivement", icon: "trash", shortcut: if cfg!(target_os = "macos") { Some(KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::ALT), Key::Backspace)) } else { None }, enabled: has_selection, run: |app, _| app.ask_delete_for_good() },
    Action { label: "Mettre à la corbeille", icon: "trash", shortcut: Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::Backspace)), enabled: has_selection, run: |app, _| app.ask_delete() },
    Action { label: "Copier", icon: "copy", shortcut: cmd(Key::C), enabled: has_selection, run: |app, _| {
        app.copy_files(false);
    }},
    Action { label: "Couper", icon: "cut", shortcut: cmd(Key::X), enabled: has_selection, run: |app, _| {
        app.copy_files(true);
    }},
    Action { label: "Coller", icon: "paste", shortcut: cmd(Key::V), enabled: can_paste, run: |app, _| app.paste() },
    Action { label: "Tout sélectionner", icon: "checkbox-on", shortcut: cmd(Key::A), enabled: always, run: |app, _| app.select_all() },
    #[cfg(feature = "pdf")]
    Action { label: "Exporter en PDF", icon: "page", shortcut: None, enabled: |a| a.markdown_target().is_some(), run: |app, _| {
        if let Some(source) = app.markdown_target() { export_markdown_pdf(source); }
    }},
    Action { label: "Indexer le dossier", icon: "search", shortcut: None, enabled: |a| !a.is_indexing(), run: |app, _| {
        let folder = target_directory(app);
        app.index_folder(folder);
    }},
    // the target folder is in no vault yet (neither it nor a folder above holds a `.obsidian`)
    Action { label: "Créer un coffre Obsidian", icon: "folder-plus", shortcut: None, enabled: |a| finder_notes::frontmatter::find_vault(&target_directory(a).join("x")).is_none(), run: |app, _| {
        let folder = target_directory(app);
        app.make_vault(&folder);
    }},
    Action { label: "Créer une vue (.vues)", icon: "folder-plus", shortcut: None, enabled: always, run: |app, _| {
        let folder = target_directory(app);
        app.make_vues(&folder);
    }},
    Action { label: "Définir comme arrière-plan de l'application", icon: "image", shortcut: None, enabled: one_picture, run: |app, ctx| {
        if let Some(path) = app.selected_paths().into_iter().next() {
            app.set_background_image(ctx, &path);
        }
    } },
    Action { label: "Afficher la recherche", icon: "search", shortcut: None, enabled: always, run: |app, _| app.pending_pane = Some(crate::dock::Pane::Search) },
    Action { label: "Afficher l'index", icon: "search", shortcut: None, enabled: always, run: |app, _| app.pending_pane = Some(crate::dock::Pane::Index) },
    Action { label: "Afficher les récents", icon: "list", shortcut: None, enabled: always, run: |app, _| app.pending_pane = Some(crate::dock::Pane::Recent) },
    Action { label: "Épingler la surveillance", icon: "pin", shortcut: None, enabled: always, run: |app, _| {
        // the items selected, else the folder shown: watched even when no view shows them, from one run to the next
        let targets = if app.selected.is_empty() { vec![app.folder().to_path_buf()] } else { app.selected_paths() };
        for path in targets {
            app.pin_path(&path);
        }
        app.pending_pane = Some(crate::dock::Pane::Activity);
    }},
    Action { label: "Afficher les activités", icon: "refresh", shortcut: None, enabled: always, run: |app, _| app.pending_pane = Some(crate::dock::Pane::Activity) },
    Action { label: "Afficher l'aide", icon: "help", shortcut: Some(KeyboardShortcut::new(Modifiers::NONE, Key::F1)), enabled: always, run: |app, _| app.show_help("", None) },
    Action { label: "Réglages…", icon: "gear", shortcut: cmd(Key::Comma), enabled: always, run: |_, ctx| crate::app::settings::request_open(ctx) },
    Action { label: "Vérifier la base (fichiers déplacés ou disparus)", icon: "search", shortcut: None, enabled: |a| a.tags.is_some(), run: |app, _| app.check_base() },
    Action { label: "Dossiers ignorés par l'indexation…", icon: "gear", shortcut: None, enabled: always, run: |app, _| app.index_ignore_edit = Some(String::new()) },
    Action { label: "Copier le chemin", icon: "copy", shortcut: Some(KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::ALT), Key::C)), enabled: has_selection, run: |app, ctx| {
        let text = app.selected_paths().iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n");
        ctx.copy_text(text);
    }},
    Action { label: "Afficher dans le gestionnaire", icon: "reveal", shortcut: None, enabled: has_selection, run: |app, _| {
        if let Some(p) = app.selected_paths().first() { reveal(p); }
    }},
    // Windows: the property sheet of the Explorer; macOS: the information window of the Finder
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    Action { label: "Afficher les propriétés", icon: "page", shortcut: None, enabled: has_selection, run: |app, _| {
        if let Some(p) = app.selected_paths().first() { show_properties(p); }
    }},
    Action { label: "Précédent", icon: "chevron-left", shortcut: cmd(Key::ArrowLeft), enabled: |a| a.history.can_back(), run: |app, _| app.back() },
    Action { label: "Suivant", icon: "chevron-right", shortcut: cmd(Key::ArrowRight), enabled: |a| a.history.can_forward(), run: |app, _| app.forward() },
    Action { label: "Saisir un chemin", icon: "rename", shortcut: cmd(Key::L), enabled: always, run: |app, _| app.path_edit_request = true },
    Action { label: "Dossier parent", icon: "folder-up", shortcut: cmd(Key::ArrowUp), enabled: |a| a.viewer_path().is_some() || a.folder().parent().is_some(), run: |app, _| app.parent() },
    Action { label: "Arbre", icon: "tree", shortcut: cmd(Key::Num1), enabled: always, run: |app, _| app.view = ViewMode::Tree },
    Action { label: "Liste", icon: "list", shortcut: cmd(Key::Num2), enabled: always, run: |app, _| app.view = ViewMode::List },
    Action { label: "Icônes", icon: "grid", shortcut: cmd(Key::Num3), enabled: always, run: |app, _| app.view = ViewMode::Icons },
    Action { label: "Thème clair", icon: "sun", shortcut: cmd(Key::Num7), enabled: always, run: |app, ctx| { app.theme = ThemeChoice::Light; app.apply_theme(ctx) } },
    Action { label: "Thème sombre", icon: "moon", shortcut: cmd(Key::Num8), enabled: always, run: |app, ctx| { app.theme = ThemeChoice::Dark; app.apply_theme(ctx) } },
    Action { label: "Thème du système", icon: "theme-system", shortcut: cmd(Key::Num9), enabled: always, run: |app, ctx| { app.theme = ThemeChoice::System; app.apply_theme(ctx) } },
    // the list or the tree of a folder, not a file in the viewer
    // the PDF shown: the zone drawn on a page (tool Zone, or Alt-drag), else the page at the top
    #[cfg(feature = "pdf")]
    Action { label: "Copier comme inclusion", icon: "link", shortcut: None, enabled: |a| a.pdf_inclusion().is_some(), run: |app, ctx| {
        if let Some(text) = app.pdf_inclusion() { ctx.copy_text(text); }
    }},
    Action { label: "Enregistrer comme vue…", icon: "folder-plus", shortcut: None, enabled: |a| a.viewer_path().is_none() && a.view != crate::app::ViewMode::Icons, run: |app, _| app.save_view_as_vues() },
    Action { label: "Barre de vue (filtres, tri, couleurs)", icon: "sliders", shortcut: None, enabled: |_| true, run: |app, _| app.view_bar = !app.view_bar },
    Action { label: "Lignes confortables (32 points, sinon compactes)", icon: "rows", shortcut: None, enabled: always, run: |app, _| {
        app.comfort_rows = !app.comfort_rows;
        finder_style::grid_style::set_comfort(app.comfort_rows);
    } },
    Action { label: "Fichiers cachés", icon: "eye", shortcut: Some(KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::Period)), enabled: always, run: |app, _| app.show_hidden = !app.show_hidden },
    Action { label: "Barre latérale", icon: "sidebar", shortcut: cmd(Key::B), enabled: always, run: |app, _| app.toggle_sidebar() },
    // the palette shows it as a page: the terminals of *Réglages › Terminal*; its shortcut opens the first one
    #[cfg(feature = "terminal")]
    Action { label: OPEN_TERMINAL, icon: "terminal", shortcut: cmd(Key::T), enabled: |a| !a.terminal_profiles.is_empty(), run: |app, _| app.open_first_terminal() },
    #[cfg(feature = "terminal")]
    Action { label: "Configurer les terminaux…", icon: "gear", shortcut: None, enabled: always, run: |_, ctx| crate::app::settings::request_page(ctx, "terminal") },
    Action { label: "Volets", icon: "panes", shortcut: cmd(Key::J), enabled: always, run: |app, _| app.toggle_dock() },
    #[cfg(feature = "terminal")]
    Action { label: "Suivre le dossier du Finder (oui/non)", icon: "link", shortcut: None, enabled: terminal_shown, run: |app, _| app.toggle_follow_terminal() },
    #[cfg(feature = "terminal")]
    Action { label: "cd ici : aller au dossier affiché", icon: "folder-enter", shortcut: None, enabled: terminal_shown, run: |app, _| app.terminal_cd_here() },
    #[cfg(feature = "terminal")]
    Action { label: "Redémarrer le terminal", icon: "refresh", shortcut: None, enabled: terminal_shown, run: |app, _| app.restart_terminal() },
];

/// The shortcuts pressed this frame run their action. Not while a text field has the focus
/// The shortcut pressed: by the key it types, or by its place on the keyboard (on an AZERTY keyboard the
/// key of the 8 types "!", so ⌘8 only has the physical key of the 8)
fn consume(input: &mut egui::InputState, shortcut: &KeyboardShortcut) -> bool {
    // copy, cut and paste reach egui as events, not as keys
    if shortcut.modifiers == Modifiers::COMMAND && matches!(shortcut.logical_key, Key::C | Key::X | Key::V) && finder_widgets::clipboard::take_shortcut(input, shortcut.logical_key) {
        return true;
    }
    if input.consume_shortcut(shortcut) {
        return true;
    }
    let position = input.events.iter().position(|e| {
        matches!(e, egui::Event::Key { physical_key: Some(key), pressed: true, repeat: false, modifiers, .. }
            if *key == shortcut.logical_key && modifiers.matches_logically(shortcut.modifiers))
    });
    match position {
        Some(i) => {
            input.events.remove(i);
            true
        }
        None => false,
    }
}

pub fn run_shortcuts(app: &mut FinderApp, ctx: &egui::Context) {
    // the side buttons of a mouse go back and forward, like in a browser
    let (back, forward) = ctx.input(|i| (i.pointer.button_pressed(egui::PointerButton::Extra1), i.pointer.button_pressed(egui::PointerButton::Extra2)));
    if back && app.history.can_back() {
        app.back();
    } else if forward && app.history.can_forward() {
        app.forward();
    }
    if ctx.text_edit_focused() || crate::terminals::focused(ctx) {
        return;
    }
    for action in ACTIONS {
        if let Some(shortcut) = &action.shortcut {
            if ctx.input_mut(|i| consume(i, shortcut)) && (action.enabled)(app) {
                (action.run)(app, ctx);
            }
        }
    }
}

/// The path as the Explorer reads it: backslashes, without the `\?\` prefix (with slashes it opens the Documents)
#[cfg(target_os = "windows")]
pub fn windows_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\");
    text.strip_prefix("\\\\?\\").map(str::to_owned).unwrap_or(text)
}

pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(target_os = "windows")]
    {
        // the argument is written as is, quoted: Rust would quote the whole `/select,path` and the Explorer
        // would not understand it
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", windows_path(path))).spawn();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
}

/// Opens the property sheet of the Explorer for a file or a folder (the verb "properties" of the shell).
#[cfg(target_os = "windows")]
pub fn show_properties(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let file = wide(std::ffi::OsStr::new(&windows_path(path)));
    let verb = wide(std::ffi::OsStr::new("properties"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOW.0,
        ..Default::default()
    };
    // SAFETY: `info` is filled and the two strings outlive the call
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        finder_style::dlog!("propriétés", "{}: {e}", path.display());
    }
}

/// Opens the information window of the Finder for a file or a folder (Get Info: size, dates, tags, sharing and
/// permissions, "Open with"), in front. Through AppleScript, like `trash`; `osascript` runs in a thread.
#[cfg(target_os = "macos")]
pub fn show_properties(path: &Path) {
    let script = format!(
        "tell application id \"com.apple.finder\"\nopen information window of (POSIX file \"{}\" as alias)\nactivate\nend tell",
        path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
    );
    let path = path.to_path_buf();
    std::thread::spawn(move || match std::process::Command::new("osascript").arg("-e").arg(script).output() {
        Ok(out) if !out.status.success() => {
            finder_style::dlog!("propriétés", "{}: {}", path.display(), String::from_utf8_lossy(&out.stderr).trim());
        }
        Err(e) => finder_style::dlog!("propriétés", "{}: {e}", path.display()),
        _ => {}
    });
}

/// Puts a file in the trash of the system (macOS: through the Finder, so that Put Back works).
/// Elsewhere: the recycle bin or the trash of the desktop (`trash` crate).
pub fn trash(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application id \"com.apple.finder\" to delete POSIX file \"{}\"",
            path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
        );
        let out = std::process::Command::new("osascript").arg("-e").arg(script).output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        trash::delete(path).map_err(|e| e.to_string())
    }
}

#[cfg(feature = "pdf")]
/// "name.pdf", or "name copy.pdf", "name copy 2.pdf"... when it exists: a file is never overwritten
fn unique_pdf(source: &Path) -> PathBuf {
    let base = source.with_extension("pdf");
    if !base.exists() {
        return base;
    }
    let stem = base.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    (1..)
        .map(|n| base.with_file_name(if n == 1 { format!("{stem} copy.pdf") } else { format!("{stem} copy {n}.pdf") }))
        .find(|p| !p.exists())
        .unwrap()
}

#[cfg(feature = "pdf")]
/// Writes the PDF of a markdown file next to it, in a thread (the window never waits). The watcher of the
/// folder shows the new file.
fn export_markdown_pdf(source: PathBuf) {
    use finder_text::markdown_pdf::{note_to_pdf, Bar, Cover, Geo, Options};
    let out = unique_pdf(&source);
    // the numbering of the headings as the notes show it (Réglages › Notes)
    let heading_numbers = crate::notes::heading_numbers();
    std::thread::spawn(move || {
        let run = || -> Result<(), String> {
            let text = std::fs::read_to_string(&source).map_err(|e| e.to_string())?;
            let options = Options {
                geo: Geo::a4(),
                cover: Some(Cover::default()),
                toc: Some(("Table des matières".to_string(), 3)),
                footer: Some(Bar::page_numbers()),
                ..Options::default()
            };
            let pdf = note_to_pdf(&text, Some(&source), &options, heading_numbers)?;
            std::fs::write(&out, pdf.bytes).map_err(|e| e.to_string())
        };
        if let Err(error) = run() {
            eprintln!("markdown_to_pdf: {}: {error}", source.display());
        }
    });
}

/// "untitled folder", "untitled folder 2"... the first that does not exist
pub fn unique_folder(parent: &Path) -> PathBuf {
    unique_named(parent, "dossier sans titre")
}

/// "note sans titre.md", "note sans titre 2.md"... the first that does not exist in `parent`
pub fn unique_note(parent: &Path) -> PathBuf {
    let first = parent.join("note sans titre.md");
    if !first.exists() {
        return first;
    }
    (2..).map(|n| parent.join(format!("note sans titre {n}.md"))).find(|p| !p.exists()).unwrap()
}

/// `name`, `name 2`, `name 3`... the first that does not exist in `parent`
pub fn unique_named(parent: &Path, name: &str) -> PathBuf {
    let base = parent.join(name);
    if !base.exists() {
        return base;
    }
    (2..).map(|n| parent.join(format!("{name} {n}"))).find(|p| !p.exists()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_note_never_takes_an_existing_name() {
        let dir = std::env::temp_dir().join(format!("finder-rs-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_note(&dir);
        assert_eq!(first, dir.join("note sans titre.md"));
        std::fs::write(&first, b"").unwrap();
        assert_eq!(unique_note(&dir), dir.join("note sans titre 2.md"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_folder_never_takes_an_existing_name() {
        let dir = std::env::temp_dir().join(format!("finder-rs-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_folder(&dir);
        std::fs::create_dir(&first).unwrap();
        let second = unique_folder(&dir);
        assert_ne!(first, second);
        assert!(second.to_string_lossy().ends_with("dossier sans titre 2"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(feature = "pdf")]
    #[test]
    fn an_exported_pdf_never_takes_an_existing_name() {
        let dir = std::env::temp_dir().join(format!("finder-rs-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let md = dir.join("a.md");
        assert_eq!(unique_pdf(&md), dir.join("a.pdf"));
        std::fs::write(dir.join("a.pdf"), b"").unwrap();
        assert_eq!(unique_pdf(&md), dir.join("a copy.pdf"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_shortcut_is_used_once() {
        let mut seen = Vec::new();
        for a in ACTIONS {
            if let Some(s) = a.shortcut {
                assert!(!seen.contains(&s), "{} shares its shortcut", a.label);
                seen.push(s);
            }
        }
    }
}
