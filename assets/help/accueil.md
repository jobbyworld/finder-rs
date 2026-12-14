# L’aide du Finder

Ces pages expliquent ce que l’application fait, en quelques lignes chacune. Elles sont dans l’application : l’aide s’ouvre sans réseau, par l’action *Afficher l’aide* (palette ⌘P, ou la touche F1). Les raccourcis sont écrits avec ⌘ : c’est Ctrl sous Windows et Linux.

## Le principe

Quatre parties s’enchaînent : naviguer indexe, l’index remplit la base, la base garde les propriétés, les vues les montrent. Un clic sur une boîte mène à sa section.

```mermaid
flowchart LR
  I["Indexation"] -->|écrit| B[("Base de données")]
  B -->|garde| P["Propriétés"]
  P -->|affichées dans| V["Vues"]
  click I href "help:#indexation"
  click B href "help:#base-de-donnees"
  click P href "help:#proprietes"
  click V href "help:#vues"
```

### Indexation

Ouvrir un dossier l’indexe : le Finder note ses fichiers (nom, taille, dates), lit les métadonnées des PDF et les propriétés des notes Markdown. Les **règles d’indexation** (Réglages ⌘,) tirent aussi des propriétés du rangement : un motif comme `{Client}/{Projet}` fait des noms des dossiers des valeurs. *Indexer le dossier* indexe tout un dossier avec ses sous-dossiers, sans les ouvrir un à un ; l’onglet [Activités](help:panneau-de-droite#activites) montre les indexations en cours. Voir [Index](help:panneau-de-droite#index).

### Base de données

Un seul fichier SQLite, `tags.db`, garde ce que le Finder sait : les fichiers indexés, les étiquettes, les propriétés et leurs valeurs, les favoris. Les fichiers eux-mêmes ne sont pas copiés. L’onglet *Base SQL* du tiroir du bas la lit, et `finder-ctl` l’écrit depuis un terminal.

### Propriétés

Des champs typés (texte, nombre, date, choix, case à cocher…) posés sur un fichier ou un dossier ; la valeur d’un dossier vaut pour ce qu’il contient. Une valeur vient de la saisie dans [Propriétés](help:panneau-de-droite#proprietes), d’une règle d’indexation ou du front matter d’une [note](help:notes). Les [étiquettes](help:barre-laterale#etiquettes) en sont le cas le plus simple.

### Vues

La [liste, l’arbre et les icônes](help:vues-de-fichiers) montrent les propriétés en colonnes ; la [barre de vue](help:barre-de-vue) les filtre, les trie, les groupe en lignes et les colore pour trouver et repérer. Un [fichier .vues](help:vues) prend les fichiers de la base, de plusieurs dossiers, en tableau, calendrier, kanban ou gantt ; une cellule modifiée écrit dans la base.

## La fenêtre

![La fenêtre du Finder et le nom de ses parties](bytes://help/fenetre.svg)

- [Les parties de la fenêtre](help:fenetre) : le nom de chacune, utilisé dans toute l’aide.
- [La barre d’outils](help:barre-d-outils) : la navigation, le nom du dossier, les vues, la recherche, le panneau de droite, le thème et les réglages, et la palette des actions.
- [La barre latérale](help:barre-laterale) : les favoris, les emplacements, les étiquettes.
- [La vue centrale et le dock](help:dock) : les onglets de dossiers, et les onglets du dock que l’on divise et déplace.
- [Le panneau de droite](help:panneau-de-droite) : Aperçu, Actions, Étiquettes, Propriétés ; Récents, Recherche, Index et Activités en onglets d’outils du dock.
- [Le terminal](help:terminal) : le shell (qui peut suivre le dossier), et l’invite Python, dans le tiroir du bas.
- [La barre du bas](help:barre-du-bas) : le chemin et l’état.

## Les fichiers

- [Liste, arbre, icônes](help:vues-de-fichiers) : la sélection, le clavier, le tri, les colonnes.
- [La barre de vue](help:barre-de-vue) : les boutons *Lignes*, *Champs*, *Filtre*, *Tri* et *Couleur* au-dessus de la liste, de l’arbre et des icônes, et les puces de ce qui s’applique.
- [Les filtres et les filtres rapides](help:filtres) : une condition *Où [champ] [opérateur] [valeur]*, son interrupteur, son épingle ; les opérateurs de chaque type et les valeurs comprises.
- [Les notes Markdown](help:notes) : les modes, les propriétés, les liens, les inclusions, l’enregistrement.
- [Les tâches et les mentions](help:taches) : les états des cases, les échéances et priorités, les tâches récurrentes, les blocs `[todo]` et `[mention]`, les `@mentions`.
- [Les PDF](help:pdf) : la visionneuse, sa barre, la recherche.
- [Les fichiers .vues](help:vues) : un fichier qui montre des fichiers de la base en tableau, calendrier, kanban ou gantt.
- [Les conditions avancées (expressions)](help:expressions) : les filtres écrits comme des formules, dans un `.vues`.

## Se repérer

La liste à gauche de la page donne les pages ; un lien bleu ouvre une autre page, au bon chapitre. Les liens vers le web s’ouvrent dans le navigateur.
