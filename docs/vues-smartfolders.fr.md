# Dossiers intelligents dans les fichiers `.vues` (proposition, non implémentée)

> Version française de [vues-smartfolders.md](vues-smartfolders.md). Les deux pages doivent être changées ensemble.

Cette page étend [vues-format.md](vues-format.md) (version 1) avec les **dossiers intelligents** : un fichier `.vues`
qui, en plus de ses vues, construit un **arbre de dossiers virtuels** à partir des lignes qu'il cible. Chaque nœud de
l'arbre est une valeur (une option d'un choix, une étiquette, un sous-dossier ou une ligne d'une autre cible) et montre
les vues du fichier **filtrées sur ce nœud**. Elle ajoute aussi les **propriétés déclarées** (§ 8), dont un dossier
intelligent a besoin pour être utilisable sur des notes écrites par un autre programme (l'export Fibery de
`fibery_dashboard`).

Elle reprend les *Smart Folders* de Fibery : un nœud de la barre latérale dont les enfants sont les entités d'une base
(des niveaux : Produit → Fonctionnalité), chacune montrant les mêmes vues filtrées sur cette entité. Dans le Finder,
les entités sont des fichiers connus de `tags.db`, et les relations sont des propriétés.

**Ce qui est implémenté (étapes 1 et 2 du § 11).** La clé `folders` et ses niveaux (§ 2, § 3) : les cinq sortes de
source, `match` et `parent` avec `node.*` (`value`, `title`, `level`, `depth`, `count`, `file.*`, `meta.*`, `pdf.*`,
`parent.…`), `hideEmpty`, `empty`, `limit` (*Autres…*), `sort`, `only`, `bucket`, `showRows`, `counts`, `default`,
`views` (par niveau). Dans le visualiseur, l'arbre à gauche des onglets (son bord se glisse ; la largeur de la valeur
de feuille `vues_tree_width`) et le chemin du nœud au-dessus d'eux, chaque partie cliquable. L'arbre est calculé **en
mémoire** sur les lignes de la cible avec l'évaluateur des vues (`crates/finder-notes/src/vues_smart.rs`), pas par le
SQL du § 7 : le résultat est le même, la limite est `MAX_NODES` (5 000 nœuds). Les lignes du nœud sont gardées avant
le filtre résiduel, le tri et la limite de la vue (`finder_store::vuesquery::build`, son argument `node`).

**Pas encore :** `node.*` dans les expressions des vues et les formules (seulement dans `match` et `parent`), `deep`,
le nœud dans l'historique, les favoris et les liens (§ 6, `#Niveau=valeur` ; les chemins des nœuds sont écrits et lus
par `Tree::path_of` et `Tree::find`), le menu contextuel d'un nœud, l'arbre d'un `.vues` inclus dans une note, les
propriétés déclarées (§ 8), les dépôts sur un nœud et *Nouvelle note ici*, l'arbre des vues de fichiers, l'import
depuis Fibery. Un niveau `folders` sous un dossier dont les sous-dossiers n'ont aucune ligne n'a pas de nœud (les
dossiers viennent des lignes).

## 1. Exemple

Le SIP de l'export Fibery : les cartes `SIP/*.md` ont un choix `Section` et un texte `SIP Control`
(`[[Authentication Methods]]`, un lien vers une carte de `SIP Control/`).

```yaml
# SIP par section puis par contrôle
version: 1
target:
  roots: ["SIP"]
  kind: files
  filters: 'file.ext == "md"'

folders:
  name: Sections                  # le titre de la racine de l'arbre
  showRows: true                  # la racine montre toutes les lignes (false : seulement les nœuds)
  levels:
    - name: Section
      source: meta.Section        # un nœud par option, dans l'ordre des options
      hideEmpty: true
    - name: Contrôle
      source:
        target: { roots: ["SIP Control"], kind: files, filters: 'file.ext == "md"' }
        title: file.basename
      match: 'meta["SIP Control"].contains(node.title)'

views:
  - type: table
    name: Exigences
    order: [file.basename, meta["SIP ID"], meta.Statut]
  - type: kanban
    name: Avancement
    column: meta.Statut
```

Dans le Finder, le fichier montre un arbre à gauche de ses onglets :

```
Sections (17)
├── Authentication (4)
│   ├── Authentication Methods (2)
│   └── Password Management (2)
├── Client security (1)
│   └── Administration Access (1)
└── Network (1)
```

Un clic sur *Authentication › Password Management* montre les deux onglets avec seulement les lignes de ce nœud.

