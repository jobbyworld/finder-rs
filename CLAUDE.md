# CLAUDE.md — finder-rs (framework pyegui)

Python bindings for the Rust immediate mode GUI library [egui](https://github.com/emilk/egui),
written with PyO3. The repository is `jobbyworld/finder-rs` (renamed from `pyegui`; personal fork of `gachilord/pyegui`): it holds the framework `pyegui` (the crates `pyegui-*`, the Python module) and the Finder `finder-rs`. The Python module is a single compiled
extension (`pyegui`), there is no Python source: everything public is a `#[pyfunction]` or a
`#[pyclass]` in `src/`.

## Build and run

```bash
python3 -m venv .venv && .venv/bin/pip install maturin
.venv/bin/maturin develop --release     # builds the extension into the venv (about 3 minutes)
.venv/bin/python examples/finder.py     # or examples/widget_gallery.py
```

Launchers to start and pin an app (the Finder example by default; any script, name and icon can be
given, see `--help`):

```bash
python scripts/make_shortcut_windows.py   # Windows: Start menu shortcut (--desktop too), needs pywin32
python scripts/make_app_macos.py          # macOS: ~/Applications/Finder.app, drag it to the Dock
```

On Windows the app has to set the same AppUserModelID as the shortcut (see the end of
`examples/finder.py`), or the taskbar groups its window under Python's icon.

Debug mode: `scripts/finder_debug.sh py|rs [folder]` (or `--debug`, `--log FILE`, `FINDER_DEBUG=1`) keeps the
terminal open and logs the events to it and to `~/.local/share/finder-{py,rs}/debug.log`: files added, updated or
removed in the SQL base, PDF metadata read, mermaid diagrams pre-rendered. The sink is `crates/pyegui-style/src/debuglog.rs`
(`dlog!` in Rust, `pyegui.debug_log_enable` / `debug_log` / `debug_enabled` in Python).

**Cargo features (smaller builds).** `pyegui` and `finder-rs` have the features `pdf` (the PDF reader, viewer and `markdown_to_pdf`,
about 7 MiB of code), `wgpu` (the GPU renderer; without it the window uses OpenGL) and `http-images` (images shown from an
http(s) url); all three are in `default`. A small build:

```bash
cargo build --profile dist -p finder-rs --no-default-features            # no PDF, no wgpu, no http
.venv/bin/maturin develop --release --no-default-features --features pdf # keep only the PDF
```

Without `pdf` the Python names `PdfDocument`, `PdfView`, `pdf_view`, `pdf_thumbnail`, `pdf_info` and `markdown_to_pdf` do not
exist (`finder.py` tests `HAS_PDF`; the docs script takes `--allow-missing`), and finder-rs opens a PDF with the system.
Also `mermaid` (the diagrams: `mermaid-svg`, `usvg`, and `egui-md/mermaid`; without it a ```` ```mermaid ```` block stays a code block).
Also `terminal` (measured: only 0.3 MiB, 20.6 against 20.9 MiB with `--no-default-features`, with the `dist` profile; the shell and Python panes of the dock, `Terminal` / `terminal` in Python; `alacritty_terminal`). Without it finder-rs has
no Shell / Python panes, no terminal toggle, actions or settings (`terminals_off.rs` has the same names doing nothing; a dock layout saved with the
panes drops them), and the Python names `Terminal` and `terminal` do not exist (`finder.py` tests `HAS_TERMINAL`: no Terminal and Python panes, no toggle button, no opacity setting; stand-ins of `Terminal` and `terminal` do nothing).
`notes` and `files` are not features: the tags, the properties, the `.vues` and the file views are woven through the whole of finder-rs
(`app.rs`, `viewer.rs`, `tagsui.rs`, `metaui.rs`...), and the notes are about 1.3 MiB of code.
Measured on finder-rs (stripped): 46.9 MiB at the start; 44.1 with the duplicate `mermaid-svg` / `usvg` versions removed; with
`--no-default-features` (no pdf, mermaid, wgpu, http) 24.9 MiB. The profile counts too: `dist` is now fat LTO with one codegen
unit (35.7 MiB with every feature, instead of 44.1), and `--profile small` adds `opt-level = "s"` (27.3 MiB).
Sizes: `cargo bloat --profile dist -p finder-rs --crates` (set `CARGO_PROFILE_DIST_STRIP=false`, it needs the symbols).

`make develop` is the same without `--release`. Wheels are built by CI (Windows x64 and ARM64, macOS)
and attached to the GitHub Release of a `v*` tag.

## The model in six rules

1. **Immediate mode.** `run_native(title, update_func)` calls `update_func(ctx)` about 60 times per
   second. The whole UI is redrawn each call; nothing is created once and kept in a widget tree.
2. **No callbacks.** A button is `if button_clicked("Save"): ...`. A widget that edits a value takes
   a holder (`Str`, `Int`, `Float`, `Bool`, `Date`, `RGB`) created **outside** the update function and
   reads/writes `holder.value`. See [values](docs/framework/values.md).
3. **Nesting = child ui.** `horizontal(f)`, `group(f)`, `frame(f)`, `scope(f)`, `collapsing(t, f)`...
   call `f()` in a child ui with its own layout and style. Lambdas and closures are the normal way
   to write them. See [layout](docs/framework/layout.md).
4. **Panels first.** `left_panel`, `right_panel`, `top_panel`, `bottom_panel` must be called before
   any other widget of `update_func`, otherwise they are placed inside the current ui. The rest of
   the window is the central panel (what you draw after the panels). The first panel called is the
   outermost one. See [panels](docs/framework/panels.md).
5. **GUI thread only.** The ui stack is a global (`static mut`, see `src/lib.rs`): never call a
   widget function from another thread. Long work goes in a thread that sets a holder or a plain
   variable read by `update_func`.

6. **Layout rules.** `run_native(..., layout=dict(gap=8, rounding=12, background=..., sheet=...,
   opacity=..., outline=..., inner_margin=..., dock=dict(...)))` or `ctx.set_layout(...)` give the look
   of the window once. A window is a sidebar, a central area, a dock (`Dock`), a topbar and a
   bottombar: `sidebar_panel(f)`, `topbar_panel(f)` and `bottombar_panel(f)` draw the boxes, the
   `Dock` and the central area follow the same rules. The **background** is what is seen between the
   boxes, the **sheet** what is seen inside the (rounded) boxes and in the tab of a dock pane (the tab
   that is not active has a fainter sheet). A value is looked up in the call, then in the region, then
   in the global rules, then in the defaults; `DockPane(sheet=...)` colors one pane. Without rules
   nothing changes. See [panels](docs/framework/panels.md) and [styling](docs/framework/styling.md).

Things that bite:

- `key_pressed` returns False while a text field has the focus unless `when_typing=True`. Cmd+C,
  Cmd+X and Cmd+V are turned into egui copy/cut/paste events by egui-winit (no key event): `key_pressed("Cmd+C")` reads those events
  (`pyegui_core::clipboard::take_shortcut`), and on Windows reads Ctrl+V from the keyboard, since a paste of files sends no event.
- `path_breadcrumb(max_width=...)` takes exactly what it is given: give it `available_width()` minus what follows it in
  the row (its measured width and the row spacing). It draws its own text field: a click on its last element (the
  folder or the file itself) opens it (Enter goes to a path that exists, Escape or a click elsewhere gives up), so
  there is no button to reserve room for: `edit_button=True` brings the old "…" back, and its width is **inside**
  `max_width`, never added to it. An under-estimate of what follows pushes the right side out of the row, and a row
  that learns its widths from what fits then goes back and forth at every frame at one window width (see `measure`
  in `finder.py`). The field takes the `max_width` too.
- `scroll_area_vertical` and `table*` clip their content to the width they are given; use
  `scroll_area_both` or the automatic horizontal scroll of `table(column_widths=[...])` to reach
  wider content.
- A `TreeView` and a `Dock` are state objects: create them once, outside `update_func`. Their
  nodes/panes may be rebuilt every frame.
- `FileListView`, `FileIconView`, `FileTreeView` and `FileWatcher` are state objects too. A view
  without `watcher=` uses one shared default watcher. The context menu function of a view may read
  and change the view (it is called once the view is drawn).
- A `Terminal` is a state object too. Its shell starts the first time it is drawn (a pane in a tab
  that was never shown has no shell yet; `send` and `run` are kept until then). While it has the
  focus the keys go to the shell and `key_pressed` returns False unless `when_typing=True`.
- On macOS the window buttons are drawn over the content when `fullsize_content=True`: leave about
  26 points free at the top of the first panel.
- `ctx.set_*` style methods are meant to be called on the first frame and when the user changes the
  theme, not every frame.

## Reference by theme

Each file lists every function and class of the theme with its signature, its keyword arguments and
an example. They are generated from the docstrings, see "Keeping the reference up to date".

| Theme | File | What is in it |
|---|---|---|
| Application and context | [app.md](docs/framework/app.md) | `run_native`, `Context` (clipboard, open_url), `Backdrop`, `pixels_per_point` |
| Values | [values.md](docs/framework/values.md) | `Str`, `Int`, `Float`, `Bool`, `Date`, `RGB`, `RGBA`, `Response` |
| Notes | [notes.md](docs/framework/notes.md) | `frontmatter_read` / `frontmatter_write` (the YAML properties of a note, written by editing lines), `frontmatter_types`, `NoteProperties` / `note_properties` (the Properties block of Obsidian) |
| Text | [text.md](docs/framework/text.md) | headings, labels, code, code_view (syntax highlighting), links, badges, markdown with mermaid, `markdown_to_pdf` (a markdown text to a PDF, still drawn by `egui_commonmark`, so its look is no longer that of `markdown()`: themes, cover, table of contents, bookmarks, header and footer) |
| Buttons and inputs | [inputs.md](docs/framework/inputs.md) | buttons, checkbox, radio, switch, sliders, text edits, color and date pickers, progress, `Tags`/`tags_edit` (tags with levels and colors), `TagTreeView`/`tag_tree_view` (their tree), `PropertySet`/`property_set` (a property grid like the Properties window of Visual Studio: rows in groups that fold or sorted by name, a filter, a splitter, a description; it returns the changes) |
| Layout | [layout.md](docs/framework/layout.md) | horizontal/vertical, grid, columns, group, frame, sizes, scroll areas, enable/disable |
| Panels and popups | [panels.md](docs/framework/panels.md) | `sidebar_panel`/`topbar_panel`/`bottombar_panel`, side/top/bottom panels, window, modal, menus, tooltips, context menu |
| Data | [data.md](docs/framework/data.md) | `table`, `table_ui`, `tree_view`, plots |
| Shell | [shell.md](docs/framework/shell.md) | `macshell` (the whole window of a quick app in one call: a sidebar of three slots, a body column of a top bar, a `Dock` and a bottom bar, the chrome and the background), `macbar` (a bar of three slots, the center really centered, the background moves the window), `macshell_state`/`macshell_restore`, the `shell.*` tokens |
| Views of the database | [vues.md](docs/framework/vues.md) | `VuesFile` (the state of a `.vues`: `query` gives the SQL and its parameters for the app's `sqlite3`, `set_rows` takes the rows with the meta values and the tags), `vues_view` (tabs, toolbar, table / calendar / kanban; returns the cells, tags and configuration changed), `vues_parse`, `vues_apply`, `vues_validate` |
| Docking | [docking.md](docs/framework/docking.md) | `Dock`, `DockPane`, `DockContainer`, `DockTabBar`, `dock_area` |
| Terminal | [terminal.md](docs/framework/terminal.md) | `Terminal` (a shell in a pseudo terminal: `run`, `send`, `restart`, `title`, `text`, `set_colors` for light and dark, `font`), `terminal` to draw it, e.g. in a `DockPane` |
| File views | [files.md](docs/framework/files.md) | `FileListView`, `FileIconView`, `FileTreeView` and their draw functions, `FileWatcher` (folders kept up to date with the disk), `path_breadcrumb` and `path_combo` |
| Images and icons | [images.md](docs/framework/images.md) | `image`, image buttons, tinted SVG icons, native `file_icon` |
| PDF | [pdf.md](docs/framework/pdf.md) | `pdf_info` (metadata, dates, rights: replaces pypdf), `PdfDocument` (async open, `text`, `outline`, `render_png`), `PdfView`/`pdf_view` (viewer: scroll, zoom, fit, rotation, dark, search, text selection, links) and `pdf_thumbnail`; Cargo feature `pdf`, on by default |
| Keyboard, mouse, drag and drop | [interaction.md](docs/framework/interaction.md) | `key_pressed`, `typed_text`, `modifiers`, `pointer_pos`, `interactive` (a clickable/draggable area with its `rect`), `draw_rect`, `dnd_drag_source`, `dnd_drop_zone`, and the drag and drop with the Finder: `dropped_files`, `hovered_files`, `start_file_drag`, `dragged_files`, `system_modifiers` (the copy and move of what is dropped: `drop_operation`, `FileTransfer` in [files.md](docs/framework/files.md)) |
| Styling | [styling.md](docs/framework/styling.md) | light/dark/system theme, accent, `set_style`, `set_layout` (layout rules), fonts, glass and native backdrops |

Index of all files: [docs/framework/README.md](docs/framework/README.md).

## Examples (`examples/`)

Three scripts, nothing else to import (`finder.py` holds its own tags database and PDF reader):

| File | Shows |
|---|---|
| `widget_gallery.py` | most widgets, one after the other |
| `style_doc.py` | the style of every widget (background, border, text, rounding, font) in each state and in both themes, the tokens of the style with the widgets that use them, an editor of the style sheet (`Context.style_snapshot`, `Context.set_style_tokens`), a global transparency, saved to JSON |
| `finder.py` | a mini Finder, the reference for a real desktop layout: sidebar, toolbar, list/icon/tree views, preview, a right-hand **Dock** with an **Actions** pane, tags (`Tags`, `tags_edit`, `TagTreeView`) kept in a SQLite file (`TagStore`, shared with `finder-rs`), folders watched by the `FileWatcher`, a PDF viewer (`PdfView`, `pdf_thumbnail`, `pdf_info`), terminals in the dock, layout rules and glass, the window, theme, view, folder and dock layout kept between runs |

The folders `examples/icons` (the SVG icons of the bars) and `examples/app_icon` (the icon of the app) are used by
`finder.py` and by `finder-rs`.

`finder.py` is themable by the style sheets of `examples/style_sheets` (chooser *Feuille de style* of its look panel,
`FINDER_SHEET=name` to try one): the tokens of the sheet go to `set_style_tokens`, and an `"app"` section (`light` / `dark`)
gives what is not a token of the framework: the `APP_STYLE` table of `finder.py` (strokes of the boxes, roundings, fills under
the mouse, dialogs, the gaps of the dock, the glass, the blur, the colors of the terminals), read by `app("name")`. A new
hard-coded look value of `finder.py` goes in `APP_STYLE`, not in the code. `scripts/make_finder_sheet.py` writes the sheet `finder`.

`finder.py` is the reference for a real desktop layout. Its Actions pane works like the Actions
dock of the PyQt app `pyfinder`: one registry (`ACTIONS`: category, label, icon, shortcut, enabled
predicate, run) read by both the panel and the keyboard, so an action is declared once.

## Workspace, `core/` and `finder-rs/`

The repository is a Cargo workspace of three crates:

- `pyegui` (root, `src/`): the Python extension built by maturin. It keeps the ui stack, the kwargs and the
  `#[pyfunction]` / `#[pyclass]` wrappers.
- `pyegui-core` (`core/`): what does not depend on Python, shared with the Rust applications: `watcher`
  (`Core`), `transfer` (`Transfer`, `drop_operation_for`), `pdf`, `pdf_nav`, `pdf_text`, `pdf_view`
  (`PdfDocument`, `PdfView`, `pdf_view`, `pdf_thumbnail`), `terminal` (`Terminal`, `show`), `tags` (`Tags`, `tags_edit`, the chips), `dock_draw` (outlines of tabs and panes, corners smoothed over one pixel, `snap`), `titlebar` (window buttons, edge resize), `shell` (the layout of `macshell` and `macbar`, the `shell.*` tokens), `markdown`
  (`show`, `code_view`), `gherkin`, `style`, `window` (native backdrops, blur, corner radius), `icons`, `path` (breadcrumb, combo), `date_range` (`DateRange`, `date_range_picker`), `date_input` (`parse_date`, `parse_range`: dates typed in French, with `rosetta-date`), `human_date` (`human_day`, `human_datetime`, `human_ago`, `human_full_date`: dates said in French), `embed` (the sub documents of Obsidian, read only: `parse` of `![[...]]` and `links` of `[[...]]` outside code, `LinkIndex` (a trait: the app says which file a name is; `FileIndex` is a list in memory, `candidates` and `nearest` the rules of Obsidian: case, accents, the file nearest to the note), `section` and `block`, `resolve` into `Chunk`s with a depth limit and no cycle, `body_with_front`), `note_view` (`note_body`: the body of a note with its embeds in boxes, returns `OpenRequest`s; a `![[x.vues]]` is a box titled "Vues: x" that `vues_renderer` fills; the `.base` files of Obsidian are no longer read: the `.vues` replace them), `base` / `base_expr` / `base_edit` / `base_config` / `toolbar_texts` (what the `.vues` are built on: the model of the YAML, the formula language, the line-by-line edit of its text, the toolbar (`ToolbarInput::new`; `kinds`, `group`, `columns` and `toolbar_with`), `BaseTexts::french`), `vues` (the `.vues` files of `docs/vues-format.md`: `Vues::parse` with its warnings, `field`, `resolve_roots`, `apply` of `VuesEdit` by editing only the lines concerned, `validate`), `vues_query` (the query of a `.vues`: `compile` gives the SQL with bound parameters for the app's own connection and a residual filter, `RowData`, `Evaluator`, `Query::finish` for the residual, the sort and the limit), `vues_table` (the table view of a `.vues`: `table_view` on the data grid, cells of the meta properties edited by type, returns the `CellEdit`s in the stored form and the `VuesEdit`s of the widths, sort, order and pinned columns, writes nothing), `kanban` (a kanban board not tied to files: `KanbanColumn`, `KanbanCard`, `kanban`, a card dragged to another column is told as a `Move`, the board moves nothing), `vues_kanban` (the kanban view of a `.vues` on it: `board_of` a single choice or `tags.children`, `columns_of`, `kanban_view` returns the `CellEdit`s and `TagMove`s, writes nothing), `calendar` (a calendar not tied to files: month, week and agenda, `CalEvent` of one or several days, an event dragged to another day is told as a `Reschedule`, the words of `human_date`), `vues_calendar` (the calendar view of a `.vues` on it: `events_of`, `move_edits` of `date` and `end`, `calendar_view` returns the `CellEdit`s and the `SetCalendarMode`, writes nothing), `vues_group` (the `groupBy` of a view: `groups_of` splits the rows by the text of a field, a choice in the order of its options, the empty group last; a table folds the groups, a kanban has a lane per group, a calendar a color and a legend per group), `vues_view` (a `.vues` drawn whole: `vues_view` with one tab per view and a "+", the toolbar of `base_config` (`toolbar_with`: menus Cible and Réglages first, the types of the `.vues`, no Grouper) and the table, calendar or kanban; it returns the `VuesEdit`s for `vues::apply`, shown at once, and `view_changed` for the app to build the query again; writes nothing), `property_set` (`PropertySetState`, `property_set`, `Property`, `Change`), `frontmatter` (the YAML properties of a markdown note: `split`, `read`, `apply` writes by editing only the lines of the key, `PropType` and the types of `.obsidian/types.json`), `note_properties` (the folding Properties block of a note on `property_set`: `NotePropertiesState`, `note_properties`, `NoteChange`, `edits`), `columns`, `meta` (meta properties: types, configuration of the lists, the stored form of a value), `grid` (`GridState`, `show`, `arrange`: the data grid that is not tied to files, flat or tree, columns that move, hide and pin, cells edited in place; `DataGrid` / `data_grid` in Python), `table` (the table with sort, filters and pinned columns, drawn by `table(view=...)` and by the Base SQL pane of finder-rs) and `files` (the file views: `FolderView`, `TreeState`, `draw_folder`, `draw_tree`, `Hooks` with Rust closures for badges and extra columns). A module of `src/` that moved to the core keeps only
  its wrappers (see `src/watcher.rs`, `src/terminal.rs`, `src/pdf_view.rs`); options read from kwargs become
  a struct of the core (`TerminalOptions`, `MarkdownOptions`, `PdfViewOptions`...). Still in `src/` because
  they hold Python callbacks: `dock`, `tags`, `table`, `tree`, `widgets`, `containers`; `files` and `columns` keep only the Python classes, the kwargs and the conversion of Python functions to closures.
  `cargo test --workspace` runs the tests of the core.

**The core is eight crates** (`crates/`, one per theme, `pyegui-core` re-exports them all under the old module paths so
`src/` and `finder-rs` import `pyegui_core::files::...` as before). Dependencies go one way: `pyegui-style` (tokens, debug log)
<- `pyegui-widgets` (columns, table, grid, tabs, dates, calendar, kanban, chips, icons) <- `pyegui-files` (file views, watcher,
transfer, path bar) <- `pyegui-shell` (window, shell, layout, sheets, native drag and drop); `pyegui-notes` (frontmatter, embeds,
meta, tags, property set, bases, `.vues`) sits on style, widgets, files and text; `pyegui-text` (markdown, Gherkin, markdown to PDF,
feature `pdf`), `pyegui-pdf` and `pyegui-terminal` are leaves. A new module goes in the crate of its theme and must not import a crate
above it. `cargo test --workspace` runs the tests of every crate (`pyegui-core` itself has none).

- `finder-rs` (`finder-rs/`): the Finder in pure Rust (binary `finder`), the equivalent of `examples/finder.py`.
  The window is laid out by `pyegui_core::shell::show` (the same layout as `macshell`: a sidebar as tall as the window with its bars, the body column, the boxes of `pyegui_core::layout`), fed with the `shell.*` and `layout.*` tokens of the style sheets; its background (picture, native glass, tint, effects, window shadow) is given by `pyegui_core::shell::{prepare, apply_pending}` and `pyegui_core::backdrop_image`, the same code as `macshell`. The `Look` of each theme holds the values the user chose for `shell.*` and `layout.<region>.*`, and the Appearance panel has the same rows as `examples/finder.py`, with the save to a style sheet (`save_to_sheet`: the values shown go as tokens in the light or dark dict of the sheet, `finder` becomes `macshell_finder`). The dock reads `layout.dock.margin`, `gap`, `inner_margin` and `rounding` (`dock.rs`, `apply_dock_defaults` gives the `pane_margin` / `unified_gap` of the sheet when the sheet has no such token).
  `actions.rs` (one registry of actions read by the pane, the context menu and the shortcuts), `app.rs` (window,
  state, file operations), `dock.rs` (`egui_tiles`), `views.rs` (the file views of the core, fed with the folder, selection and sort of the app), `viewer.rs`
  (markdown, code, image, PDF), `terminals.rs`, `tagstore.rs` (SQLite, same schema as `TagStore` of `examples/finder.py`) and
  `tagsui.rs`, `metastore.rs` and `metaui.rs` (meta properties: the definitions and values in `tags.db`, the "Propriétés" pane and the window of the definitions), `search.rs` (the "Recherche" pane: a walk of the disk), `indexsearch.rs` (the "Index" pane: the same criteria plus the ones of the PDF files, as one bound SQL query on `files` and `pdf_info` of `tags.db`, read only), `vuesbody.rs` (a `.vues` in the viewer: the query of the core run on its own read connection and read again when the file, the view or the database changes, `data_version` included; the cells go to the meta store, the tag moves to the tag store, the configuration to the file by `basewrite::write_guarded`), `model.rs`. Build `cargo build --profile dist -p finder-rs`; on macOS

  `python scripts/bundle_finder_macos.py makes dist/Finder.app and dist/Finder.dmg`. The CI builds
  and attaches the executables of Windows (x64, ARM64), macOS (x86_64, aarch64) and Linux to the release.
  Notes (`notes.rs`, `notelinks.rs`, `viewer.rs`): the body is drawn by `note_view::note_body` (embeds read only, French texts of
  `NOTE_BODY_TEXTS`), with the links asked of the SQLite database (`notelinks::with_index`: a `SqlIndex` that reads the table `files` of `tags.db`, nothing walks the disk; its answers are kept and forgotten when the watcher says the disk changed,
  at most every `note_refresh`). The modes are Rendu / Édition / Source (finder.py has the three: a `segmented_buttons` of three icons eye / pencil / code, Vue / Édition / Source, in the topbar, left of the views of the files, shown only while a markdown note is in the viewer (`mode_request`, applied by `reader()` in the same frame); Source is the file as it is on the disk, `code_view` markdown, read only, and the Properties block shows in Vue only). The body typed goes through the same guarded queue as the properties (`NoteEditor`: one pending body bound to the
  path, debounce, double read, nothing if empty or front matter not closed, atomic write, flush when the mode, the note or the window
  changes), written only if the disk body is the one the typing started from; else conflict ("Écraser avec ma saisie" / "Recharger le
  fichier"), and when the note is left the typing goes to `<nom> (saisie non enregistrée HHMMSS).md`. A missing link asks "Créer la note"
  (`notelinks::create_target`, same cleaning as finder.py, `..` refused, `create_new`); never created without the answer. The links
  followed push a stop in `History` (`model.rs`: folder plus the file in the viewer, its mode and scroll), so Précédent / Suivant come back
  to the note; a note gone leaves its stop on the folder. URLs: the core opens them (`open_links`), the app does not open them again. The conflict choice is shown in every mode while it lasts. Differences with `finder.py` (écarts avec finder.py): its trail of notes is a separate trace
  with a fall back on `leave_reader`, finder-rs puts the note in `History` (a stop = folder + file + mode + scroll); a note gone leaves its stop
  on the folder. The modes are chosen in the topbar by an icon segmented control (eye Vue, pencil Édition, code Source) left of the views of the files, only while a
  markdown note is open (`note_modes_gap` of the sheet, 8; counted in the width that hides the search): the click only asks (`Viewer::requested`), the viewer applies it at the
  start of its frame, with the guarded write, like finder.py (`mode_request`). A link points only at a file that the Finder has indexed (the table `files`). The name of a note to create comes from `embed::sanitize_note_name`.
  The breadcrumb of the bottom bar (`path_bar`) shows, like `path_bar_path` of finder.py, the file open in the viewer, else the one item selected, else the current folder (a file
  that is gone is left out) and edits itself (core): a click on a folder segment closes the viewer and goes there, a click on the last
  element or ⌘L ("Saisir un chemin", `begin_edit`) opens the field, Enter on a folder goes there, on a file goes to its folder and opens it by
  the way of the links (`follow`: history and guarded write). No "…" button, no reserve in its width.
  Not done compared with `finder.py`: Windows Explorer integration. The Properties block of a markdown note is in `notes.rs` (`NoteEditor`, shown by `viewer.rs`: `note_properties`, debounce 0.6 s, written when the note is left and when the window closes, types in `.obsidian/types.json`).

  **Rule: finder-rs conforms to the framework.** It draws with the widgets, styles and tokens of `pyegui-core` and takes its
  look from the style sheets, like `finder.py`. A value drawn by hand, hard-coded, or a widget rebuilt in `finder-rs/` instead of
  using the core is a **deviation**: it is never kept silently. Either the framework evolves (a new token, option or widget in
  `core/`) or the deviation is arbitrated by the owner and written down here with its reason. Finder-rs uses the framework the way `finder.py` does: the same widgets and painters of the core (the dock tabs, the rows, the segmented
  controls...), evolving the core when something is missing, instead of drawing by hand. Rule of arbitration: **follow `finder.py`** (its sheet values, its `app(...)` table, its constants). Deviations accepted so far,
  because `finder.py` has the same value hard-coded or no value at all: the drop overlay (`from_black_alpha(110)`), the faded row of a
  tag being dragged (`panel_fill * 0.6`), the accent strokes of the drop outline and line (2 px), the plain background colors
  (22,24,30) and (235,235,240), the glass base alpha 60 of the secondary windows, the accent palette, the option color fallback
  `from_gray(150)`, the background of the PDF viewer, and the file list selection fill (drawn in `core/`, the same in both apps).
  Not accepted, to be brought to the value of `finder.py`: the error text (`finder.py`: 220,90,90), the dock roundings and
  margins (`dock_rounding`, `pane_margin`, `unified_gap` of the sheet) and everything of the dock tabs.

## Source map (`src/`)

| File | Content |
|---|---|
| `lib.rs` | the ui stack, `run_native`, `Context`, value holders, layout and text functions, scroll areas |
| `widgets.rs` | buttons, inputs, `key_pressed`, drag and drop, size helpers |
| `containers.rs` | panels, windows, modals, menus, tooltips, grid, frame |
| `table.rs`, `tree.rs`, `plot.rs` | data widgets (`egui_extras`, `egui_ltreeview`, `egui_plot`) |
| `layout.rs` | layout rules: tokens, regions, `sidebar_panel`, `topbar_panel`, `bottombar_panel`, the central frame |
| `shell.rs` | `macshell`, `macbar`, `macshell_state`, `macshell_restore`: the wrappers of `pyegui_core::shell` (slots as Python functions, the kwargs of the shell), the chrome, the backdrop, the picture and the filters of the window asked when they change, the window buttons of macOS moved at each frame |
| `dock.rs` | docking (`egui_dock`) |
| `terminal.rs` | `Terminal` and `terminal`: the pseudo terminal and its grid (`alacritty_terminal`), drawn cell by cell, keys and mouse sent to the shell |
| `gherkin.rs` | Gherkin (`.feature`) colors for `code_view`: blocks, steps, tags, comments, tables, doc strings, in English and French |
| `markdown.rs` | `markdown()` drawn by `egui-md` (read only, one parsed document kept per text; options of the column, wide blocks, mermaid theme set at each frame), `code_view`, the mermaid pre-render kept for `markdown_to_pdf` |
| `markdown_pdf.rs` | `markdown_to_pdf`: the markdown is drawn by egui with no window (same code as `markdown()`), cut into pages between two rows of text, and the shapes (glyphs shaped by `harfrust` like egui does, rectangles, images) are written with `craft-pdf` `write` (krilla); the cover, the table of contents and the header and footer are drawn by egui too; the headings are read with `pulldown-cmark` and found again in the shapes by their text |
| `style.rs` | themes, accent, glass, `set_style` |
| `watcher.rs` | `FileWatcher`: listings of folders cached and watched with `notify`, a change asks for a repaint |
| `files.rs` | `FileListView`, `FileIconView`, `FileTreeView` and their draw functions |
| `path.rs` | `path_breadcrumb` and `path_combo` |
| `tags.rs` | `Tags`, `tags_edit`, `TagTreeView` and `tag_tree_view` |
| `frontmatter.rs` | `frontmatter_*` and `NoteProperties` / `note_properties`: the wrappers of `pyegui_core::frontmatter` and `note_properties` |
| `base.rs` | what `vues.rs` shares: filters and sort keys as Python values, the keys of the toolbar texts (the `.base` functions are gone) |
| `vues.rs` | `VuesFile`, `vues_view`, `vues_parse`, `vues_apply`, `vues_validate`: the wrappers of `pyegui_core::vues*` (edits and events as tuples, rows of `sqlite3` as sequences of the columns of the SELECT) |
| `property_set.rs` | `PropertySet` and `property_set`: the wrappers (dicts to `Property`, `Change` to tuples) of `pyegui_core::property_set` |
| `embed.rs` | `LinkIndex` (a function of the app resolves the names), `link_pick`, `embeds_parse`, `wikilinks_parse`, `note_extract`, `note_body`, `body_with_front`: the wrappers of `pyegui_core::embed` and `note_view` (the index keeps the resolved embeds of each `id`) |
| `pdf_view.rs` | `PdfDocument`, `PdfView`, `pdf_view`, `pdf_thumbnail`: pages drawn by threads (`craft-pdf` raster), textures kept in a cache with a memory budget, the search thread, selection, rotation |
| `pdf_text.rs` | the text of a page with the box of every character (an interpreter `Device`), search folding, hit tests, selection rectangles |
| `viewport.rs` | `Viewport`: other windows of the app (egui immediate viewports) drawn after the main window by `draw_frame` of `lib.rs`, with the same ui stack one window at a time |
| `titlebar.rs` | `custom_titlebar`: `window_controls`, `window_drag_area` and the resize by the edges of a window without a title bar of the system (`edge_resize`, called at each frame) |
| `cursor.rs` | `set_cursor`: custom mouse cursors from a file (`.cur`, `.ani`, `.ico`, `.png`, `.svg`), on Windows only (the window is subclassed to answer `WM_SETCURSOR`); the open and closed hands of the PDF pan are the SVG of `src/cursors/` |
| `pdf_nav.rs` | the links of a page and the bookmarks of a document, read from the objects of the file |
| `pdf.rs` | `pdf_info`, with `craft-pdf` (git dependency of `storytold/craft-libs` pinned by its rev, with the `[patch.crates-io]` of `Cargo.toml` at the same rev; feature `pdf`) |
| `icons.rs` | `file_icon` (native file icons) |
| `transfer.rs` | `drop_operation`, `same_volume` and `FileTransfer`: copy or move dropped files in a thread, with a progress |
| `native_dnd.rs` | drag and drop with the system: `dropped_files`, `hovered_files`, `start_file_drag` (a drag session of AppKit on macOS), `dragged_files`, the pointer read from the system |

Conventions when adding a function: a `#[pyfunction]` with a docstring in the same style as the
others (summary, `Args:` / `Keyword args:` sections, an `Example::` block), registered in the
`register` function of its file. Optional arguments use `**kwargs` read with `kwarg::<T>(kwargs, "name")?`.
Get the ui with `current_ui(&UI)?` and run nested update functions with `run_nested_update_func`.

## Keeping the reference up to date

```bash
.venv/bin/maturin develop --release
.venv/bin/python scripts/gen_framework_docs.py
```

`scripts/gen_framework_docs.py` rewrites `docs/framework/*.md` from the docstrings of the built
module. The themes and their introductions are in its `THEMES` list. A public name that is in no
theme makes the script fail, so add a new function to a theme there. Never edit the generated
files by hand: fix the docstring in `src/` instead.

Other documentation: `README.rst` (install and usage), `docs/` (Sphinx site), [docs/finder-database.md](docs/finder-database.md) (the SQLite schema shared by `finder.py` and `finder-rs`: tags, items, files, pdf_info, favorites, meta properties), [docs/stores/](docs/stores/README.md) (specification, not implemented: the interface of the stores, SQLite, Tantivy, MariaDB, PostgreSQL, and the extraction pipelines), [docs/vues-format.md](docs/vues-format.md) (the `.vues` files: a target compiled to an SQL query on `tags.db` and table / calendar / kanban views; in the core, in Python and in both Finders; examples in `examples/vues/`), `CHANGELOG.md`,
`TODO.md` (egui features not bound yet), `guides/` (small how-to scripts).
