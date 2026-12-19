# Les fichiers .vues

> Résume les § 1, 2, 6, 7 et 10 de `docs/vues-format.md` (le fichier, la cible, les vues, les groupes, la barre). À
> changer avec lui.

Un fichier `.vues` montre des fichiers et des dossiers **connus de la base du Finder** sous plusieurs vues : un tableau, un calendrier, un kanban, un gantt. Il ne copie rien : il dit quels fichiers prendre et comment les montrer. Une modification (une cellule, une carte déplacée) écrit dans la base, jamais dans les fichiers montrés.

## Créer un .vues

L’action *Créer une vue (.vues)* écrit `Vues.vues` dans le dossier sélectionné (ou le dossier affiché) : un tableau, un calendrier et un kanban des fichiers de ce dossier, à corriger. Le fichier s’ouvre dans le visualiseur, en mode *Vue* ; le mode *Source* montre le YAML et ses erreurs.

## La cible

La cible dit quels fichiers sont des lignes : les dossiers racines (`.` est le dossier du `.vues`), fichiers, dossiers ou les deux, avec ou sans les sous-dossiers, et des filtres communs à toutes les vues. Elle se règle dans le menu **…**, *Cible (dossiers, type, limite)*.

La cible ne voit que ce que l’index connaît : un dossier jamais visité ni indexé n’a pas de lignes. L’action *Indexer le dossier* l’ajoute à l’index.

## Les vues

Une vue par onglet ; *+* ajoute un tableau, un onglet se déplace en le glissant.

- **Tableau** : une colonne par champ. Une cellule d’une propriété se modifie sur place (texte, nombre, case, date, choix) ; un clic sur un titre trie ; la ligne du bas donne un résumé par colonne (somme, moyenne, nombre…).
- **Calendrier** : un événement par fichier, au jour d’un champ date (et jusqu’à un autre) ; en mois, semaine ou agenda. Glisser un événement change sa date quand c’est une propriété.
- **Kanban** : une colonne par option d’une propriété à choix, ou par étiquette enfant d’une étiquette. Glisser une carte dans une autre colonne écrit la valeur.
- **Gantt** : une barre par fichier, d’une date à une autre ; glisser la barre la déplace, son bout droit change la fin.

## La barre d’une vue

De gauche à droite :

| | |
|---|---|
| *Rechercher dans la vue…* | garde les lignes dont le nom ou un champ montré contient le texte (pas écrit dans le fichier) |
| **Lignes** / **Cartes** / **Événements** / **Barres** | les réglages du type de la vue (le champ des dates, des colonnes…) et *Grouper par* |
| **Champs** | un interrupteur par champ montré, dans leur ordre (glissés par leur poignée), et le titre |
| **Filtre** | les [filtres rapides](help:filtres#dans-un-fichier-vues) et les [conditions avancées](help:expressions) |
| **Tri** | les critères de tri |
| **Couleur** | les règles de couleur |
| **…** | la vue (nom, type, limite, dupliquer, supprimer), la cible, les formules |

Les champs se choisissent dans des listes **par sections** — *Fichier*, les groupes des propriétés, *PDF*, *Formules* — avec une recherche. Sous la barre, les [filtres épinglés](help:filtres#les-filtres-epingles) sont des puces.

## Les groupes

*Grouper par* sépare les lignes par la valeur d’un champ : des groupes repliables dans un tableau et un gantt, une bande par groupe dans un kanban, une couleur par groupe dans un calendrier (avec une légende pour en masquer). Les lignes sans valeur forment le groupe *(vide)*, toujours dernier.

## Les dossiers intelligents

Avec la clé `folders`, un `.vues` montre à gauche de ses onglets un **arbre de dossiers virtuels** : chaque niveau
découpe les lignes par une valeur — les options d’un choix (`source: meta.Statut`), les valeurs d’un champ, les mois
d’une date (`bucket: month`), les étiquettes enfants (`source: tags.children("Client")`), les sous-dossiers
(`source: folders`) ou les fiches d’un autre dossier (`source: { target: … }` avec un `match`, par exemple
`meta.Responsable == node.title`). Un clic sur un nœud montre les vues **sur ses seules lignes** ; le chemin au-dessus
des onglets revient à un nœud parent. Le nombre de lignes suit chaque nœud ; les lignes qui n’entrent dans aucun nœud
sont dans *Sans valeur*. Le bord de l’arbre se glisse pour lui donner plus de place. Exemples : `samples/Dossiers
intelligents/` ; le format : `docs/vues-smartfolders.md`.

## Si quelque chose ne va pas

- un YAML qui ne se lit pas : le fichier est montré en texte avec l’erreur et sa ligne ;
- une expression qui ne se lit pas : ce filtre est ignoré et dit en rouge, les autres s’appliquent ;
- un champ inconnu : des valeurs vides, la colonne dit *propriété inconnue* ;
- un calendrier sans date, un kanban sans colonne : l’onglet dit ce qui manque et propose de le choisir.
