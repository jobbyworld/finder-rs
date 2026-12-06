# Plan : faire de ce dépôt l'application finder-rs, sans Python

Le framework vit maintenant dans `../pyegui` (`jobbyworld/pyegui`, une extension PyO3 proche d'egui, sans
crate partagée). Sa règle 8 dit « aucune dépendance applicative » : il ne reprendra pas les crates d'ici. Ce
dépôt devient donc **une application Rust**, `finder-rs`, dont les crates `pyegui-*` sont des bibliothèques
internes de l'application.

## État de départ (mesuré le 2026-12-06)

| Partie | Lignes | Devient |
|---|---|---|
| `src/` (extension PyO3 `pyegui`) | 18 382 | supprimé |
| `python/`, `pyproject.toml`, `uv.lock`, `debug.py`, `Makefile`, `guides/`, `examples/*.py` | | supprimés |
| `core/` (`pyegui-core`, façade qui réexporte les crates) | ~0 | supprimé, l'app dépend des crates |
| `crates/finder-*` (8 crates) | 40 206 | `crates/finder-*` |
| `finder-rs/` (le binaire `finder`) | 14 431, dont `app.rs` 4 454 | `app/`, découpé |
| `shellext/` (menu contextuel Windows, crate `pyegui_shellext`) | | `shellext/`, crate `finder-shellext` |
| `examples/icons`, `app_icon`, `style_sheets`, `vues`, `src/fonts`, `src/cursors` | | `assets/` |
| `scripts/*.py` (12), `docs/framework`, Sphinx, CI des wheels | | supprimés ou portés en Rust |

