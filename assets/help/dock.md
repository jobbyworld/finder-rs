# La vue centrale et le dock

> Résume `finder-rs/src/dock.rs`, `finder-rs/src/app/tabs.rs` et `finder-rs/src/sidepanel.rs` (la part entre le dock et
> le panneau). À changer avec eux.

Le milieu de la fenêtre est un **dock** : des volets rangés en onglets, que l’on peut placer côte à côte ou l’un sous l’autre. À sa droite, le [panneau de droite](help:panneau-de-droite) a ses propres sections.

## Ce qu’il contient

- **Les dossiers**, un par onglet : chacun a sa vue, sa sélection, son historique et son fichier ouvert. Le dossier ouvert à la place de sa liste (une note, un PDF, une image, un fichier de code) est dans le même onglet.
- **Les terminaux** (*Shell*, et *Python* si l’application l’a), en onglets sous les dossiers. Voir [le terminal](help:terminal).
- **La base SQL** (*Base SQL*) : les lignes de la base du Finder, en lecture seule.
- **L’aide** (*Aide*) : ce volet, ouvert par *Afficher l’aide* (F1).

## Les onglets

- *Nouvel onglet* (⌘⇧T) ouvre un onglet à côté de celui qui est affiché, sur la sélection si c’est un dossier ou un fichier lisible, sinon sur ce qui est affiché. Un clic du **bouton du milieu** sur un élément l’ouvre aussi dans un nouvel onglet ; *Nouvelle fenêtre* (⌘N) ouvre une autre fenêtre.
- Un clic sur un onglet le montre ; sa croix le ferme (le dernier dossier ne se ferme pas).
- Un dossier seul n’a pas de barre d’onglets ; le réglage *Barre d’onglets toujours visible* (Réglages, *Général*) la montre quand même, pour pouvoir le glisser.
- Le volet qui a le **focus** (le dernier cliqué) a un contour plus marqué : la barre d’outils, le chemin et les actions parlent de son dossier.

## Diviser et déplacer

Un onglet se **glisse** par son titre :

- au milieu d’un autre groupe d’onglets, il le rejoint ;
- sur un bord d’un volet, il le **divise** : le volet se coupe en deux, côte à côte ou l’un sous l’autre ;
- la séparation entre deux volets se tire pour changer leur part.

La disposition est gardée entre deux lancements (les onglets de dossiers autres que le premier ne le sont pas). *Réinitialiser la disposition*, dans le menu du **clic droit sur le bouton Volets** de la [barre d’outils](help:barre-d-outils#a-droite), revient à la disposition de départ : le dossier en haut, les terminaux dessous.

## Montrer et masquer

- **Volets** (⌘J) montre ou masque le panneau de droite, pas les onglets du dock ;
- le menu du bouton du **thème** a un œil par onglet du dock (terminaux, base SQL, Activités, Récents, Index, Recherche, Aide) : un clic l’affiche ou le retire ; la croix d’un onglet le retire aussi ;
- l’action *Terminal* (⌘T) affiche ou retire l’onglet du shell.
