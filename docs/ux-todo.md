# L'audit UX : ce qui reste à faire

L'audit de l'expérience et du design system (décembre 2026) prévoit quatre phases, faites dans les PR #74 à #77 ;
la partie « En continu » est commencée sur la branche `ux-phase-4`. Les phases :
- phase 0 : formats en français, contexte exact, ordre naturel, points de suspension ;
- phase 1 : lisible sur tout fond ;
- phase 2 : feuilles en trois niveaux sur des échelles fermées, tailles de texte, densités, boutons par rôle.

## Phase 3 : réorganiser l'écran

Fait dans la PR #77 : la barre d'outils en mode fichier, le thème et les réglages dans la barre
d'outils, la provenance des valeurs marquée dans le volet Propriétés, l'aide dans le tiroir du bas avec la hauteur
minimale de la vue centrale, la liste unique des propriétés (le volet ; le bloc en tête d'une note devient une option).
Reste : le panneau de droite, à arbitrer.

- **Propriétés :** une seule liste, qui indique d'où vient chaque valeur : le fichier, la base, un dossier parent ou
  une formule.
- **Panneau de droite — à arbitrer (en attente).** La proposition : il change selon ce qui est ouvert, passe en
  onglets et perd la section « Actions ». Les actions resteraient dans la palette (⌘P) et le menu du clic droit.
  Rien n'est décidé : ne pas commencer sans arbitrage.
- **Barre d'outils quand un fichier est ouvert :** les boutons Édition et Source remplacent ceux des vues (arbre,
  liste, icônes), et ↑ remonte toujours au dossier parent.
- **Tiroir du bas :** le terminal et l'aide y vont, en onglets, et la vue centrale garde une hauteur minimale.
- **Thème et réglages :** ils passent de la barre du bas à la barre d'outils ou à un menu de l'app.

## En continu

Fait sur `ux-phase-4` :
- `cargo xtask shots` : les captures de `xtask/shots.txt`, chacune dans un dossier personnel neuf, dans
  `target/shots` ; `--compare DIR` liste celles qui ont changé (comparaison octet par octet).
- `FINDER_ACTION` : une action lancée au démarrage (son libellé, ou son début ; `palette`), pour capturer la palette,
  un volet, un dialogue.
- Les noms d'accessibilité (AccessKit) des boutons d'icône, des cellules des contrôles segmentés, des onglets et de
  leurs croix, des boutons de la fenêtre, des épingles et des puces de filtre (`finder_widgets::a11y`).
- Le focus visible au clavier : un anneau de l'accent autour du contrôle atteint par Tab (`style::focus_ring`).

Reste :
- Les menus et la fenêtre des réglages ne sont pas capturés (un clic pour l'un, une fenêtre à part pour l'autre).
- La comparaison des captures est octet par octet : un écart d'un pixel compte autant qu'un volet déplacé.
- Les contrôles dessinés à la main qui restent sans nom : les lignes des listes de menus, la grille, le kanban, le
  calendrier ; à vérifier avec VoiceOver.
