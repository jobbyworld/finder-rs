# Help in the application: what is left

The application has a help: the action *Afficher l'aide* (palette, F1) opens the pane *Aide* of the dock
(`Pane::Help`), with the list of the pages and the page drawn read only by egui-md. The pages are short, for the users,
in French, in `assets/help/*.md`, compiled into the executable by `finder-rs/src/help.rs` (`PAGES`: key, title, text,
read with `include_str!`; no file next to the bundle, the help works offline). The spec of the `.vues`
([vues-format.md](vues-format.md)) stays written for developers and is not the help.

| Page | Sums up |
|---|---|
| `accueil` | the list of the pages (a test checks that it links every page) |
| `barre-d-outils` | `finder-rs/src/app/bars.rs` (`toolbar`), the palette (`app/palette.rs`), `actions.rs` |
| `barre-laterale` | `app/bars.rs` (`sidebar`, `favorites_section`), `app/tags_ui.rs` (`tag_tree`) |
| `dock` | `dock.rs`, `app/tabs.rs`, `sidepanel.rs` |
| `vues-de-fichiers` | `crates/finder-files/src/files.rs`, `crates/finder-widgets/src/columns.rs`, `views.rs` |
| `barre-de-vue` | `crates/finder-widgets/src/view_bar.rs`, [view-bar-todo.md](view-bar-todo.md) |
| `filtres` | § 6.4 and § 10 of [vues-format.md](vues-format.md), the filters of `view_bar.rs` |
| `expressions` | § 3 and § 4 of [vues-format.md](vues-format.md) |
| `vues` | § 1, 2, 6, 7 and 10 of [vues-format.md](vues-format.md) |
| `notes` | `notes.rs`, `viewer.rs`, `crates/finder-notes/src/note_view.rs`, `embed.rs` |
| `pdf` | `viewer.rs` (`pdf_bar`, `pdf_body`), `crates/finder-pdf` |
| `panneau-de-droite` | `sidepanel.rs`, `app/preview.rs`, `tagsui.rs`, `metaui.rs`, `search.rs`, `indexsearch.rs`, `dock.rs` (`activity_pane`) |
| `terminal` | `terminals.rs`, `crates/finder-terminal` |
| `barre-du-bas` | `app/bars.rs` (`bottom_bar`, `path_bar`, `status_bar`), `app/appearance.rs` (`theme_control`) |

Each page says at its top which section it sums up: **a change of that section or of that code changes the page
too.** A new page is a file of `assets/help/` and a line of `PAGES`.

Links between the pages are `help:<page>#<chapitre>` (the chapter is the heading in lower case, accents left out, a
`-` between the words: *Les filtres épinglés* is `les-filtres-epingles`). The pane catches them, opens the page and
scrolls to the heading; `help:#chapitre` is a chapter of the page shown. A test of `help.rs` checks that every link
names a page and a heading that exist. `FinderApp::show_help(page, chapter)` opens the pane at a chapter from the code.

## To do

Nothing.

## Later

- **Links in the tooltips**: the tooltip of a button (the menus of the bar of a `.vues`, *Conditions avancées
  (expressions)*, the bar of the file views…) gets a link to the chapter of the help about it, which opens the pane at
  that chapter (`FinderApp::show_help`).
- **More pages**: the settings window, the appearance and the style sheets, the `.base` files of Obsidian, a page of all
  the shortcuts (the table can be built from `ACTIONS`).
- **A tooltip that disagrees**: *Précédent (⌘[)* / *Suivant (⌘])* in the toolbar, while the actions are ⌘← / ⌘→ (the
  page `barre-d-outils` says ⌘← / ⌘→).
- **A search in the help**: a field above the list that keeps the pages, and the headings, whose text contains it.
- **The page and the scroll kept** between two runs (today the pane opens on the first page).
