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

Pages de doc à mettre à jour ensuite : `assets/help/notes.md` (le paragraphe des inclusions) et
`assets/help/pdf.md`.
