# La barre du bas

> Résume `finder-rs/src/app/bars.rs` (`bottom_bar`, `path_bar`, `status_bar`) et `theme_control` de
> `finder-rs/src/app/appearance.rs`. À changer avec eux.

La bande en bas de la fenêtre a trois parties.

## Le chemin

À gauche, le chemin du dossier affiché, ou du fichier ouvert ou sélectionné, comme un fil d’Ariane :

- un clic sur un dossier du chemin y va (la visionneuse se ferme) ;
- un clic sur le dernier élément (ou ⌘L, *Saisir un chemin*) permet de **taper un chemin** : Entrée sur un dossier y
  va, sur un fichier l’ouvre dans son dossier ; Échap annule ; `~` est le dossier personnel ;
- le clic droit sur un dossier offre *Ouvrir* et *Copier le chemin*.

## L’état

À droite du chemin :

- le nombre de **dossiers et de fichiers** du dossier, et combien sont **sélectionnés** ;
- ce qui est **copié ou coupé** et attend d’être collé (⌘C, ⌘X, ⌘V) ;
- les **copies en cours**, avec leur barre de progression ;
- un avertissement si le dossier ne peut pas être surveillé (ses changements ne se verraient pas tout seuls).

## Le thème et les réglages

Tout à droite, quatre boutons : **Clair** (⌘7), **Sombre** (⌘8), **Thème du système** (⌘9), et la roue dentée des
**Réglages…** (⌘,) : la fenêtre des réglages, avec une recherche sur tous les réglages, et la page *Apparence*
(disposition des zones, feuille de style, fond).

La barre latérale a aussi sa propre bande du bas : l’espace libre du disque. Voir
[la barre latérale](help:barre-laterale).
