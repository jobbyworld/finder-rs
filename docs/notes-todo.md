# Les notes : ce qui reste à faire

## Inclure un extrait de page PDF dans une note (à faire)

Aujourd’hui, un PDF inclus dans une note (`![[doc.pdf]]`) n’est qu’un lien vers le fichier : on ne voit rien de la
page. Voir `Chunk::File { pdf: true }` dans `crates/finder-notes/src/embed.rs`.

On veut pouvoir inclure **une vue d’une page PDF**, c’est-à-dire une page **recadrée**. Exemples d’usage : la figure
d’un article, un tableau d’une facture, un paragraphe d’un contrat.

Pistes à trancher :

- **Syntaxe**, dans l’esprit d’Obsidian :
  - `![[doc.pdf#page=3]]` pour une page entière ;
  - une zone de la page en plus, par exemple `![[doc.pdf#page=3&rect=x,y,l,h]]`, en fractions de la page (0 à 1) pour
    ne pas dépendre de la résolution ;
  - `|400` pour la largeur, comme pour une image.
- **Rendu** :
  - la page est dessinée par `crates/finder-pdf`, comme dans le visualiseur, puis découpée à la zone ;
  - le rendu est mis en cache par fichier, page, zone et largeur ;
  - un PDF modifié sur le disque se voit après un instant, comme une note incluse.
- **Choisir la zone** :
  - dans le visualiseur PDF, tracer un rectangle sur la page, puis une action *Copier comme inclusion* qui met
    `![[doc.pdf#page=3&rect=…]]` dans le presse-papiers ;
  - sinon, éditer les nombres à la main.
- **Clic** : un clic sur l’extrait ouvre le PDF à cette page, et si possible sur la zone.
- **Cas limites** :
  - une page qui n’existe pas, un PDF manquant ou chiffré : le dire dans le cadre, comme une note incluse qui manque ;
  - l’export de la note en PDF garde l’extrait comme une image.
- **Recherche** : le texte de la zone pourrait être indexé avec la note. C’est facultatif.

**Arbitrage (2026-12-12) : ni egui-md à changer, ni nouvelle bibliothèque.**

- Mode Édition : egui-md passe déjà toute inclusion d'une extension inconnue à l'hôte (`EmbedHost::handles`,
  `EmbedCtx { section, path, width, height }`, voir `embed()` dans `egui-md/src/live/widgets.rs`). Il suffit d'un
  hôte qui répond `pdf`, à côté de `VuesEmbeds` (`finder-rs/src/notes.rs`). `section` reçoit `page=3&rect=…` tel quel.
- Mode lecture (`note_view::note_body`) : une variante `Chunk::PdfView` dessinée par un rappel de l'application,
  comme `NoteBodyOptions::vues_renderer`. `finder-notes` ne dépend pas de `finder-pdf`.
- Le rendu est celui de `finder-pdf` (`craft_pdf::raster`, déjà dans le workspace avec `read` + `raster`). craft-pdf
  est découpé en fonctionnalités : c'est déjà la bibliothèque « légère ». Une `pdf-craft-lib` ne se justifierait que si
  egui-md devait dessiner des PDF hors du Finder ; même alors, une fonctionnalité `pdf` d'egui-md sur craft-pdf suffirait.
- Seule limite : `EmbedCtx::height` ne garde qu'un nombre (`|800x400` donne 400, la largeur est perdue). Convention :
  `|400` est la hauteur, la largeur suit le rapport de la zone. Si on veut la largeur, ajouter un champ `size` à
  `EmbedCtx` (petit changement d'egui-md, puis déplacer le `rev`).

Pages de doc à mettre à jour ensuite : `assets/help/notes.md` (le paragraphe des inclusions) et
`assets/help/pdf.md`.
