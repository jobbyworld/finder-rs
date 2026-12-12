# Les notes : ce qui reste à faire

## Inclure un extrait de page PDF dans une note : fait (2026-12-12)

`![[doc.pdf#page=3&viewrect=72,100,300,200|400]]` ou `fitr=…` (`finder_pdf::pdf_excerpt`, dessiné par l’`EmbedHost` de `finder-rs/src/notes.rs` ;
l’aide est *Un extrait de PDF* dans `assets/help/notes.md`). egui-md n’a changé que d’une chose : `EmbedCtx::size`, la
largeur et la hauteur écrites dans le lien. Pas de nouvelle bibliothèque : craft-pdf avec `read` + `raster` est déjà la
version légère.

Reste :

- tracer la zone dans le visualiseur PDF, puis *Copier comme inclusion* (aujourd’hui les nombres se tapent) ;
- l’aperçu du panneau de droite et `note_view::note_body` (non utilisé par l’application) gardent un lien ;
- l’export de la note en PDF : l’extrait n’y est pas une image ;
- indexer le texte de la zone avec la note (facultatif).
