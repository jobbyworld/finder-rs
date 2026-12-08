# Plan — fenêtre de réglages indépendante

Branche : `feat/settings-window`. Maquette interactive : [mockups/settings-window.html](mockups/settings-window.html)
(à ouvrir dans un navigateur : navigation, recherche, 3 dispositions, 2 arrondis, fond manuel/système).

## État d'avancement (fin de la session 1)

Branche `feat/settings-window` (locale au moment de l'écriture). Tout compile sans avertissement, avec et sans
features ; `cargo test -p finder-rs -p finder-shell` est vert. **Aucune des étapes 4 à 6 n'a été vue à l'écran par
Claude** (pas de capture possible dans la session) : tout le rendu reste à valider à l'œil.

| Étape | État | Où |
|---|---|---|
| 1. Fenêtre indépendante (viewport), recherche, action `Réglages…` (`Ctrl/Cmd+,`), engrenage en bas à droite | fait | `finder-rs/src/app/settings.rs` |
| 2. Réglages répartis en pages, popup de la vue en icônes supprimée | fait | `appearance.rs` (`settings_page_of`) |
| 3. Recherche sur tous les réglages, une carte par groupe | fait | `appearance.rs` (`settings_rows`, `settings_card`) |
| 4. Les 3 dispositions (unifié, découpé, disjoint) | fait, **à valider visuellement** | `crates/finder-shell/src/layout.rs` (`Disposition`, `Resolved::flat`) |
| Page Apparence : 3 pictogrammes, schéma cliquable des zones, réglages par zone | fait, à valider | `finder-rs/src/app/zones.rs` |
| 5. Deux arrondis | **partiel** : préréglages Sans/Petit/Moyen/Grand (0/6/12/20) pour la fenêtre, le dock + onglets, les boîtes | `appearance.rs` (`ROUND_PRESETS`, `window.round`, `dock.round`, `box.round`) |
| 6. Fond : source Système / Manuel | fait, **non vérifié** ; matériaux de l'autre OS grisés | `zones.rs` (`window_zone`) |
| 7. Nettoyage | à faire | voir ci-dessous |

### Mise à jour (session 2)

La page Apparence a été refaite d'après la maquette [mockups/appearance-simple.html](mockups/appearance-simple.html) :
espacement, arrondi et contour uniques, couleurs par disposition, arrondi de la fenêtre dérivé (arrondi des blocs + espace
autour). Les points 1 et 2 ci-dessous sont remplacés par ce modèle (plus de préréglages ni de `window.round`).

### Reste à faire

1. **Valider à l'écran** les trois dispositions (unifié : cadre translucide + contenu opaque ; découpé : barre latérale
   translucide + corps opaque joint, coins carrés aux jonctions ; disjoint : comme avant) et les couleurs par zone.
2. **Arrondis (étape 5)** : les deux jetons de feuille `shell.rounding.window` / `shell.rounding.inner` ne sont pas
   créés. Aujourd'hui `window.round` est gardé dans `Saved.window_rounding` (process global
   `layout::set_window_rounding`) et les boîtes d'un coin de fenêtre sont arrondies au moins autant ; ça ne change pas
   les coins arrondis de Windows 11. Les anciennes lignes (`box.rounding`, `dock.rounding`, `dock.tab_radius`) restent
   dans « Tous les réglages d'apparence ». Décider : fusionner en deux jetons avec repli sur les anciens, ou garder
   les préréglages.
