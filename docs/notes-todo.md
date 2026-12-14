# Les notes : ce qui reste à faire

## Les actions des notes : idée (2026-12-13)

Les cases à cocher des notes (`- [ ]`, `- [x]`) sont des actions. egui-md pourrait les rassembler dans un bloc
`[todo]` / `[done]` en haut d’une note, avec une syntaxe plus riche à la Obsidian (états, échéance, priorité,
récurrence : voir `docs/PLAN.md` d’egui-md). **Côté egui-md, c’est fait (2026-12-14, a06b3b0)** : états, métadonnées de
l’extension *Tasks* et champs *Dataview*, `✅ date` au cochage et récurrence (activés dans les deux éditeurs de notes),
blocs `[todo]` / `[done]` / `[mention]`, mentions `@nom` / `@[nom : action]`, et `MarkdownEditor::tasks()` /
`mentions()` qui donnent à finder-rs de quoi indexer. Pour finder-rs, trois questions restent.

**Indexer les actions.** Une table `tasks` dans la base : fichier, ligne (ou ancre), texte, état, échéance, priorité,
tags. Lue avec la note, comme son front matter, et mise à jour quand le fichier change.

**Mémoriser quand une action est cochée ou décochée, et par qui.** finder-rs voit déjà les fichiers changer : comparer
les actions d’avant et d’après (rapprochées par leur texte) et écrire l’événement (date, nouvel état). « Qui » : le
compte de la session, utile pour un dossier partagé (iCloud, réseau). Sans base, un `✅ 2026-12-13` écrit dans le texte
au cochage (comme Obsidian) garde déjà la date.

**Les exploiter.**

- Une source « actions » pour les [vues](vues-format.md) : colonnes note, action, état, échéance ; filtres « à faire »,
  « en retard », « cette semaine » ; regroupées par dossier ou par projet.
- Un compteur sur les dossiers : `3/10` ou une barre de progression, additionné dans les dossiers parents.
- Le panneau de droite d’une note : ses actions, cochables.
- La palette et la recherche ; des outils MCP (lister, cocher) pour Claude.

Questions ouvertes : l’identité d’une action dont le texte change ; les actions des notes incluses (`![[…]]`) ; le coût
sur un grand coffre ; lire la syntaxe de l’extension *Tasks* d’Obsidian pour les coffres existants.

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
