# La vue centrale et le dock

> Résume `finder-rs/src/dock.rs`, `finder-rs/src/app/tabs.rs` et `finder-rs/src/sidepanel.rs` (la part entre le dock et
> le panneau). À changer avec eux.

Le milieu de la fenêtre est un **dock** : des onglets que l’on peut placer côte à côte ou l’un sous l’autre. Il réunit la **vue centrale** (le dossier ou le fichier ouvert), le **tiroir du bas** et les **onglets d’outils** ; voir [les parties de la fenêtre](help:fenetre). À sa droite, le [panneau de droite](help:panneau-de-droite) a ses propres sections.

## Ce qu’il contient

- **La vue centrale** : les dossiers, un par onglet. Chacun a sa vue, sa sélection, son historique et son fichier ouvert. Le fichier ouvert à la place de la liste (une note, un PDF, une image, un fichier de code) est dans le même onglet.
- **Le tiroir du bas**, sous la vue centrale, en onglets : les terminaux (voir [le terminal](help:terminal)), la *Base SQL* (les lignes de la base du Finder, en lecture seule) et l’*Aide* (ouverte par *Afficher l’aide*, F1). La vue centrale garde toujours une hauteur minimale au-dessus du tiroir.
- **Les onglets d’outils** : *Récents*, *Recherche*, *Index* et *Activités*, ouverts à la demande à droite de la vue centrale. Voir [le panneau de droite](help:panneau-de-droite#onglets-du-dock-recents-recherche-index-activites).

## Les onglets

- *Nouvel onglet* (⌘⇧T) ouvre un onglet à côté de celui qui est affiché, sur la sélection si c’est un dossier ou un fichier lisible, sinon sur ce qui est affiché. Un clic du **bouton du milieu** sur un élément l’ouvre aussi dans un nouvel onglet ; *Nouvelle fenêtre* (⌘N) ouvre une autre fenêtre.
- Le **+** à droite d’une barre d’onglets de dossiers ou de terminaux ouvre, dans cette barre, un nouvel onglet de dossier ou un [terminal](help:terminal).
- Un clic sur un onglet le montre ; sa croix le ferme. **Tous les onglets se ferment**, le dernier dossier aussi : le dock vide propose alors un nouvel onglet ou un terminal.
- Chaque groupe d’onglets a sa barre, même avec un seul onglet : pour le glisser, le fermer, et pour son +.
- L’onglet qui a le **focus** (le dernier cliqué) a un contour plus marqué : la barre d’outils, le chemin et la barre du bas parlent de lui. Un dossier ou un fichier : son nom, ses vues, sa recherche ; un terminal : son nom, son dossier et ses commandes ; l’aide : la page lue.

## Diviser et déplacer

Un onglet se **glisse** par son titre :

- au milieu d’un autre groupe d’onglets, il le rejoint ;
- sur un bord d’un groupe, il le **divise** : le groupe se coupe en deux, côte à côte ou l’un sous l’autre ;
- la séparation entre deux groupes se tire pour changer leur part.

La disposition est gardée entre deux lancements (les onglets de dossiers autres que le premier ne le sont pas). *Réinitialiser la disposition*, dans le menu du **clic droit sur le bouton Volets** de la [barre d’outils](help:barre-d-outils#a-droite), revient à la disposition de départ : le dossier seul, et le panneau de droite avec ses quatre sections (les terminaux ouverts sont fermés).

## Montrer et masquer

- **Volets** (⌘J) montre ou masque le panneau de droite, pas les onglets du dock ;
- le menu du bouton du **thème** (le soleil ou la lune, dans la barre d’outils) a un œil par onglet du dock (Base SQL, Activités, Récents, Index, Recherche, Aide) : un clic l’affiche ou le retire, et le menu reste ouvert ; la croix d’un onglet le retire aussi ;
- les terminaux s’ouvrent par l’action *Ouvrir un terminal* (⌘T : le premier) ou par le + d’une barre d’onglets.
