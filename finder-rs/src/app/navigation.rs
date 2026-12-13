//! Methods of `FinderApp`: navigation (the state is in `mod.rs`).

use super::*;

impl FinderApp {
    pub fn folder(&self) -> &Path {
        self.history.current()
    }

    pub fn go(&mut self, folder: PathBuf) {
        if is_dir_within(&folder, 1.5) {
            self.leave();
            self.history.visit(folder);
            self.after_navigation();
            self.history.remember(None); // the viewer is closed there
        }
    }

    pub(crate) fn after_navigation(&mut self) {
        // leaving a tag view: going to a folder shows the folder
        self.tag_filter = None;
        self.viewer = None;
        self.selected.clear();
        self.search.clear();
        self.focus_view = true;
        // navigation records the folder and its files in the database, in a thread: the window never waits for it
        if self.tags.is_some() {
            let folder = self.folder().to_path_buf();
            std::thread::spawn(move || {
                finder_store::tagstore::index_children(None, &folder);
            });
        }
    }

    /// The markdown file to export: the one selected, else the one open in the central view
    #[cfg(feature = "pdf")]
    pub fn markdown_target(&self) -> Option<PathBuf> {
        let is_md = |p: &Path| p.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "md" | "markdown"));
        if self.selected.len() == 1 {
            if let Some(p) = self.selected_paths().into_iter().next().filter(|p| is_md(p)) {
                return Some(p);
            }
        }
        self.viewer.as_ref().map(|v| v.path.clone()).filter(|p| is_md(p))
    }

    /// A property of kind « Fichier » asked to open its value (`finder-file:` in the output of the frame, before eframe
    /// gives it to the browser): a path, or the name of a note found like a link, from the file shown or the folder
    pub(crate) fn open_file_links(&mut self, ctx: &egui::Context) {
        let scheme = finder_notes::meta::FILE_SCHEME;
        let Some(name) = ctx.output_mut(|o| {
            let at = o.commands.iter().position(|c| matches!(c, egui::OutputCommand::OpenUrl(u) if u.url.starts_with(scheme)))?;
            match o.commands.remove(at) {
                egui::OutputCommand::OpenUrl(u) => Some(u.url[scheme.len()..].to_owned()),
                _ => None,
            }
        }) else {
            return;
        };
        let from = self.viewer_path().map(Path::to_path_buf).unwrap_or_else(|| self.folder().join("_"));
        let direct = Path::new(&name);
        let found = if direct.is_absolute() {
            direct.exists().then(|| direct.to_path_buf())
        } else if from.with_file_name(&name).exists() {
            Some(from.with_file_name(&name))
        } else {
            let dark = self.shown_dark(ctx);
            crate::notelinks::with_index(&from, &self.core, dark, |index| finder_notes::embed::LinkIndex::resolve(index, &name, Some(&from)))
        };
        match found {
            Some(path) => self.open(&path),
            None => self.notice = Some(format!("Fichier introuvable : {name}")),
        }
    }

    /// Opens a folder here, a file with the application of the system
    pub fn open(&mut self, path: &Path) {
        if let Some(store) = self.tags.as_mut() {
            store.opened(path);
        }
        if path.is_dir() && !path.extension().is_some_and(|x| x == "app") {
            self.go(path.to_path_buf());
        } else if let Some(viewer) = Viewer::open(path, &self.core) {
            self.viewer = Some(viewer);
        } else {
            open_with_system(path);
        }
    }

    /// What "Ouvrir avec l'app système" opens: the selected item (a file with its default
    /// application, a folder in the file manager), else the current folder
    pub fn system_target(&self) -> Option<PathBuf> {
        let target = self.viewer_path().map(Path::to_path_buf).or_else(|| self.selected_paths().into_iter().next()).unwrap_or_else(|| self.folder().to_path_buf());
        target.exists().then_some(target)
    }

    pub fn open_in_system(&self) {
        if let Some(path) = self.viewer_path() {
            open_with_system(path);
            return;
        }
        for path in self.selected_paths() {
            open_with_system(&path);
        }
        if self.selected.is_empty() {
            open_with_system(self.folder());
        }
    }

    /// Goes to the folder of an item and selects it
    pub fn reveal_path(&mut self, path: &Path) {
        if path.is_dir() {
            self.set_tag_filter(None);
            self.go(path.to_path_buf());
            return;
        }
        if let Some(parent) = path.parent() {
            self.set_tag_filter(None);
            if parent != self.folder() {
                self.go(parent.to_path_buf());
            }
            self.select_after = vec![path.to_path_buf()];
        }
    }

    /// The file shown in the central viewer
    pub fn viewer_path(&self) -> Option<&Path> {
        self.viewer.as_ref().map(|v| v.path.as_path())
    }

    /// The inclusion that a note takes of the PDF shown (its zone, else its page); None without a PDF
    #[cfg(feature = "pdf")]
    pub fn pdf_inclusion(&self) -> Option<String> {
        self.viewer.as_ref().and_then(|v| v.pdf_inclusion())
    }

    pub fn back(&mut self) {
        self.leave();
        self.history.back();
        self.arrive();
    }

    pub fn forward(&mut self) {
        self.leave();
        self.history.forward();
        self.arrive();
    }

    /// The stop of the history is left: what is typed in the note shown is written (the guards of the notes), and
    /// the stop keeps the file shown and its place, to come back to
    pub(crate) fn leave(&mut self) {
        if let Some(v) = self.viewer.as_mut() {
            v.finish();
        }
        let state = self.viewer.as_ref().map(Viewer::view_state);
        self.history.remember(state);
    }

    /// A stop of the history is reached: its folder is shown, and the file the viewer showed there (a note gone is
    /// left out, the stop stays on its folder, with a line in the activities)
    pub(crate) fn arrive(&mut self) {
        if self.history.skip_missing(|p| p.exists()) {
            self.activity.push_back("Note introuvable : dossier affiché".into());
        }
        self.after_navigation();
        if let Some(view) = self.history.current_view().cloned() {
            self.show_view(&view);
        }
    }

    /// Opens the file of a stop of the history in the viewer, selected in its folder
    pub(crate) fn show_view(&mut self, view: &ViewState) {
        if let Some(mut viewer) = Viewer::open(&view.path, &self.core) {
            viewer.restore(view);
            self.viewer = Some(viewer);
            self.select_after = vec![view.path.clone()];
        }
    }

    /// What a click on a link or on the title of a box of a note asks: the file opens (a note, a source, an image, a
    /// PDF) and the step goes into the history, the missing note is offered to be created
    pub(crate) fn open_request(&mut self, request: OpenRequest, new_tab: bool) {
        match request.path {
            // ⌘ held: the link, or the item of a view, opens in a new tab (a file or a folder)
            Some(path) if new_tab && path.exists() => self.open_in_new_tab(path),
            Some(path) => {
                self.follow(&path);
                // a heading of a note (`#Titre`, `[[Note#Titre]]`): the note scrolls to it
                if let Some(heading) = request.heading.as_deref().filter(|h| !h.is_empty()) {
                    if let Some(viewer) = self.viewer.as_mut().filter(|v| v.path == path) {
                        viewer.go_to_heading(heading);
                    }
                }
                // the excerpt of a PDF in a note: the PDF opens at its page, at the top of its zone
                #[cfg(feature = "pdf")]
                if request.heading.is_some() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) {
                    let (page, y) = finder_pdf::pdf_excerpt::top_of_zone(&path, request.heading.as_deref());
                    if let Some(viewer) = self.viewer.as_mut() {
                        viewer.go_to_pdf(page, y);
                    }
                }
            }
            None => self.ask_create(&request.name),
        }
    }

    /// The file a link points at is shown, in its folder, selected; one that the viewer cannot show stays selected
    pub fn follow(&mut self, path: &Path) {
        if !path.exists() {
            return;
        }
        if path.is_dir() {
            self.go(path.to_path_buf()); // a folder is opened: its files are shown
            return;
        }
        let Some(folder) = path.parent().map(Path::to_path_buf) else { return };
        if viewer::can_view(path) {
            self.leave();
            if self.history.visit_view(folder, ViewState::new(path.to_path_buf())) {
                self.after_navigation();
                if let Some(view) = self.history.current_view().cloned() {
                    self.show_view(&view);
                }
            }
        } else {
            self.reveal_path(path);
        }
    }

    /// A line for the note shown (under its properties), else a notice
    pub(crate) fn note_say(&mut self, line: String) {
        if !self.viewer.as_mut().is_some_and(|v| v.say(line.clone())) {
            self.notice = Some(line);
        }
    }

    pub(crate) fn ask_create(&mut self, name: &str) {
        let Some(from) = self.viewer_path().map(Path::to_path_buf) else { return };
        match crate::notelinks::create_target(name, &from) {
            Err(problem) => self.note_say(format!("« {name} » : {problem}")),
            Ok(file) if file.exists() => self.follow(&file), // never written over: it is opened
            Ok(file) => self.note_create = Some(NoteCreate { file, name: name.to_owned(), from, fresh: true }),
        }
    }

    /// Creates the empty note (never over a file), walks its vault again and opens it
    pub(crate) fn create_note(&mut self, ask: NoteCreate) {
        if let Err(error) = crate::notelinks::create(&ask.file) {
            self.note_say(format!("Note non créée : {error}"));
            return;
        }
        crate::notelinks::refresh(&ask.from, &self.core);
        self.follow(&ask.file);
    }

    pub(crate) fn create_modal(&mut self, ctx: &egui::Context) {
        let Some(mut ask) = self.note_create.take() else { return };
        let mut keep = true;
        let mut yes = false;
        let first = ask.fresh;
        ask.fresh = false;
        let modal = glyphs::modal(ctx, "create-note").show(ctx, |ui| {
            ui.set_width(420.0);
            if glyphs::modal_title(ui, &format!("Créer la note « {} » ?", ask.name)) {
                keep = false;
            }
            ui.label(format!("Dossier : {}", ask.file.parent().map(|p| p.display().to_string()).unwrap_or_default()));
            ui.label(format!("Fichier : {}", ask.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            ui.horizontal(|ui| {
                if ui.button("Annuler").clicked() {
                    keep = false;
                }
                let create = ui.add(finder_widgets::button::button(finder_widgets::button::Role::Primary, "Créer"));
                if first {
                    create.request_focus();
                }
                if create.clicked() || (create.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))) {
                    yes = true;
                }
            });
        });
        if modal.should_close() || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            keep = false;
        }
        if yes {
            self.create_note(ask);
        } else if keep {
            self.note_create = Some(ask);
        }
    }

    /// Up one level: from a file in the viewer to its folder (the file is closed), else to the parent folder
    pub fn parent(&mut self) {
        if self.viewer.is_some() {
            self.viewer = None;
            return;
        }
        if let Some(p) = self.folder().parent().map(Path::to_path_buf) {
            self.go(p);
        }
    }
}
