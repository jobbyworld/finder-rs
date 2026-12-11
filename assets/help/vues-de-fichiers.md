# Les vues de fichiers

> Résume `crates/finder-files/src/files.rs` (`FolderView`, `keyboard`), `crates/finder-widgets/src/columns.rs` (l’en-tête
> des colonnes) et `finder-rs/src/views.rs`. À changer avec eux.

Un dossier se montre de trois façons, choisies dans la [barre d’outils](help:barre-d-outils#a-droite) : **Arbre**
(⌘1), **Liste** (⌘2) et **Icônes** (⌘3).

## La sélection

- un clic choisit un élément ; ⇧ + clic étend la sélection, ⌘ + clic ajoute ou retire ; ⌘A sélectionne tout ;
- les flèches déplacent la sélection (↓ sans sélection prend le premier, ↑ le dernier), avec ⇧ elles l’étendent ;
  Début, Fin, Page préc. et Page suiv. aussi ;
- **taper le début d’un nom** sélectionne le premier élément qui commence ainsi ;
- **Entrée** ou un double clic ouvre : un dossier s’affiche, un fichier lisible s’ouvre dans la visionneuse (une note,
  un PDF, une image, du texte ou du code, un `.vues`), les autres dans leur application ;
- **Retour arrière** remonte au dossier parent, **Échap** vide la sélection et la recherche ;
- **Suppr** met la sélection à la corbeille (après confirmation), ⇧ + Suppr la supprime définitivement ;
- F2 renomme, ⌘D duplique, ⌘C / ⌘X / ⌘V copient, coupent et collent ;
- les éléments se **glissent** vers un autre dossier, une autre application ou les favoris ;
- le **clic droit** ouvre la [palette des actions](help:barre-d-outils#la-palette-des-actions).

*Fichiers cachés* (⌘⇧.) montre ou cache les fichiers qui commencent par un point.

## La liste

Une ligne par élément et des colonnes : le nom, la date de modification, la taille, le type, les étiquettes, la
dernière ouverture et les propriétés.

- un clic sur le titre d’une colonne **trie** par elle (un second clic inverse) ;
- l’**entonnoir** d’une colonne la filtre ;
- le bord d’un titre se tire pour la largeur, un titre se glisse pour l’ordre ;
- le **clic droit sur l’en-tête** ouvre le réglage des colonnes : une recherche, les colonnes par sections, un œil pour
  les montrer, une épingle pour les fixer à gauche ou à droite, une poignée pour l’ordre.

Les groupes (par type, par date, par une propriété à choix), le tri sur plusieurs colonnes, les filtres et les couleurs
sont dans [la barre de vue](help:barre-de-vue).

## L’arbre

La liste, avec les dossiers qui se déplient sur place (la flèche, ou → et ←). Il a les colonnes, le tri, les filtres et
les couleurs de la liste, mais pas de groupes.

## Les icônes

Une tuile par élément, avec la miniature des images, des SVG et des PDF quand le réglage *Miniatures* est mis. Les
Réglages (⌘,) donnent la taille (*Icônes de la vue en icônes*) et, dans le groupe *Vue en icônes*, *Filtrer par type* et *Grouper par* (type ou date
de modification). La [barre de vue](help:barre-de-vue#la-vue-en-icones) filtre, trie et colore les icônes par les
colonnes de la liste.