## 2. La clé `folders`

`folders` est une nouvelle clé au premier niveau du fichier. Un fichier sans elle est un fichier de version 1 comme
avant.

| Clé | Par défaut | Sens |
|---|---|---|
| `name` | le nom du fichier sans `.vues` | le titre du nœud racine |
| `levels` | **obligatoire** | la liste des niveaux, du haut vers le bas (§ 3). Un seul niveau donne une liste plate de nœuds |
| `showRows` | `true` | la racine et un nœud qui a des enfants montrent leurs lignes (toutes les lignes en dessous) ; `false` : seule une feuille montre des lignes, les autres montrent la liste de leurs enfants en cartes |
| `counts` | `true` | le nombre de lignes de chaque nœud, après les filtres de la cible |
| `default` | aucun | le chemin du nœud ouvert avec le fichier (`Authentication/Password Management`), sinon la racine |
| `views` | toutes | les vues montrées dans un nœud : une liste de noms de `views`, ou un tableau nom de niveau → liste de noms (`{ Section: [Avancement] }`), pour qu'un niveau ne montre que certaines vues |

**Compatibilité.** Le fichier reste en `version: 1` : une application qui ne connaît pas `folders` garde la clé (les
clés inconnues sont conservées) et montre les vues sur toutes les lignes, ce qui est le contenu de la racine. Les
filtres des nœuds ne sont jamais écrits dans les vues (§ 4), donc rien n'y casse. Seule une expression qui nomme
`node.*` dans une vue (§ 5) donne des valeurs vides dans une telle application : les vues ne devraient pas en avoir
besoin, et le mode *Source* avertit quand une vue le fait.

## 3. Les niveaux

Un niveau a une `source` (ce que sont ses nœuds) et un `match` (quelles lignes sont dans un nœud). Les lignes d'un nœud
sont les lignes de son nœud parent qui lui correspondent : un niveau placé sous un autre découpe les lignes de chaque
nœud parent.

| Clé | Par défaut | Sens |
|---|---|---|
| `name` | `Niveau <n>` | montré dans le fil d'Ariane et dans le menu du niveau |
| `source` | **obligatoire** | voir les sortes ci-dessous |
| `match` | déduit de la source | une expression sur la ligne, vraie quand la ligne est dans le nœud ; `node.*` donne le nœud (§ 5) |
| `sort` | l'ordre de la source | `{ property: node.title \| node.count \| node.<champ>, direction }` |
| `hideEmpty` | `false` | un nœud sans ligne n'est pas montré (pendant le glisser d'une ligne, tous les nœuds sont montrés) |
| `empty` | `true` | un nœud *Sans valeur* pour les lignes qui ne correspondent à aucun nœud, en dernier |
| `limit` | aucun | nombre maximal de nœuds montrés (les autres sous *Autres…*) |

### 3.1 Les sortes de source

| `source` | Nœuds | `match` par défaut |
|---|---|---|
| `meta.X`, un `choice` | un par option, dans l'ordre des options (comme `columns` d'un kanban : `only: [A, B]` ne garde que celles-là) | `meta.X == node.value` ; un choix `multiple` : `meta.X.contains(node.value)` (une ligne peut être dans plusieurs nœuds) |
| `meta.X`, un texte, un nombre ou un booléen | un par valeur distincte des lignes, triés | `meta.X == node.value` |
| `meta.X`, une date | un par période : `bucket: day \| week \| month \| quarter \| year` (par défaut `month`) | la date est dans la période |
| `tags.children("Parent")` | un par étiquette enfant de `Parent`, dans l'ordre de l'arbre ; `deep: true` suit l'arbre des étiquettes comme arbre des nœuds (le niveau a alors autant de profondeurs que les étiquettes) | `file.hasTag(node.value)` |
| `folders` | un par sous-dossier de chaque racine (les dossiers connus de l'index) ; `deep: true` suit les dossiers | `file.inFolder(node.value)` |
| `{ target: …, title: …, key: … }` | un par ligne d'une autre cible (§ 3.2) | **obligatoire** (il n'y a pas de champ à comparer par défaut) |

`node.value` est le libellé de l'option, la valeur, le chemin de l'étiquette ou celui du dossier, écrit comme dans une
expression.

### 3.2 Lignes d'une autre cible : les entités

C'est le cas de Fibery : les nœuds sont les cartes d'une autre table, exportées en notes. La `target` a les clés du § 2
de vues-format.md (relatives au fichier `.vues`), plus :

