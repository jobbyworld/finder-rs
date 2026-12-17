# La barre du bas

> Résume `finder-rs/src/app/bars.rs` (`bottom_bar`, `path_bar`, `status_bar`). À changer avec eux.

La bande en bas de la fenêtre (voir [les parties de la fenêtre](help:fenetre)) a deux parties.

## Le chemin

À gauche, le chemin du dossier affiché, ou du fichier ouvert ou sélectionné, comme un fil d’Ariane :

- un clic sur un dossier du chemin y va (la visionneuse se ferme) ;
- un clic sur le dernier élément (ou ⌘L, *Saisir un chemin*) permet de **taper un chemin** : Entrée sur un dossier y va, sur un fichier l’ouvre dans son dossier ; Échap annule ; `~` est le dossier personnel ;
- le clic droit sur un dossier offre *Ouvrir* et *Copier le chemin*.

## L’état

À droite du chemin :

- le nombre de **dossiers et de fichiers** du dossier, et combien sont **sélectionnés** ; quand un fichier est ouvert, son type et sa taille à la place ;
- ce qui est **copié ou coupé** et attend d’être collé (⌘C, ⌘X, ⌘V) ;
- les **copies en cours**, avec leur barre de progression ;
- un avertissement si le dossier ne peut pas être surveillé (ses changements ne se verraient pas tout seuls).

## Un terminal ou l’aide au premier plan

La barre suit l’onglet qui a le focus. Pour un **terminal**, le chemin est son dossier (un clic sur un dossier du chemin y fait un `cd`) et l’état dit son nom, sa commande et si elle tourne ou s’est terminée (avec son code). Pour l’**aide**, l’état donne la page lue ; quand tous les onglets sont fermés, *Aucun onglet ouvert*. Voir [le terminal](help:terminal#le-terminal-au-premier-plan).

## Le thème et les réglages

Cette barre n’a pas de bouton. Le thème (**Clair** ⌘7, **Sombre** ⌘8, **Thème du système** ⌘9) et les **Réglages…** (⌘,) sont dans le menu du bouton du thème, à droite de la [barre d’outils](help:barre-d-outils#a-droite). La fenêtre des réglages a une recherche sur tous les réglages, et la page *Apparence* (disposition des zones, feuille de style, fond).

La barre latérale a sa propre bande du bas : l’espace libre du disque. Voir [la barre latérale](help:barre-laterale).
