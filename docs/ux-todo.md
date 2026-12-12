# L'audit UX : ce qui reste à faire

L'audit de l'expérience et du design system (décembre 2026) prévoit quatre phases, faites dans les PR #74 à #78 ;
la partie « En continu » est commencée. Les phases :
- phase 0 : formats en français, contexte exact, ordre naturel, points de suspension ;
- phase 1 : lisible sur tout fond ;
- phase 2 : feuilles en trois niveaux sur des échelles fermées, tailles de texte, densités, boutons par rôle ;
- phase 3 : réorganiser l'écran (ci-dessous) ;
- phase 4 : l'accessibilité et les captures (« En continu »).

Les parties de la fenêtre ont des noms fixes (barre d'outils, barre latérale, vue centrale, barre de vue, tiroir du bas,
onglets d'outils, dock, panneau de droite, barre du bas) : voir la page *Les parties de la fenêtre* de l'aide.

## Phase 3 : réorganiser l'écran

Fait dans la PR #77 : la barre d'outils en mode fichier, le thème et les réglages dans la barre
d'outils, la provenance des valeurs marquée dans la section Propriétés, l'aide dans le tiroir du bas avec la hauteur
minimale de la vue centrale, la liste unique des propriétés (la section Propriétés ; le bloc en tête d'une note devient une option).
Fait ensuite : Récents, Recherche, Index et Activités sont des onglets d'outils du dock et non plus des sections du
panneau de droite ; l'aperçu ne montre qu'un PDF, une note ou une image, et se masque sinon ; la section Propriétés
commence par le groupe *Système* (nom et extension se tapent, Entrée renomme) ; la gestion des propriétés et les règles
d'indexation sont des pages des Réglages ; le menu du bouton du thème montre ou masque chaque onglet du dock, et
*Volets* (⌘J) ne montre que le panneau de droite.
Reste : le reste du panneau de droite (Aperçu, Actions, Étiquettes, Propriétés), à arbitrer.

- **Propriétés :** une seule liste, qui indique d'où vient chaque valeur : le fichier, la base, un dossier parent ou
  une formule.
- **Panneau de droite — à arbitrer (en attente).** La proposition : il change selon ce qui est ouvert, passe en
  onglets et perd la section « Actions ». Les actions resteraient dans la palette (⌘P) et le menu du clic droit.
  Ses autres sections sont déjà parties dans le dock (voir ci-dessus). Rien n'est décidé pour la suite : ne pas
  commencer sans arbitrage.
- **Barre d'outils quand un fichier est ouvert :** fait. Les boutons Édition et Source remplacent ceux des vues (arbre,
  liste, icônes), et ↑ remonte toujours d'un niveau, du fichier à son dossier.
- **Tiroir du bas :** fait. Le terminal, la base SQL et l'aide y sont en onglets, et la vue centrale garde une hauteur
  minimale.
- **Thème et réglages :** fait. Un bouton de la barre d'outils (le soleil ou la lune) ouvre le menu : thème, onglets du
  dock, Réglages…, Aide.

## En continu

Fait (PR #78) :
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
