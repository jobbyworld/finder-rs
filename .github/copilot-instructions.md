# finder-rs repository instructions

`finder-rs` is a file manager in pure Rust on egui (binary `finder`). Read `CLAUDE.md` first; the architecture is in
`docs/architecture.md`.

- Build and test: `cargo build --profile dist -p finder-rs`, `cargo test --workspace`. Keep
  `cargo check --workspace --all-targets` free of warnings, and check the feature combinations of `CLAUDE.md`
  (`--no-default-features`, `pdf`, `terminal`, `python`...) when a `#[cfg(feature = ...)]` changes.
- Tooling is `cargo xtask` (`bundle-macos`, `shellext`, `debug`); there is no Python and no maturin.
- The crates of `crates/` depend one way: style, widgets, files, shell; notes and store on top; text, pdf and terminal are
  leaves. A new module goes in the crate of its theme and does not import a crate above it.
- In `finder-rs/`, declare behavior as an `Action` in `actions.rs` (read by the pane, the context menu, the palette and
  the shortcuts). Methods of `FinderApp` are in `finder-rs/src/app/*.rs` by theme.
- The look comes from the style sheets of `assets/style_sheets`; a hard-coded value of the app is a deviation (see
  `docs/architecture.md`). Platform code is `#[cfg(target_os = ...)]` with a branch for macOS, Windows and the rest.
- The schema of `tags.db` is declared in `crates/finder-store/src/tagstore.rs` and documented in
  `docs/finder-database.md`; change both.
