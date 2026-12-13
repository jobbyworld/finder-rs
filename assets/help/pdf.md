# La visionneuse de PDF

> Résume `pdf_bar` et `pdf_body` de `finder-rs/src/viewer.rs` et `crates/finder-pdf`. À changer avec eux.

Un PDF ouvert (Entrée, double clic) se lit dans la visionneuse, à la place de la liste du dossier. Échap ou le bouton **Revenir au dossier** (↑) de la barre d’outils reviennent au dossier. Le fichier est relu s’il change sur le disque, à la même page.

## La barre du PDF

De gauche à droite :

| Bouton | Ce qu’il fait |
|---|---|
| **Miniatures** / **Pages** | la grille des pages (un clic sur une miniature y va), avec un curseur *Taille* ; ou retour aux pages |
| **Signets** | le plan du PDF dans une colonne à gauche, le signet de la page affichée en surbrillance ; un clic y va |
| ‹ *n / total* › | la page précédente, la page affichée, la page suivante |
| − *zoom* + | réduire, le zoom en pour cent, agrandir |
| **Ajuster à la largeur**, **Ajuster à la page** | le zoom qui remplit la largeur, ou qui montre la page entière |
| **Pivoter de 90°** | tourne les pages |
| **Sélectionner du texte** / **Copier une zone** / **Déplacer la page** | l’outil de la souris : choisir du texte, [copier une zone](help:pdf#copier-une-zone) comme inclusion, ou tirer la page |
| **Défilement continu** | les pages l’une sous l’autre, ou une à la fois |
| **Pages sombres** | les pages en couleurs inversées, pour le thème sombre |
| *Rechercher dans le PDF* | cherche le texte ; *n / total* des résultats, ˄ ˅ (ou Entrée, ⇧ + Entrée) passent de l’un à l’autre |
| **Copier la sélection** | copie le texte choisi (il apparaît quand du texte est sélectionné) |

Quand le réglage *Sommaire flottant des notes* est mis, une icône en haut à gauche (un trait par signet) donne aussi les signets au survol, jusqu’au niveau 3.

## Copier une zone

Comme une capture d’écran : un clic sur l’outil **Copier une zone**, un rectangle tracé sur une page, et au relâché l’[extrait](help:notes#un-extrait-de-pdf) de cette zone est copié (`![[doc.pdf#page=3&viewrect=…]]`, à coller dans une note) ; une ligne en bas des pages le dit, et la souris revient à la sélection du texte. ⌥ + glisser avec l’outil de sélection fait de même. La zone reste dessinée, avec sa taille en points, jusqu’au prochain clic ou à Échap.

L’action **Copier comme inclusion** de la palette copie la dernière zone, ou la page affichée s’il n’y en a pas (`![[doc.pdf#page=3]]`).

## Un PDF protégé

Un PDF qui demande un mot de passe montre un champ *Mot de passe* dans la barre : Entrée ou *Ouvrir* le déverrouille. Le mot de passe n’est pas gardé.

## Ailleurs

- la section *Aperçu* du [panneau de droite](help:panneau-de-droite#apercu) montre la première page du PDF sélectionné ;
- la vue en icônes montre des miniatures des PDF ;
- les données d’un PDF (pages, titre, auteur, droits) sont lues par l’indexation et se cherchent dans l’onglet [Index](help:panneau-de-droite#index) du dock et sont des champs `pdf.*` des [fichiers .vues](help:vues) ;
- dans une note, `![[doc.pdf#page=3&viewrect=72,100,300,200|400]]` montre un extrait d’une page : voir [un extrait de PDF](help:notes#un-extrait-de-pdf).

La visionneuse de PDF n’existe que si l’application est construite avec le PDF.