| Clé | Par défaut | Sens |
|---|---|---|
| `title` | `file.basename` | le texte du nœud |
| `key` | `file.path` | ce qu'est `node.value` (un identifiant de champ) ; `node.title` est toujours le titre |
| `filters`, `sort` | aucun | des lignes de cette cible, comme dans une vue |
| `parent` | aucun | pour un niveau placé sous un autre : une expression vraie quand l'entité appartient au nœud parent, par exemple `meta["SIP SECTION"].contains(node.parent.title)` ; sans elle, chaque nœud parent liste toutes les entités (et `hideEmpty` retire celles qui ne servent pas) |

`match` relie une ligne à une entité. Les formes que les requêtes doivent traduire en SQL (§ 7) :

- une propriété lien : `meta.X == node.file.path` (un `link` vers un fichier, voir les propriétés : la sorte
  *Fichier*) ;
- un lien wiki écrit par une note : `meta.X.contains(node.title)` (`[[Authentication Methods]]` contient le titre) ;
- une clé égale : `meta["SIP ID"].startsWith(node.meta.Code)`.

## 4. Comment un nœud filtre

Les lignes d'un nœud sont celles de la cible qui correspondent au `match` du nœud et de chacun de ses parents. Ce filtre
est **ajouté** (`and`) aux filtres de la cible, avant les filtres de la vue (§ 8 de vues-format.md) :

```
lignes(vue, nœud) = cible.filters ∧ match(niveau₁, nœud₁) ∧ … ∧ match(niveauₖ, nœudₖ) ∧ vue.filters ∧ filtres rapides
```

Il n'est jamais écrit dans le fichier : le nœud choisi fait partie de l'état de la fenêtre (comme les groupes repliés)
et de l'historique (§ 6). Les filtres rapides, le tri, les groupes et les résumés des vues fonctionnent comme avant,
sur les lignes du nœud.

## 5. Les expressions `node.*`

Les expressions de `match`, de `parent`, des vues et des formules peuvent lire le nœud montré :

| Identifiant | Sens |
|---|---|
| `node.value` | la valeur du nœud (§ 3.1) |
| `node.title` | son texte |
| `node.level` | le nom de son niveau |
| `node.depth` | `0` pour la racine, `1` pour le premier niveau… |
| `node.count` | le nombre de ses lignes |
| `node.file.*`, `node.meta.*`, `node.pdf.*` | pour un nœud d'une autre cible (§ 3.2) : les champs de cette ligne |
| `node.parent.…` | la même chose pour le nœud parent ; `node.parent.parent…` au-dessus |

À la racine, `node.value` et `node.title` sont vides et `node.depth` vaut `0`. Dans `match`, `node` est le nœud testé ;
dans une vue, le nœud montré.

## 6. L'interface

