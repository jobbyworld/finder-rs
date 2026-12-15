# CLAUDE.md — finder-rs

A file manager in pure Rust on egui (binary `finder`). The repository was a Python framework (`pyegui`); the
framework now lives in `../pyegui` (`jobbyworld/pyegui`) and this repository is only the application and its
libraries. There is no Python here (the Python prompt of the dock only starts a Python of the system).
README: [README.md](README.md). Architecture: [docs/architecture.md](docs/architecture.md).

## Build and run

```bash
cargo run --release -p finder-rs -- [folder]
cargo build --profile dist -p finder-rs          # target/dist/finder (fat LTO, one codegen unit; slow)
cargo test --workspace                           # the tests of every crate
cargo xtask bundle-macos                         # builds target/dist, then dist/Finder.app and dist/Finder.dmg
cargo xtask bundle-macos --link --profile fast   # dist/Finder.app links to target/fast/finder (thin LTO; this Mac only, no dmg)
cargo xtask install-linux [--profile fast] [--uninstall]   # Linux: ~/.local/bin, icon, Finder.desktop (taskbar pinning)
cargo xtask shellext install | uninstall | status   # Windows 11 short context menu
cargo xtask debug [folder] [--profile fast]      # target/dist/finder --debug (or target/fast)
cargo xtask shots [--only a,b] [--compare DIR]    # the captures of xtask/shots.txt in target/shots (isolated homes)
cargo run -p finder-ctl -- help                  # tags, properties, index from a terminal; `finder-ctl mcp`: MCP server
```

Debug mode: `--debug`, `--log FILE` or `FINDER_DEBUG=1` log the events (files added, updated or removed in the SQL base,
PDF metadata read, mermaid diagrams drawn) to the terminal and to `~/.local/share/finder-rs/debug.log`. The sink is
`crates/finder-style/src/debuglog.rs` (`dlog!`). `FINDER_TAGS=path` changes the database, `FINDER_OPEN=file` opens a
file at the start (for checks of the look), `FINDER_SHEETS=dir` adds style sheets, `FINDER_DROP_LOG` logs the drops.

**Cargo features** (all in `default`): `pdf`, `mermaid`, `terminal`, `python` (needs `terminal`), `wgpu`, `http-images`, `heic` (HEIC pictures, pure Rust).
A feature changes what is compiled in every crate that has it, so check the combinations:

```bash
cargo check -p finder-rs --all-targets --no-default-features
cargo check -p finder-rs --all-targets --no-default-features --features pdf,mermaid
cargo check -p finder-rs --all-targets --no-default-features --features terminal   # and python
```

`notes` and `files` are not features: tags, properties, `.vues` and the file views run through the whole application.
Sizes (stripped, 2026-12): 33.3 MiB with every feature (`dist`), 18.6 MiB with
`--no-default-features` (`--profile small` is smaller still); `cargo bloat --profile dist -p finder-rs --crates` (with `CARGO_PROFILE_DIST_STRIP=false`).
No `panic = "abort"`: egui-md catches the panic of a diagram that mermaid-svg cannot draw.

## The crates

`crates/finder-style` ← `finder-widgets` ← `finder-files` ← `finder-shell`; `finder-notes` on style, widgets, files and
text; `finder-store` on style, dates and notes (SQLite: tags, index, the query of the Index pane, the links of notes, the rows of a `.vues`, the guarded write of a file; nothing is drawn); `finder-dates` (dates in French, no egui); `finder-text`, `finder-pdf`, `finder-terminal` are leaves. `finder-ctl` is the
executable of the command line and of the MCP server (on store only; its operations are `finder_store::ops` and `indexops`, see
[docs/finder-ctl.md](docs/finder-ctl.md)): a change of a tag or a value made there must go through the methods of `TagStore`.
**A new module goes in the crate of its theme and must not import a crate above it.** `finder-rs/` depends on all of them.
The root `Cargo.toml` is a virtual workspace (profiles `dist` and `small`, the `craft-pdf` git dependency and its
`[patch.crates-io]`, and `vendor/egui_ltreeview`). The markdown is drawn by `egui-md` (git dependency of
`jobbyworld/egui-md`, pinned by `rev`): to change it, change that repository, then move the `rev` in
`finder-rs/Cargo.toml` and `crates/finder-text/Cargo.toml` together.