Les crates lisent leurs ressources par `include_bytes!("../../../examples/...")` et `include_bytes!("../../src/fonts/…")` (33 endroits en tout, dont les
polices de l'app) : ces chemins sont à déplacer **avant** de supprimer `src/`.

## Structure cible

```
Cargo.toml                 workspace virtuel : membres, [workspace.dependencies], profils dist/small, [patch]
app/                       crate finder-rs, binaire `finder` : fenêtre, état, actions, assemblage des features
  src/main.rs, app/…       app.rs découpé (voir étape 6)
crates/
  finder-style             jetons, feuilles de style, debug log           (pyegui-style)
  finder-widgets           colonnes, table, grille, onglets, dates, calendrier, kanban, puces, icônes
  finder-files             vues de fichiers, watcher, transferts, barre de chemin
  finder-shell             fenêtre, shell, layout, backdrop, drag and drop natif
  finder-text              markdown, Gherkin ; features pdf, mermaid
  finder-notes             frontmatter, embeds, meta, tags, property set, .vues
  finder-pdf               lecteur PDF                                     feature pdf
  finder-terminal          terminal (alacritty)                            feature terminal
  finder-store   (nouveau) SQLite : tagstore, metastore, index, requêtes des .vues, liens des notes (sans egui)
xtask/                     `cargo xtask bundle-macos`, `cargo xtask shellext-windows`, `cargo xtask debug`
shellext/                  finder-shellext (inchangé, son propre workspace)
assets/                    icons/, app_icon/, style_sheets/, fonts/, cursors/, vues/ (exemples)
docs/                      finder-database.md, vues-format.md, stores/, architecture.md
```

Le sens des dépendances reste celui d'aujourd'hui : style ← widgets ← files ← shell ; notes sur style,
widgets, files, text ; text, pdf, terminal sont des feuilles ; `finder-store` dépend de notes (modèle des
`.vues`) mais pas d'egui ; `app` dépend de tout.

## Features (dans `app/Cargo.toml`, propagées aux crates)

| Feature | Active | Défaut |
|---|---|---|
| `pdf` | `finder-pdf`, `finder-text/pdf` (markdown → PDF) | oui |
| `mermaid` | `finder-text/mermaid`, `egui-md/mermaid` | oui |
| `terminal` | `finder-terminal`, panneau Shell du dock | oui |
| `python` | panneau Python du dock (implique `terminal`) | oui |
| `wgpu` | `eframe/wgpu` (sinon OpenGL) | oui |
| `http-images` | `egui_extras/http` | oui |

Le panneau **Python** du dock (un interpréteur Python dans un terminal) est gardé, derrière la feature `python` (qui implique `terminal`) ; sans elle, il n'y a que le panneau Shell. Rien de Python n'est lié ni empaqueté : il cherche l'interpréteur du système à l'exécution.
La CI vérifie `--no-default-features` et chaque feature seule (`cargo hack --each-feature`).

## Étapes

Chaque étape laisse `cargo build --workspace` et `cargo test --workspace` verts, et fait l'objet d'un commit.

1. **Ressources dans `assets/`. FAIT** (`examples/{icons,app_icon,style_sheets,vues}` et `src/{fonts,cursors}` déplacés par `git mv`, les `include_bytes!`, `build.rs`, `bundle_finder_macos.py` et les scripts de feuilles corrigés ; `cargo check` et `cargo test --workspace` verts).
   Pour mémoire : Déplacer `examples/{icons,app_icon,style_sheets,vues}`, `src/fonts`,
   `src/cursors` ; corriger les 33 `include_bytes!` et les textes de l'app qui citent `examples/style_sheets`.
   L'app lit les feuilles de style sur le disque : vérifier le chemin à l'exécution et dans le bundle macOS.
2. **Supprimer l'extension Python.** `src/`, `python/`, `pyproject.toml`, `uv.lock`, `debug.py`, `Makefile`,
   `guides/`, `examples/*.py` et `__pycache__`, `.venv`. Le `Cargo.toml` racine devient un workspace virtuel ;
   les versions communes (eframe, egui_extras, image, serde, chrono, rusqlite…) passent dans
   `[workspace.dependencies]`. Supprimer `core/` : l'app dépend directement des crates.
3. **Remplacer l'outillage Python. FAIT** (crate `xtask` sans dépendance, alias `cargo xtask` dans `.cargo/config.toml` ; `shellext` renommé `finder_shellext`, il lance maintenant `finder.exe "chemin"` ; `scripts/` supprimé, y compris `hide_context_menu_entries.ps1`). Pour mémoire : `bundle_finder_macos.py` (77 lignes) et `shellext_windows.py` (204) →
   `xtask` ; `finder_debug.sh` → `cargo xtask debug`. Supprimer les autres scripts (`gen_framework_docs`,
   `make_*_sheet`, `make_app_macos`, `make_shortcut_windows`, `*markdown_to_pdf`). CI : retirer les jobs
   `windows` et `macos` (wheels), garder `finder-*`, appeler `cargo xtask bundle-macos`.
4. **Renommer les crates. FAIT** (dossiers, `use`, identifiants d'ids et d'URI, métadonnées PDF, identifiant du bundle macOS `org.finder-rs.Finder` ; décision : noms `finder-*`). Pour mémoire : `pyegui-*` → `finder-*` (dossiers, `Cargo.toml`, `use pyegui_core::…` dans l'app),
   `pyegui_shellext` → `finder-shellext`, les URI `bytes://pyegui-…`, le `creator`/`producer` des PDF.
5. **Nettoyer les crates de ce qui servait Python. FAIT** (commentaires, exemples Python des docs, variables `PYEGUI_*` → `FINDER_*`, `field_of_kwarg` → `field_of_key`, feature `python` du dock, dépendances `jiff` et `serde` inutiles retirées). Reste : les sections `Args:` / `Keyword args:` des docs de `finder-terminal` et `finder-pdf`, écrites pour l'API Python. Pour mémoire : Commentaires « Python extension » (≈90 lignes),
   colonnes « de Python » de `files.rs` (garder les `Hooks` en closures Rust, renommer), options lues des kwargs,
   fonctions publiques qui n'avaient d'appelant que dans `src/` (les trouver une fois `src/` supprimé :
   `pub` → `pub(crate)` puis les avertissements `dead_code`), dépendances inutiles (`cargo machete`).
6. **Découper l'application. FAIT.** Fait : crate `finder-store` (`tagstore`, `metastore`, `indexignore`, sans egui, feature `pdf`), `app.rs` (4 454 lignes) devenu `app/` (`mod.rs` 1 289 lignes + 10 modules de méthodes de `FinderApp`). Ensuite : `indexquery` (critères et requête du volet Index, `Kind`, `fold`), `notelinks` (`SqlIndex`, création d'une note), `vuesquery` (les lignes d'une vue `.vues`) et `guarded_write` (ex `basewrite.rs`, `read_twice`, `write_atomic`) sortis dans `finder-store` ; `date_input` et `human_date` dans un nouveau crate `finder-dates` (sans egui, réexporté par `finder-widgets`). `finder-store` ne dessine rien mais il lie encore egui par `finder-notes`. Pour mémoire :
   - Extraire `finder-store` : `tagstore.rs`, `metastore.rs`, la requête de `indexsearch.rs`, le `SqlIndex`
     de `notelinks.rs`, la lecture de `vuesbody.rs`, `basewrite.rs`. Sans egui, testable seul.
   - Découper `app.rs` (4 454 lignes) en modules : état et persistance, barre du haut, barre latérale,
     panneau Apparence, opérations sur les fichiers, polices et thème.
   - `terminals.rs` : le panneau Python passe derrière la feature `python` ; `terminals_off.rs` reste pour `--no-default-features`.
7. **Documentation et règles. FAIT** (README.md, CLAUDE.md, docs/architecture.md, copilot, agents, CHANGELOG, `.gitignore` ; docs du framework et Sphinx supprimés ; `docs/finder-database.md`, `vues-format.md` et `stores/` corrigés). Pour mémoire : `README.rst` → `README.md` de l'application ; `CLAUDE.md` réécrit (plus de
   « suivre finder.py » : la référence du look devient la feuille de style `finder`, la liste des écarts est
   reprise ou abandonnée) ; supprimer `docs/framework`, Sphinx (`conf.py`, `module/`, `*.rst`, `make.bat`),
   `TODO.md` (fonctions egui non liées), `docs/agents.md` ; garder `finder-database.md`, `vues-format.md`,
   `stores/`. `.claude/agents` : supprimer `app-python` et `framework-core`, réécrire `app-rust` et `reviewer`.
   `.github/copilot-instructions.md`, `.gitignore`, `pyproject` des liens : nettoyés. `CHANGELOG.md` : nouvelle
   section « finder-rs 0.8.0, sans Python ».
8. **Vérification finale.** `cargo build --profile dist -p finder-rs` sur les 3 OS (CI), taille comparée à
   35,7 MiB, `--no-default-features`, `cargo test --workspace`, lancement de l'app et d'un `.vues`, bundle macOS.

## Points à trancher

- **Noms des crates** : `finder-*` (proposé) ou un nom neutre (`fx-*`, `craft-*`) si elles doivent un jour
  servir à une autre application.
- **Outillage** : `xtask` en Rust (proposé) ou scripts shell/PowerShell.
- **Compatibilité avec `finder.py`** : la base `tags.db` partageait son schéma avec `finder.py`. Si `finder.py`
  n'existe plus, le schéma peut évoluer librement ; sinon `docs/finder-database.md` reste un contrat.
- **Version** : `finder-rs` est en 0.1.0, le workspace en 0.7.0, les tags `v*` portent les wheels. Proposé :
  repartir sur `0.8.0` pour l'app et les crates.
- **Historique** : le dépôt garde son historique git (proposé) ; `git filter-repo` n'est pas nécessaire.