**Dans le visualiseur du `.vues`.** Un arbre à gauche des onglets (sa largeur se règle en glissant et reste dans
l'état). Un nœud montre son titre, son nombre de lignes et un chevron. Un clic montre le nœud dans les onglets ; le fil
d'Ariane au-dessus des onglets donne le chemin (`SIP.vues › Authentication › Password Management`), chaque partie
cliquable. Un clic droit : *Ouvrir dans un onglet*, *Copier le lien*, *Ajouter aux favoris*. L'arbre se replie et se
déplie comme les groupes d'un tableau.

**Dans les vues de fichiers.** Un `.vues` avec `folders` est dessiné comme un dossier dans la vue en arbre de
`finder-files` (un chevron) : ses enfants sont les nœuds du premier niveau, et ainsi de suite. Un double clic ouvre le
fichier sur ce nœud. Dans les vues en liste et en icônes, il reste un fichier.

**Favoris et historique.** Un nœud est un lieu :
`chemin/du/fichier.vues#Section=Authentication/Contrôle=Password Management` (les noms des niveaux et le `node.title`
de chaque nœud, `/` et `=` échappés). Un favori, un arrêt de l'historique et un lien de note
(`[[SIP.vues#Section=Network]]`) peuvent le nommer. Un nœud qui n'existe plus ouvre son parent le plus proche, avec un
avertissement.

**Déplacer une ligne vers un nœud.** Glisser des lignes (depuis un tableau, un kanban, la liste) sur un nœud écrit ce
qui la fait correspondre, quand c'est sans ambiguïté :

| Source du niveau | Ce qu'un dépôt écrit |
|---|---|
| un `choice` (simple) | l'option, comme une colonne de kanban |
| un choix `multiple` | ajoute l'option (Maj : remplace) |
| `tags.children` | l'étiquette enfant remplace ses sœurs dans les étiquettes propres, comme un kanban |
| `folders` | **déplace les fichiers** dans le dossier, après confirmation (le seul dépôt qui touche au disque) |
| texte, nombre, date, autre cible | rien : le dépôt est refusé avec la raison (le `match` est une expression) |

Un dépôt sur un nœud de niveau *k* écrit les valeurs de chaque niveau de 1 à *k*. *Sans valeur* retire la valeur
propre.

**Une nouvelle ligne dans un nœud.** L'action *Nouvelle note ici* crée une note markdown dans la première racine et lui
donne les valeurs du nœud (même règle qu'un dépôt), pour qu'elle apparaisse dans le nœud.

## 7. La requête

Le cœur (`vues_query.rs`) reçoit un **contexte de nœud** :

1. `Ctx` gagne `node: Option<NodeCtx>` : la chaîne des nœuds depuis la racine, avec leurs valeurs et, pour un nœud
   d'une autre cible, les champs de sa ligne (lus une fois, quand le nœud est choisi).
2. Le `match` de chaque niveau de la chaîne est analysé une fois (`base_expr::parse`) et compilé comme une feuille de
   filtre : les parties `node.*` sont des constantes du contexte, donc `meta.Section == node.value` devient le même SQL
   que `meta.Section == "Network"`, avec la valeur en paramètre lié (`?`). `contains` sur un texte d'un nœud est
   traduit (`instr`), comme les autres méthodes de texte. Ce qui ne se traduit pas va au filtre résiduel, comme
   aujourd'hui.
3. **Les nœuds et leurs comptes.** Pour une source de type champ : une requête sur la cible avec un `GROUP BY` de la
   valeur du champ (`meta_value` résolue, un choix par l'id de son option), qui donne le compte de chaque nœud ; les
   options sans ligne viennent de `meta_defs`. Pour `tags.children`, le compte de chaque enfant par le même `EXISTS`
   que `file.hasTag`. Pour `folders`, les dossiers de l'index sous les racines. Pour une autre cible : sa requête (§ 8
   de vues-format.md), puis le compte de chaque entité par le `match`, calculé en mémoire sur les lignes du nœud parent
   quand ce ne peut pas être un `GROUP BY` (limite de 2 000 entités × 20 000 lignes ; au-delà, les comptes ne sont pas
   montrés).
4. L'arbre est construit **à la demande** : un niveau est interrogé quand son parent est déplié, et de nouveau quand le
   fichier, la base (`data_version`) ou une racine change, comme les lignes.

## 8. Propriétés déclarées (`requires`)

Un dossier intelligent et un kanban ont besoin de propriétés d'un type donné. Aujourd'hui, le front matter d'une note
**crée** une propriété avec le type de sa première valeur (`fmimport::type_of`) : une liste YAML donne un choix
`multiple`, un texte donne un `text`. Un kanban ou un niveau sur `Statut` ne peut alors pas fonctionner sur des notes
écrites par un autre programme, même quand chaque note n'a qu'une valeur. Un `.vues` peut déclarer ce dont il a
besoin :

```yaml
requires:
  meta.Statut: { type: choice, options: [To Do, In Progress, Done], open: true }
  meta.Section: { type: choice, multiple: false }
  meta.Échéance: { type: date }
```

| Clé | Sens |
|---|---|
| `type` | `text`, `longtext`, `number`, `bool`, `date`, `choice` (les types de `meta_defs`) |
| `multiple`, `open`, `options`, `time`, `range`, `unit` | la configuration, comme la prend `finder-ctl meta create` |

À l'ouverture du fichier, une propriété qui n'existe pas est proposée à la création (une barre au-dessus des onglets,
*Créer les propriétés manquantes*), et une propriété qui existe avec un autre type est listée avec la différence (rien
n'est converti sans un clic : convertir un choix `multiple` en choix simple garde la première option de chaque valeur).
L'import du front matter (`fmimport`) trouve alors la propriété et lit une liste d'un seul élément comme un choix simple
(il le fait déjà : `input_of` prend le premier élément). L'action existe aussi en `finder-ctl vues require FICHIER.vues`
pour les scripts ; elle remplace le script PowerShell `_preparer-finder.ps1` que `fibery_dashboard` écrit aujourd'hui.

## 9. Erreurs

| Cas | Comportement |
|---|---|
| `folders` sans `levels`, ou un niveau sans `source` | les vues sont montrées sans l'arbre, l'avertissement est dans la barre d'outils |
| un champ de `source` qui n'existe pas | le niveau n'a que *Sans valeur*, l'avertissement nomme le champ |
| un `match` qui ne se lit pas | le niveau est montré sans filtrer (chaque nœud contient toutes les lignes), dans la couleur d'erreur |
| une source d'une autre cible sans `match` | idem, avec la raison |
| un dépôt qui ne peut pas être écrit | refusé, avec la raison dans la barre d'état |
| un nœud d'un lien ou de l'historique qui a disparu | son parent le plus proche, avec un avertissement |

## 10. Import depuis Fibery (`fibery_dashboard`)

`fibery_dashboard` écrit déjà un `.vues` par table exportée et un par vue Fibery (board → kanban, grid / table / list →
tableau), rangés dans l'arborescence de l'espace, avec un bloc `fibery:` qui permet à un export de mettre à jour un
fichier qui n'a pas été modifié dans le Finder. Avec cette extension :

- un dossier intelligent Fibery (les dossiers de `query-folders` avec un `fibery/container-entity-type` ; aucun dans les
  workspaces lus jusqu'ici, à vérifier sur un workspace qui en a) devient un `.vues` avec `folders` : un niveau par base
  du dossier intelligent, de la sorte du § 3.2 sur les cartes exportées de cette base, le `match` tiré du champ de
  relation (le lien wiki du front matter, `meta.X.contains(node.title)`), et ses vues comme `views` ;
- l'export écrit `requires` (§ 8) pour les champs à choix qu'il utilise comme colonnes ou niveaux, au lieu du script
  PowerShell ;
- les vues d'un dossier intelligent que Fibery filtre par « l'entité courante » n'ont besoin d'aucun filtre dans le
  fichier : c'est le `match` du niveau.

## 11. Travail

| Partie | Où | Contenu |
|---|---|---|
| Modèle | `crates/finder-notes/src/vues.rs` | `Vues.folders: Option<SmartFolders>` (`Level`, `LevelSource`), `Vues.requires` ; lecture, `validate`, des `VuesEdit` pour les niveaux (ajouter, retirer, déplacer, changer la source) écrits ligne à ligne |
| Expressions | `crates/finder-notes/src/base_expr.rs` | la racine `node` dans `EvalCtx` (comme `this`), ses champs et `parent` |
| Requête | `crates/finder-notes/src/vues_query.rs` | `Ctx.node`, la compilation de `match` avec le nœud en constantes, les requêtes des nœuds et des comptes (§ 7) |
| Arbre | nouveau `crates/finder-notes/src/vues_smart.rs` | les nœuds d'un niveau à partir des lignes ou des options, l'échappement des chemins de nœuds, les règles de dépôt (§ 6) |
| Visualiseur | `crates/finder-notes/src/vues_view.rs`, `finder-rs/src/vuesbody.rs` | l'arbre à gauche, le fil d'Ariane, le nœud dans l'état et l'historique (`model.rs`) |
| Arbre des fichiers | `crates/finder-files` | un trait d'enfants virtuels fournis par l'application (`finder-files` ne doit pas importer `finder-notes`) ; `finder-rs` fournit les nœuds d'un `.vues` |
| Lieux | `finder-rs/src/app/navigation.rs`, `notelinks.rs` | les chemins `#Niveau=valeur` dans les favoris, l'historique et les liens |
| Propriétés déclarées | `finder-store` (`ops`, `metastore`), `finder-ctl` | la barre *Créer les propriétés manquantes*, `finder-ctl vues require` |
| Aide | `assets/help/vues.md` | une section *Dossiers intelligents* |

**Tests** (en mémoire, comme ceux de `vues_query`) : les nœuds et les comptes de chaque sorte de source ; les lignes
d'un nœud égales aux lignes du même filtre écrit à la main, en SQL et en résiduel ; un choix multiple met une ligne dans
plusieurs nœuds ; un niveau d'une autre cible avec un lien wiki ; l'échappement d'un chemin de nœud et sa relecture ;
un dépôt sur chaque sorte de source (écrit ou refusé) ; `requires` sur une base sans la propriété, avec elle, avec un
autre type.

**Ordre.** 1 : le modèle, `node.*` et la requête (les vues filtrées sur un nœud choisi en mode Source). 2 : l'arbre dans
le visualiseur et l'historique. 3 : les propriétés déclarées. 4 : les dépôts et *Nouvelle note ici*. 5 : l'arbre des
fichiers, les favoris et les liens. 6 : l'import des dossiers intelligents Fibery.
