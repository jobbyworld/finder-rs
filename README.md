# finder-rs

A file manager in pure Rust, built on [egui](https://github.com/emilk/egui): one executable, nothing to install.

- **Views of a folder**: list, icons and tree, tabs, history, favorites, drag and drop with the system.
- **Tags and properties** kept in a SQLite file (`tags.db`, see [docs/finder-database.md](docs/finder-database.md)): a tree
  of colored tags, typed meta properties, a searchable index of the files and of the metadata of the PDF files.
- **`finder-ctl`**: the tags and properties from a terminal, and an MCP server so that Claude can read and change them
  ([docs/finder-ctl.md](docs/finder-ctl.md)).
- **Notes**: a markdown note with its YAML properties, links `[[...]]` and embeds `![[...]]` like Obsidian, three modes
  (Vue, Édition, Source), mermaid diagrams.
- **`.vues` files**: views of the database as a table, a calendar or a kanban, embedded in notes
  ([docs/vues-format.md](docs/vues-format.md)).
- **PDF viewer** (search, selection, links), image and code viewers, **terminals** in tabs of the
  dock (*Réglages › Terminal*: a shell, a Python prompt or any program, its arguments, its folder and its place).
- **Look**: light and dark themes, native glass and blur, style sheets (`assets/style_sheets`), a settings window
  (Cmd+,) with a search over every setting and three dispositions of the window (unified, split, disjoint).

## The parts of the window

![The parts of the window: Barre d'outils, Barre latérale, Vue centrale, Barre de vue, Onglets d'outils, Tiroir du bas, Panneau de droite, Barre du bas](assets/help/fenetre.svg)

Each part has one name, used in the help and in the docs (the names are French, as the interface is):

| Name | What it is |
|---|---|
| *Barre d'outils* | the band at the top: navigation, name of the folder, views, search, the button of the *Panneau de droite*, the theme |
| *Barre latérale* | the column at the left: Favoris, Emplacements, Étiquettes |
| *Vue centrale* | the folder (tree, list, icons) or the file open in its place, in tabs |
| *Barre de vue* | the buttons *Lignes*, *Champs*, *Filtre*, *Tri*, *Couleur* above the files of the *Vue centrale* |
| *Tiroir du bas* | the tabs below the *Vue centrale*: terminals, Base SQL, Aide |
| *Onglets d'outils* | Récents, Recherche, Index, Activités, opened at the right of the *Vue centrale* |
| *Dock* | the *Vue centrale*, the *Onglets d'outils* and the *Tiroir du bas* together: its tabs can be dragged and split |
| *Panneau de droite* | the column at the right, on the selection: Aperçu, Actions, Étiquettes, Propriétés |
| *Barre du bas* | the band at the bottom: the path, the count |

The page *Les parties de la fenêtre* of the help (F1) says the same; the diagram is `assets/help/fenetre.svg`.

## Build and run

```bash
cargo run --release -p finder-rs -- [folder]       # run
cargo build --profile dist -p finder-rs            # the executable of the release: target/dist/finder
cargo xtask bundle-macos                           # macOS: builds target/dist, then dist/Finder.app and dist/Finder.dmg
cargo xtask bundle-macos --link --profile fast     # macOS: dist/Finder.app links to target/fast/finder (a rebuild updates it)
cargo xtask install-linux --profile fast            # Linux: ~/.local/bin, the icon and Finder.desktop (menu, taskbar pinning)
cargo xtask shellext install                       # Windows 11: "Ouvrir avec Finder" in the short context menu
cargo xtask debug [folder]                         # the app with --debug (events logged to the terminal and a file)
cargo run -p finder-ctl -- help                    # tags and properties from a terminal; `finder-ctl mcp` for Claude
cargo test --workspace
```

`--debug` (or `FINDER_DEBUG=1`, `--log FILE`) logs the events of the app (files added, updated or removed in the SQL base,
PDF metadata read, mermaid diagrams drawn) to the terminal and to `~/.local/share/finder-rs/debug.log`.
`FINDER_TAGS=/path/tags.db` changes the database. For the checks of the look: `FINDER_OPEN=file`,
`FINDER_APPEARANCE=1` (opens the settings window), `FINDER_DISPOSITION=unified|split|disjoint`, `FINDER_WINDOW2=1`.

## Cargo features

All are in `default`; a smaller build drops what it does not need.

| Feature | What it adds |
|---|---|
| `pdf` | the PDF reader and viewer, the metadata of the PDF files, markdown to PDF (about 7 MiB) |
| `mermaid` | the ```` ```mermaid ```` diagrams of the notes (about 3 MiB) |
| `terminal` | the Shell pane of the dock (`alacritty_terminal`) |
| `python` | the *Python* terminal among the first profiles (needs `terminal`; the newest Python of the system, found when the profiles are made) |
| `wgpu` | the GPU renderer (without it the window uses OpenGL) |
| `http-images` | images shown from an http(s) url |
| `heic` | the HEIC / HEIF pictures (pure Rust decoder) |

```bash
cargo build --profile dist -p finder-rs --no-default-features        # no PDF, no mermaid, no terminal, no wgpu, no http
cargo build --profile dist -p finder-rs --no-default-features --features pdf
```

`--profile small` is `dist` optimized for size. Measured (stripped): 33.3 MiB with every feature (`dist`),
18.6 MiB with `--no-default-features`.

## Shortcuts

Cmd+Left and Cmd+Right back and forward, Cmd+Up parent, Cmd+Down or Enter open, Backspace parent (or closes the file
open in the viewer), Cmd+A, Cmd+C / X / V, Cmd+D duplicate, Cmd+Backspace trash, F2 rename, Cmd+Shift+N new folder,
Cmd+N new window, Cmd+1 / 2 / 3 tree, list, icons, Cmd+7 / 8 / 9 light, dark, system theme, Cmd+Shift+. hidden files,
Cmd+B *Barre latérale*, Cmd+J *Panneau de droite* (*Volets*), Cmd+T Shell tab, Cmd+L type a path, Cmd+, settings (Ctrl on Windows and Linux).
Every action is also in the palette.

## Layout of the repository

See [docs/architecture.md](docs/architecture.md). In short: `finder-rs/` is the application, `crates/finder-*` its
libraries, `xtask/` the tooling, `shellext/` the Windows context menu, `assets/` the icons, fonts, sheets and examples.

## History

This repository began as a personal fork of [GachiLord/pyegui](https://github.com/GachiLord/pyegui), Python bindings for
egui. The framework is now developed in [jobbyworld/pyegui](https://github.com/jobbyworld/pyegui); this repository
keeps only the Finder. See [CHANGELOG.md](CHANGELOG.md).

License: MIT, see [LICENSE](LICENSE).