## The application (`finder-rs/src`)

One registry of actions (`actions.rs`) is read by the pane, the context menu, the palette and the shortcuts: a new
behavior is an `Action`. `app/mod.rs` holds the state, the methods of `FinderApp` are in `app/*.rs` by theme (a private
method used from another module is `pub(crate)`). Platform code is `#[cfg(target_os = ...)]` with a branch for macOS,
Windows and the rest; say which platforms you could not run.

Things that bite:

- The drawing is immediate: nothing is kept in a widget tree. State objects (`Dock` tree, file views, `Terminal`, the
  tag trees) live in `FinderApp` and are fed every frame.
- Panels are drawn before the other widgets; the window is laid out by `finder_shell::shell::show`.
- `path_bar`: the breadcrumb takes exactly the width it is given; do not add room for a button that no longer exists.
  A row that learns its widths from what fits goes back and forth at every frame at one window width.
- On macOS the window buttons are drawn over the content (`fullsize_content`): leave about 26 points free at the top of
  the first panel.
- The notes: the body is drawn by `note_view::note_body` (embeds read only), edited through the guarded queue of
  `notes.rs` (`NoteEditor`: one pending body bound to the path, debounce, double read, nothing written if the text is
  empty or the front matter is not closed, atomic write, written only if the disk body is the one the typing started
  from, else a conflict choice; when the note is left the typing goes to `<nom> (saisie non enregistrée HHMMSS).md`).
  Links ask the SQLite database (`notelinks::with_index`), never walk the disk; a missing link asks before creating.
- The modes of a note are Édition (WYSIWYG, shown rendered until the caret goes in) and Source; a `.vues` has Vue and
  Source (a segmented control of icons in the topbar): the click only asks (`Viewer::requested`), the viewer applies
  it at the start of its frame, with the guarded write.
- A `.vues` in the viewer (`vuesbody.rs`): the query is compiled by `finder_notes::vues_query` and run on its own read
  connection, read again when the file, the view or the database changes (`data_version` included); cells go to the
  meta store, tag moves to the tag store, the configuration to the file by `basewrite::write_guarded`.
- History (`model.rs`): a stop is folder + file in the viewer + its mode and scroll; a note gone leaves its stop on the folder.

## The look comes from the style sheets

The application draws with the widgets, styles and tokens of the crates and takes its look from `assets/style_sheets`
(`shell.*`, `layout.<region>.*`, `tabs.*`, and the `"app"` section for what is not a token). **A value drawn by hand or
hard-coded in `finder-rs/` is a deviation**: put it in the sheet, or add a token or an option to a crate. The accepted
deviations are listed in [docs/architecture.md](docs/architecture.md). The dock reads `layout.dock.margin`, `gap`,
`inner_margin` and `rounding` (`dock.rs`, `apply_dock_defaults`). The Appearance panel edits the `Look` of each theme
and saves it to a sheet (`save_to_sheet`).

## The database

`tags.db` (SQLite): tags, items, files, `pdf_info`, favorites, meta properties; see
[docs/finder-database.md](docs/finder-database.md). The schema is declared in
`crates/finder-store/src/tagstore.rs`: a change means `SCHEMA`, `INDEX_COLUMNS` and an `ALTER TABLE` for the bases that
exist, and an update of that page. [docs/vues-format.md](docs/vues-format.md) specifies the `.vues` files,
[docs/stores/](docs/stores/README.md) a not implemented interface for other stores.

## Rules for a change

- Keep `cargo check --workspace --all-targets` free of warnings and `cargo test --workspace` green, and check the
  feature combinations above when a `#[cfg(feature = ...)]` moves.
- A new user-visible change is a line of `CHANGELOG.md`.
- Resources (icons, fonts, sheets) go in `assets/` and are read with `include_bytes!` / `include_str!` (the paths are
  relative to the file: `finder-rs/src/app/` is `../../../assets`).
- Never `pkill` a pattern that can match the system Finder; to relaunch the bundle, quit `Finder.app` by its bundle id
  `org.finder-rs.Finder`.
