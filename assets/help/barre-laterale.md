# La barre latérale

> Résume `finder-rs/src/app/bars.rs` (`sidebar`, `favorites_section`) et `tag_tree` de
> `finder-rs/src/app/tags_ui.rs`. À changer avec eux.

La colonne de gauche, sur toute la hauteur de la fenêtre (voir [les parties de la fenêtre](help:fenetre)) : les **Favoris**, les **Emplacements** et les **Étiquettes**. ⌘B (ou son bouton, en haut) la montre ou la masque ; son bord droit se tire pour l’élargir. Sa bande du haut porte ce bouton, sous les boutons de la fenêtre. Un clic sur le titre d’une section la replie ; l’état est gardé entre deux lancements.

## Favoris

Des dossiers et des fichiers, gardés dans la base du Finder :

- un clic ouvre le favori ;
- un **glisser** change l’ordre (une ligne montre où il ira) ;
- un dossier ou un fichier **déposé** sur la section devient un favori, à la place sous le pointeur ; l’action *Ajouter aux favoris* ajoute aussi la sélection ;
- le **clic droit** offre *Ouvrir dans une nouvelle fenêtre*, *Ouvrir dans un nouvel onglet* et *Retirer des favoris*.

Un favori dont le fichier n’existe plus n’est pas montré.

## Emplacements

Les disques : la racine `/` sur macOS et Linux, les lecteurs `C:`, `D:`… sous Windows. En bas de la barre, l’espace libre du disque du dossier affiché.

## Étiquettes

L’arbre des étiquettes, chacune dans sa couleur :

- un **clic** montre les éléments qui portent l’étiquette ;
- la flèche replie ce qui est dessous ;
- un **glisser** déplace l’étiquette sous une autre, ou avant ou après elle ;
- la corbeille, à droite, supprime l’étiquette au second clic.

Pour mettre une étiquette sur des fichiers : la section *Étiquettes* du [panneau de droite](help:panneau-de-droite#etiquettes), ou la page *Étiquettes* de la [palette](help:barre-d-outils#la-palette-des-actions).
