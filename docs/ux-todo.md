# L'audit UX : ce qui reste à faire

L'audit de l'expérience et du design system (décembre 2026) prévoit quatre phases. Les phases 0 à 2 sont faites,
dans les PR #74, #75 et #76 :
- phase 0 : formats en français, contexte exact, ordre naturel, points de suspension ;
- phase 1 : lisible sur tout fond ;
- phase 2 : feuilles en trois niveaux sur des échelles fermées, tailles de texte, densités, boutons par rôle.

## Phase 3 : réorganiser l'écran

Fait sur la branche `ux-phase-3` : la barre d'outils en mode fichier, le thème et les réglages dans la barre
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

- `cargo xtask shots` : refaire les captures dans un dossier personnel isolé (`FINDER_SHOT`, avec un état injecté)
  et les comparer à chaque changement de style.
- Une variable `FINDER_ACTION`, pour capturer aussi la palette, les dialogues et les menus. Les captures ne peuvent
  pas les ouvrir aujourd'hui.
- Des libellés d'accessibilité (AccessKit) sur les boutons d'icône, et un focus visible au clavier sur tous les
  contrôles (les champs de texte ont leur anneau depuis la phase 2).
