# Architecture

`finder-rs` is a Cargo workspace: one application and the libraries it is made of. The dependencies go one way.

```
finder-style     tokens of the style, themes, the debug log
   ^
finder-widgets   columns, bar of a view, table, data grid, tabs, dates, calendar, kanban, chips, icons, menu lists
   ^
finder-files     file views (list, icons, tree), watcher, pins and network drives, transfers, path bar
   ^
finder-shell     window, shell, layout rules, style sheets, native backdrops, drag and drop

finder-dates     dates typed and said in French (no egui); re-exported by finder-widgets
finder-notes     frontmatter, embeds, meta properties, tags, property set, bases, .vues   (on style, widgets, files, text)
finder-store     the SQLite store and what runs on it, nothing drawn (on style, dates, notes): tags, favorites, files index,
                 PDF metadata, meta values, the query of the Index pane, the links of the notes, the rows of a .vues,
                 the guarded write of a file
finder-text      markdown, Gherkin, markdown to PDF                                       leaf, feature pdf / mermaid
finder-pdf       PDF reader and viewer                                                   leaf, feature pdf
finder-terminal  terminal (alacritty_terminal)                                           leaf, feature terminal
finder-ctl       executable: tags, properties, index and its rules from a terminal, MCP server (on store: finder_store::ops, indexops)

finder-rs        the application: depends on all of them
```

A new module goes in the crate of its theme and must not import a crate above it.

## The application (`finder-rs/src`)

| File | Content |
|---|---|
| `main.rs` | arguments, debug log, the window |
| `app/mod.rs` | the state (`FinderApp`, `Saved`, `Look`), construction, saving, the frame |
| `app/*.rs` | the methods of `FinderApp` by theme: `tabs`, `navigation`, `indexing`, `file_ops`, `appearance`, `bars`, `tags_ui`, `preview`, `dialogs`, `docks`, `terminal_ui` (open a terminal of a profile, `ActiveView`, the dock requests, the editor of the profiles) |
| `app/settings.rs`, `app/zones.rs`, `app/appearance.rs` | the settings window ("Réglages…", Ctrl/Cmd+,): a viewport of its own with pages, a search over every setting and cards by group; the Appearance page (the disposition Unified / Split / Disjoint, the schema of the zones, the background System / Manual); the rows of the settings and the `Look` saved to a sheet |
| `actions.rs` | one registry of actions, read by the pane, the context menu, the palette and the shortcuts |
| `dock.rs` | the dock (`egui_tiles`): the *Vue centrale* (a tab per folder), the *Tiroir du bas* (terminals, Base SQL, Aide) and the *Onglets d'outils* (Récents, Recherche, Index, Activités), layout saved; every tab closes, the + of a bar of folders or terminals opens one (`new_tab_menu`), `place` puts a pane at a `Spot`; `side_content` draws the pane of a section |
| `sidepanel.rs` | the *Panneau de droite* (Aperçu, Actions, Étiquettes, Propriétés): its panes as sections that fold (`SidePanel`: sections and width saved; the folding is `closed_sections` under `volet:<title>`) |
| `views.rs`, `viewer.rs` | the file views fed with the folder, selection and sort; the viewer (markdown, code, image, PDF) |
| `activity.rs`, `activity_pane.rs`, `app/activity.rs` | the Activités pane: the journal (the kinds of notify in French, bursts merged, filters), the pins (`finder_files::pins`, checked on a thread, `finder_files::netdrive`), a line opens what it shows |
| `notes.rs`, `notelinks.rs` | the notes: properties, body edited through a guarded queue, links asked of the database (the watcher and the sheet around `finder_store::notelinks`) |
| `tagsui.rs`, `metaui.rs`, `search.rs`, `indexsearch.rs`, `sqlpane.rs`, `vuesbody.rs` | the panes of tags, properties, search, index, SQL, and a `.vues` in the viewer (the criteria and queries are in `finder-store`) |
| `help.rs` | the help: the pages of `assets/help/*.md` compiled in (`PAGES`), the pane *Aide* of the *Tiroir du bas* (`Pane::Help`), its links `help:<page>#<chapitre>` and the diagram of the window `assets/help/fenetre.svg` (`WINDOW_DIAGRAM`, given to egui as `bytes://help/fenetre.svg`) ([help-todo.md](help-todo.md)) |
| `terminals.rs`, `terminals_off.rs`, `terminal_profiles.rs` | the terminals open (`Pane::Terminal(n)`, one program each), the same names doing nothing without the feature; the profiles of *Réglages › Terminal* (command, arguments, folder, place) and the tabs saved, data only, in every build |
| `sheets.rs`, `cards.rs`, `glyphs.rs` | style sheets, the cards of the look, the icons of the bars |
| `model.rs`, `openapps.rs` | folder, history and note modes; opening a file with another app |

## The parts of the window

The window has nine named parts; the help page `fenetre` (*Les parties de la fenêtre*) and the diagram `assets/help/fenetre.svg`
define them, and every help page and doc uses these names. The code draws them as follows.

