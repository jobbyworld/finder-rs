# pyegui repository instructions (the repository is `jobbyworld/finder-rs`; `pyegui` is the framework and the Python module)

## Build and run

- Use Python 3.11+ and a repository-local virtual environment:
  `python3 -m venv .venv && .venv/bin/pip install maturin`
- Build the PyO3 extension into the venv with `.venv/bin/maturin develop`
  (use `--release` for a release-like build). `make develop` and
  `make develop-release` are the Makefile equivalents.
- Run Python examples through the venv, for example
  `.venv/bin/python examples/finder.py` or
  `.venv/bin/python examples/widget_gallery.py`.
- Run the pure Rust Finder with
  `cargo run --release -p finder-rs -- [folder]`.
- Build the release Finder executable with
  `cargo build --profile dist -p finder-rs`.
- Build documentation locally with `make doc`; the Sphinx output is
  `docs/_build/`.
- macOS packaging: `python3 scripts/bundle_finder_macos.py`
  (or `--no-dmg` for an app bundle without rebuilding the DMG).

## Tests and checks

- The Rust unit suite is in `pyegui-core`; run it with
  `cargo test --workspace`.
- Run one Rust test by name substring, for example
  `cargo test --workspace defaults_are_the_ones_of_finder_rs_and_a_token_wins`
  or `cargo test -p finder-rs the_selection_goes_to_the_next_item_after_a_delete`.
- Run all tests in a package with `cargo test -p finder-rs`; use
  `cargo test --workspace` only when checking the whole workspace.
- The repository review baseline is
  `cargo check --workspace`, then
  `cargo test --workspace`, then
  `python3 -m py_compile examples/finder.py`.
- Generated framework docs require the built extension:
  `.venv/bin/maturin develop --release && .venv/bin/python scripts/gen_framework_docs.py`.
  Do not edit `docs/framework/*.md` by hand.

## Architecture

- This is a Cargo workspace with three packages:
  - `src/` is the `pyegui` PyO3 extension: global UI state, kwargs, Python
    classes/functions, and callback adapters.
  - `core/` is `pyegui-core`, the Python-independent egui implementation shared
    by the extension and `finder-rs/`.
  - `finder-rs/` is the pure-Rust Finder application. It uses `pyegui-core`
    directly and shares the `tags.db` schema and some behavior with
    `examples/finder.py`.
- Prefer the split: put reusable Rust behavior in `core/`, keep Python callbacks
  and kwargs in `src/`, and keep application state/workflows in
  `examples/` or `finder-rs/`.
- The public Python API is exposed from `#[pyfunction]` and `#[pyclass]`
  implementations in `src/`. There is no Python source implementation of the
  extension.
- `examples/finder.py` is the behavior and appearance reference for the Rust
  Finder. `finder-rs/` should keep feature, French label, shortcut, layout, and
  style parity unless the gap is recorded.

## Code conventions

- Follow the immediate-mode egui model: redraw UI every frame; do not add
  callback trees. State belongs outside `update_func` in holders such as
  `Str`, `Int`, `Bool`, or in state objects such as `Dock`, `TreeView`,
  `Terminal`, `FileListView`, `FileIconView`, `FileTreeView`, and `FileWatcher`.
- Call side/top/left/bottom panels before any other widget in an update function.
  Widget calls must remain on the GUI thread; off-thread work should update a
  holder or a plain value read on the GUI thread.
- Nested Python UIs are child scopes created through
  `horizontal(...)`, `group(...)`, `frame(...)`, `scope(...)`,
  `collapsing(...)`, and similar functions.
- For a Rust or Python public widget, preserve the wrapper/core split:
  `core/` defines options and drawing behavior, `src/` reads kwargs with
  `kwarg::<T>(kwargs, "name")?`, converts Python callbacks to Rust closures,
  and gets the active UI with `current_ui(&UI)?`.
- A new public PyO3 function needs a docstring with `Args:`/`Keyword args:` and
  an `Example::` block, a registration in the file's `register(...)` function,
  a theme entry in `scripts/gen_framework_docs.py`, generated docs, and a
  `CHANGELOG.md` entry.
- A new or changed framework widget/style belongs in `core/` and `src/`, not in
  either application. If an app requests a missing core capability, add a
  request in `docs/requests/` using `docs/requests/TEMPLATE.md`; do not expand
  `core/` or `src/` from an app agent.
- In `finder-rs/`, declare actions in the central registry used by the pane,
  context menu, and shortcuts. Use `#[cfg(...)]` for macOS, Windows, and other
  platform branches.
- In `finder.py`, put hard-coded app-only appearance values in `APP_STYLE`
  rather than scattering them through widget code. Style sheets under
  `assets/style_sheets/` feed framework tokens and app-specific values.
- When working in separate worktrees or agents, give each worktree its own
  `target/` and `.venv`; a shared maturin build can overwrite another
  worktree's extension.

## Repository ownership

- `core/` and `src/` own framework behavior and generated API docs.
- `examples/` owns Python applications and prototypes.
- `finder-rs/` owns the Rust Finder and macOS bundle script.
- Do not edit files outside the current area unless the request explicitly
  changes the shared framework contract.
