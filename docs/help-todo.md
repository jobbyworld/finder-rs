# Help in the application: what is left

Nothing is done yet: the application has no help. The spec of the `.vues` ([vues-format.md](vues-format.md)) is written
for developers (English, SQL, crates) and is not the help.

## To do

- **Write the documentation**: short pages for the users, in French, in `assets/help/*.md` (first: the filters and the
  quick filters, the expressions of the advanced conditions, the `.vues`, the bar of the file views). Each page says
  which section of the spec it sums up, so that both are changed together.
- **Put it in the executable**: a table of the pages read with `include_str!` (`finder-rs/src/help.rs`: key, title,
  text); no file next to the bundle, the help works offline.
- **Action *Afficher l'aide***: an `Action` of `actions.rs` (palette, shortcut) that opens the documentation in a pane
  of the dock: the list of the pages, the page drawn by `egui-md` (read only, as the body of a note). Links between the
  pages use an internal scheme (`help:<page>#<chapitre>`) that the pane catches.

## Later

- **Links in the tooltips**: the tooltip of a button (the menus of the bar of a `.vues`, *Conditions avancées
  (expressions)*, the bar of the file views…) gets a link to the chapter of the help about it, which opens the pane at
  that chapter.