| Name | In the code |
|---|---|
| *Barre d'outils* | `app/bars.rs` (`toolbar`, `other_toolbar` for a terminal, the help or no tab: `FinderApp::active_view`); the theme button is `theme_control` of `app/appearance.rs` |
| *Barre latérale* | `app/bars.rs` (`sidebar`, `sidebar_top`, `sidebar_bottom`), the full height of the window |
| *Vue centrale* | `Pane::Central(n)` of `dock.rs`, one tab per folder; a file open replaces the list in the same tab |
| *Barre de vue* | `finder_widgets::view_bar`, drawn at the top of a file view |
| *Tiroir du bas* | the panes `Terminal(n)`, `Sql`, `Help` of the dock (`in_drawer`, `Spot::Drawer`), below the folder; `central_min_height` keeps the folder tall enough |
| *Onglets d'outils* | `dock::TOOLS` (`Search`, `Index`, `Recent`, `Activity`), added at the right of the folder |
| *Dock* | the `egui_tiles` tree of `dock.rs`: the three parts above; its tabs are shown or hidden one by one in the menu of the theme button (`dock::tabs`; not the terminals: action *Ouvrir un terminal*, the + of a bar) |
| *Panneau de droite* | `sidepanel.rs`, `dock::SIDE`; the button *Volets* (⌘J, `show_dock`) shows it and its right-click menu (`dock::menu`) checks its sections and resets the layout |
| *Barre du bas* | `app/bars.rs` (`bottom_bar`, `path_bar`, `status_bar`), after `active_view` too |

## Features

`pdf`, `mermaid`, `terminal`, `python`, `wgpu`, `http-images` and `heic`, all in `default` (see the README). Without `terminal`
no terminal opens (the profiles are still saved), the actions, the + entries and the editor of the profiles are left out;
a dock layout saved with terminal tabs drops them.
`notes` and `files` are not features: tags, properties, `.vues` and the file views run through the whole application.

## Environment variables for the checks of the look

`FINDER_OPEN=file` opens a file at the start, `FINDER_APPEARANCE=1` opens the settings window by itself,
`FINDER_DISPOSITION=unified|split|disjoint` forces the disposition, `FINDER_WINDOW2=1` opens a second window,
`FINDER_SHEETS=dir` adds style sheets, `FINDER_TAGS=path` changes the database.

## Resources and tooling

- `assets/`: `icons/` (the SVG icons of the bars), `app_icon/`, `style_sheets/` (read at start, a copy is embedded),
  `fonts/`, `cursors/`, `vues/` (examples of `.vues` and of a note that embeds them). They are included in the
  executable by `include_bytes!`; the style sheets are also looked up next to the executable (`FINDER_SHEETS`).
- `xtask/`: `cargo xtask bundle-macos | shellext | debug`.
- `shellext/`: the DLL of the Windows 11 context menu, in its own workspace.
- `vendor/egui_ltreeview`: `egui_ltreeview` 0.10 moved to egui 0.38 (no release yet), applied by `[patch.crates-io]`.

## Rule: the look comes from the style sheets

The application draws with the widgets, styles and tokens of the crates and takes its look from the sheets of
`assets/style_sheets` (`shell.*`, `layout.<region>.*`, `tabs.*`, and the `"app"` section for what is not a token).
A sheet is written in three levels: `"primitives"` (its palette `gray.900`, `blue.400`…, its three radii
`radius.s|m|l` and the steps of the grid of 4 `space.1…8`), `"roles"` per theme (`ink`, `ink.weak`, `surface.panel`,
`selection`, `accent`…, naming primitives), and the tokens of the components, which name a role or a primitive
(`"{ink}"`, `"{accent}/40"`) and write no color out. The text sizes drawn by hand are the seven of
`finder_style::scale::text` (11 to 28), the rows of the views have two densities (`grid_style::row_height`: 24 or 32),
and a dialog's buttons take a role (`finder_widgets::button`: primary, secondary, danger, icon, toggle). Tests hold it:
`sheets::tests` checks the levels, the scales and the contrasts of the five sheets.
A value hard-coded in `finder-rs/` is a deviation: put it in the sheet, or add a token or an option to a crate.
Deviations accepted so far: the drop overlay (`from_black_alpha(110)`), the faded row of a tag being dragged
(`panel_fill * 0.6`), the accent strokes of the drop outline and line (2 px), the plain background colors
(22,24,30) and (235,235,240), the opaque base of the glass of a secondary window that has no native backdrop, the
accent palette, the fallback color of an option `from_gray(150)`, the background of the PDF viewer, the fill of the
selected row of the file list, and the settings window (`app/settings.rs`,
`app/zones.rs`): the width of its sidebar (220), its cards (rounding 10, margins 10×4, `faint_bg_color`), the
diagram of the dispositions and the base colors of a Manual background (#202124, #f2f2f4).

See also: [finder-database.md](finder-database.md) (the schema), [vues-format.md](vues-format.md) (the `.vues`),
[stores/](stores/README.md) (a specification of other stores, not implemented), [plan-conversion.md](plan-conversion.md)
(how this repository stopped being a Python framework).