3. **Fond (étape 6)** : vérifier sur Windows le passage Système → Manuel (l'effet précédent est effacé par
   `clear_backdrop`, qui n'était fait que sur macOS) et l'ombre de la fenêtre (`set_window_shadow` Windows =
   `DwmExtendFrameIntoClientArea` d'1 px, comme winit ; jamais testé). macOS et Linux non lancés.
4. **Liste déroulante (`Kind::Choice`) dans la fenêtre de réglages** : l'utilisateur n'a pas pu changer le mode de
   fond avec elle ; cause non trouvée (remplacée par des boutons pour le fond). À vérifier pour les autres choix
   (police, feuille de style, grouper par, filtrer par type…). Un défaut de l'étape 3 a été corrigé : les cartes
   partageaient un état `property_set` avec des clés différentes qui vidaient les champs à chaque frame (une seule
   clé maintenant).
5. **Nettoyage (étape 7)** : mettre à jour `docs/architecture.md` et `README.md` (fenêtre de réglages, dispositions,
   `FINDER_DISPOSITION`, `FINDER_APPEARANCE` qui ouvre la fenêtre de réglages), retirer `appearance_menu` s'il reste
   du code mort, relire `CHANGELOG.md` (une ligne par changement est déjà écrite), fusionner les lignes
   « Settings window » en une.
6. **Recherche** : la barre latérale ne grise pas les pages sans résultat (éviter de recalculer `appearance_rows`
   à chaque frame, qui lit les polices installées) ; envisager un cache.
7. **Maquette vs réalité** : la maquette montrait des cartes pour la disposition ; c'est fait avec des pictogrammes
   peints. Le « Voile » d'une zone est la couleur avec transparence du jeton `layout.<région>.sheet`.
8. Les fenêtres secondaires de l'application partagent la même fenêtre de réglages (une seule, ouverte depuis la
   première fenêtre) ; les changements s'appliquent à la première fenêtre.

### Pour reprendre

```bash
git checkout feat/settings-window
cargo run -p finder-rs                       # Ctrl+, ou l'engrenage en bas à droite
FINDER_APPEARANCE=1 cargo run -p finder-rs   # ouvre la fenêtre de réglages toute seule
FINDER_DISPOSITION=split cargo run -p finder-rs   # force unified | split | disjoint (contrôles du rendu)
cargo test -p finder-rs -p finder-shell
cargo check -p finder-rs --all-targets --no-default-features   # et --features terminal
```

Un test échoue déjà sans ces changements : `finder-notes` `note_view::tests::links_are_clickable_in_the_real_layout`.
Fichiers à l'utilisateur non commités au moment de l'écriture : `assets/style_sheets/ocean.json`, `shellext/Cargo.lock`,
`docs/prompt-context-menu-editor.md` (ne pas les inclure par `git commit -a`).

### Carte du code

- `finder-rs/src/app/settings.rs` : la fenêtre (viewport `show_viewport_immediate`, une instance), barre latérale, recherche, pages.
- `finder-rs/src/app/zones.rs` : page Apparence (pictogrammes, schéma, `window_zone`).
- `finder-rs/src/app/appearance.rs` : `appearance_rows` (le registre de tous les réglages), `apply_appearance`, `settings_rows`, `settings_rows_by`, `ROUND_PRESETS`.
- `crates/finder-shell/src/layout.rs` : `Disposition`, `set_disposition`, `set_window_rounding`, les surcharges dans `resolve`, `margins`, `box_corners`.
- `crates/finder-shell/src/window.rs` : `apply_backdrop` (efface l'ancien effet sur Windows), `set_window_shadow` (macOS et Windows).
- `crates/finder-notes/src/property_set.rs` : option `inline` (pas de zone de défilement propre).

## Objectifs

1. Une vraie fenêtre OS (viewport egui), déplaçable sur un autre écran, qui regroupe **tous** les réglages :
   la popup Apparence (`app/appearance.rs`, `appearance_rows`) et celle de la vue en icônes (`app/bars.rs`, `icon_controls`).
2. L'engrenage de la vue en icônes (`bars.rs:215`) et l'engrenage « Apparence » du `theme_control` disparaissent
   (on garde Clair / Sombre / Système dans la barre ; un raccourci `⌘,` / `Ctrl+,` et une `Action` ouvrent la fenêtre).
3. Page moderne type macOS : barre latérale par thème, recherche transversale, sections dans des cartes.
4. Apparence simplifiée : 3 dispositions, 2 arrondis, 2 sources de fond.

## Structure des pages

| Groupe | Page | Contenu (ids actuels des `appearance_rows`) |
|---|---|---|
| Général | Général | onglets toujours visibles, dossiers bleus |
| | **Apparence** | thème, accent, disposition, arrondis, fond |
| | Polices | `font.*` (police, couleur du texte, tailles) |
| Contenu | Fichiers et vue en icônes | `files.*`, taille des icônes, miniatures, filtre, groupement |
| | Notes | `notes.*` |
| | Terminal | `terminal.*`, police, opacité |
| Avancé | Feuille de style | `sheet`, `sheet.watch`, `save.*` |
| | Débogage | `--debug` / `FINDER_DEBUG` |

Les réglages « de travail » de la vue en icônes (filtre par type, groupement) sont des réglages de **vue**, pas de
l'apparence : à décider s'ils restent aussi accessibles dans la barre (voir questions).

## Apparence simplifiée

**Disposition** (3 cartes avec aperçu) :

- *Unifié* : barre latérale, barre d'outils et barre d'état partagent la même couleur/transparence (plutôt **transparentes**) ; seul le contenu est plutôt **opaque**.
- *Découpé (macOS)* : barre latérale plutôt **transparente** (le fond / matériau système la traverse) ; barre d'outils, contenu et barre d'état plutôt **opaques**.
- *Disjoint* : barre latérale, barre du haut et barre du bas sont des boîtes séparées (comportement actuel).

**Couleurs par zone** : un réglage (couleur + opacité) par groupe de zones, selon la disposition. Le **fond de fenêtre** est
toujours nommé ; sa couleur est le même paramètre que la *teinte* de la section Fond (`shell.effect.tint`), réglable depuis les deux endroits.

| Disposition | Réglages |
|---|---|
| Unifié | *Cadre* (barre latérale + barre d'outils + barre d'état partagent le même), *Contenu* |
| Découpé | *Barre latérale*, *Corps* (barre d'outils + contenu + barre d'état partagent le même) |
| Disjoint | *Barre latérale*, *Barre d'outils*, *Contenu*, *Barre d'état* |

Jetons de feuille : `layout.<région>.sheet` existe déjà ; les régions d'un même groupe écrivent la même valeur.

**Arrondis** : deux seulement.

- *Arrondi de la fenêtre* : coins extérieurs.
- *Arrondi intérieur* : appliqué aux panneaux qui existent dans la disposition (en Unifié : le panneau de contenu ; en Découpé : le contenu et la barre latérale ; en Disjoint : chaque boîte).
  Remplace `box.rounding`, `dock.rounding`, `dock.tab_radius` (les trois jetons de la feuille sont écrits depuis cette valeur).

**Fond** : 
- *Manuel* : image + teinte + opacité, flou, luminance, contraste, saturation (existant : `shell.effect.*`).
- *Système* : Acrylic / Mica (Windows), Liquid Glass / Vibrancy (macOS) ; les modes d'un autre OS sont affichés grisés
  avec l'infobulle « Indisponible sur cet OS » (`WINDOWS_BACKDROP_MODES`, `MACOS_BACKDROP_MODES` existent déjà).

Réglages retirés de l'UI (restent lisibles dans une feuille écrite à la main) : marges et gaps des boîtes, contours des
onglets, `tab_outline`, offset des boutons de fenêtre. À confirmer.

## Architecture technique

- **Nouveau module** `finder-rs/src/app/settings.rs` (fenêtre, navigation, recherche) ; les pages sont des fonctions
  `fn page_xxx(&mut self, ui)`. Un registre `Setting { page, section, label, help, keywords, kind }` unique alimente à la
  fois le dessin des pages **et** la recherche (comme la maquette). C'est l'évolution de `property_set`.
- **Fenêtre** : `ctx.show_viewport_immediate` avec un `ViewportId` fixe (comme les fenêtres secondaires, `app/mod.rs:958`),
  `with_decorations` natif, taille mémorisée. Fermeture par la croix du viewport ; une seule instance (focus si déjà ouverte).
  Le style (thème, accent) vient du même `Context` : pas de duplication.
- **Application des changements** : réutiliser `apply_appearance(change)` et `save_to_sheet` ; la fenêtre ne tient aucun
  état propre à part page courante, requête et section repliée. Aperçu en direct dans la fenêtre principale.
- **Crate** : les widgets génériques (carte de réglages, ligne, sélecteur de disposition) vont dans `finder-widgets`
  (ou `finder-notes::property_set` si on garde le registre) ; le modèle « disposition » (`Layout::{Unified, Split, Disjoint}`)
  dans `finder-shell` (`layout.rs`, `shell.rs`), lu depuis la feuille (`shell.layout`, `shell.rounding.window`, `shell.rounding.inner`).
- **Feuille de style** : nouveaux jetons `shell.layout`, `shell.rounding.window`, `shell.rounding.inner` ; les anciens
  (`layout.*.rounding`, `tabs.radius`) restent lus en repli pour les feuilles existantes (`assets/style_sheets/*.json`).
- **Persistance** : réglages d'appli (disposition, miniatures…) dans le stockage existant ; migrer `icon_view_size`,
  `icon_thumbnails`, `icon_filter`, `icon_group`.

## Étapes (une PR par étape si possible)

1. **Fenêtre vide** : action + raccourci + viewport avec barre latérale, recherche et pages vides ; retirer l'engrenage
   « Apparence ». *Vérif* : s'ouvre, se déplace sur un 2e écran, une seule instance.
2. **Migration des réglages tels quels** vers les pages (Général, Polices, Fichiers, Notes, Terminal, Feuille de style),
   suppression de `icon_controls` et de son engrenage. *Vérif* : `cargo test --workspace`, plus de popup.
3. **Recherche** : registre + filtre par libellé/aide/mots-clés, résultat avec la page d'origine.
4. **Modèle de disposition** dans `finder-shell` : 3 modes rendus dans `shell.rs` (unifié, découpé, disjoint), jetons de
   feuille, macOS (`fullsize_content`, 26 pt libres en haut) et Windows. *Le plus risqué.*
5. **Arrondis** : 2 jetons, repli sur les anciens, grisage en Unifié.
6. **Fond** : source manuel/système, détection de l'OS, modes désactivés ; migrer `shell.background`.
7. **Nettoyage** : retirer `appearance_menu`, mettre à jour `docs/architecture.md`, `README.md`, `CHANGELOG.md`.

Contrôles à chaque étape : `cargo check --workspace --all-targets` sans avertissement, `cargo test --workspace`, et les
combinaisons de features de CLAUDE.md (le terminal et `python` ont des pages conditionnelles). Plateformes que je ne peux
pas lancer ici : macOS et Linux (Windows seulement).

## Questions ouvertes

- Filtre par type et groupement de la vue en icônes : seulement dans la fenêtre, ou gardés dans un menu de la barre ?
- Les réglages retirés (marges, contours d'onglets) : supprimés ou « Avancé » ?
- Les fenêtres secondaires de l'appli partagent-elles toutes la même fenêtre de réglages ? (proposé : oui, une seule)
- Disposition « Découpé » : la barre d'état est-elle dans la zone de contenu ou sous les deux colonnes ?
