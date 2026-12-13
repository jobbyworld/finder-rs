# Les notes : ce qui reste à faire

## Inclure un extrait de page PDF dans une note : fait (2026-12-12)

`![[doc.pdf#page=3&viewrect=72,100,300,200|400]]` ou `fitr=…` (`finder_pdf::pdf_excerpt`, dessiné par l’`EmbedHost` de `finder-rs/src/notes.rs` ;
l’aide est *Un extrait de PDF* dans `assets/help/notes.md`). egui-md n’a changé que d’une chose : `EmbedCtx::size`, la
largeur et la hauteur écrites dans le lien. Pas de nouvelle bibliothèque : craft-pdf avec `read` + `raster` est déjà la
version légère.

La zone se trace dans le visualiseur PDF (outil *Copier une zone*, ou ⌥ + glisser) : l’inclusion est copiée au
relâché, comme une capture d’écran (fait, 2026-12-13).

Reste :

- l’aperçu du panneau de droite et `note_view::note_body` (non utilisé par l’application) gardent un lien ;
- l’export de la note en PDF : l’extrait n’y est pas une image ;
- indexer le texte de la zone avec la note (facultatif).

## Un bouton pour copier un bloc de code : fait (2026-12-13)

Un bouton au survol d’un bloc de code, qui copie son contenu (dans les notes, l’aide et l’aperçu). Il se dessine dans
egui-md (`copy_button` de `live/mod.rs`, 6d78c3a) ; le `rev` est déplacé.
