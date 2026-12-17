# Les parties de la fenêtre

> Résume `finder-rs/src/app/mod.rs` (`draw`, `body`), `app/bars.rs`, `dock.rs` et `sidepanel.rs`. Les noms ci-dessous sont
> ceux de toute l’aide et de la documentation : à changer partout ensemble.

![La fenêtre du Finder et le nom de ses parties](bytes://help/fenetre.svg)

Un clic sur une partie du schéma ouvre sa page de l’aide.

Chaque partie a un seul nom, utilisé dans toute l’aide.

## Les noms

- **La barre d’outils** : la bande du haut. Navigation, nom du dossier, vues, recherche, bouton du panneau de droite, thème. Voir [la barre d’outils](help:barre-d-outils).
- **La barre latérale** : la colonne de gauche, sur toute la hauteur. Favoris, Emplacements, Étiquettes. Voir [la barre latérale](help:barre-laterale).
- **La vue centrale** : le milieu de la fenêtre. Elle montre le dossier (en arbre, en liste ou en icônes) ou, à sa place, le fichier ouvert, dans des onglets : un onglet par dossier. Voir [la vue centrale et le dock](help:dock).
- **La barre de vue** : la ligne de boutons *Lignes*, *Champs*, *Filtre*, *Tri*, *Couleur* au-dessus de la liste, de l’arbre et des icônes, dans la vue centrale. Voir [la barre de vue](help:barre-de-vue).
- **Le tiroir du bas** : sous la vue centrale, des onglets pour les terminaux, la Base SQL et l’Aide. Voir [le terminal](help:terminal).
- **Les onglets d’outils** : Récents, Recherche, Index et Activités. Ils s’ouvrent à droite de la vue centrale, à la demande.
- **Le dock** : l’ensemble que forment la vue centrale, les onglets d’outils et le tiroir du bas. Ses onglets se glissent, se divisent, se ferment tous et s’ouvrent par le + de leur barre ou un à un (menu du thème, œil de chaque onglet du dock). Voir [la vue centrale et le dock](help:dock).
- **Le panneau de droite** : la colonne de droite, des sections qui se replient sur la sélection : Aperçu, Actions, Étiquettes, Propriétés. Le bouton *Volets* (⌘J) de la barre d’outils le montre ou le masque. Voir [le panneau de droite](help:panneau-de-droite).
- **La barre du bas** : la bande du bas. Le chemin à gauche, le compte et l’état à droite. Voir [la barre du bas](help:barre-du-bas).

Les mots *volet* et *panneau* ne nomment que le bouton *Volets* et le panneau de droite ; les onglets du dock sont des **onglets**.

## Montrer et masquer

- la barre latérale : ⌘B ;
- le panneau de droite : ⌘J (*Volets*) ; son clic droit coche ses sections ;
- un onglet du dock (tiroir du bas ou onglet d’outils) : son œil dans le menu du bouton du thème, ou sa croix ;
- la barre de vue : l’action *Barre de vue* de la palette.
