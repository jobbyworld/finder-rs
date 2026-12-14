# La barre de vue

> Résume `crates/finder-widgets/src/view_bar.rs` (la barre et ses menus) et
> `docs/view-bar-todo.md` (ce qui est gardé entre deux lancements). À changer avec eux.

La liste, l’arbre et la vue en icônes ont une **barre de vue** : une bande au-dessus des fichiers qui montre et règle ce que l’en-tête des colonnes ne montre pas (les filtres, le tri sur plusieurs colonnes, les groupes, les couleurs).

## Quand elle apparaît

- **Rien ne s’applique** et la barre n’est pas demandée : pas de bande, l’en-tête fait ce qu’il fait (un clic trie, l’entonnoir filtre, le clic droit ouvre les colonnes).
- **Quelque chose s’applique** (un filtre, un second critère de tri, un groupe, une couleur) ou un filtre est épinglé : une bande mince montre chaque chose comme une [puce](help:barre-de-vue#les-puces). Elle part quand plus rien ne s’applique.
- **La barre est demandée** : l’action *Barre de vue (filtres, tri, couleurs)* de la palette, ou *Afficher la barre de vue* dans le menu du clic droit sur l’en-tête. Les boutons sont alors à droite, et une croix au bout la masque. Ce choix est gardé entre deux lancements.

## Les boutons

De gauche à droite :

| Bouton | Ce qu’il ouvre |
|---|---|
| **Lignes** (la liste) | *Grouper par* : le type, la date de modification, ou une propriété à choix ; *Masquer les sans valeur* |
| **Champs** | les colonnes : un œil pour montrer ou masquer, une épingle pour fixer à gauche puis à droite, une poignée pour changer l’ordre |
| **Filtre** | les [filtres](help:filtres) de la vue, puis les filtres posés par les entonnoirs des en-têtes |
| **Tri** | *Par* une colonne, *puis par* d’autres, chacune croissante ou décroissante |
| **Couleur** | les règles de couleur : *Si [champ] [opérateur] [valeur]*, une pastille de couleur par règle |

Un bouton dont quelque chose s’applique est dans la couleur d’accent, avec un point.

Les colonnes se choisissent dans des listes **par sections** — *Fichier* (nom, date, taille, type, étiquettes, dernière ouverture), puis les groupes des propriétés (*Divers* pour celles sans groupe) — avec un champ *Chercher une colonne…* en tête.

## La vue en icônes

La vue en icônes a la barre elle aussi, avec **Filtre**, **Tri** et **Couleur** seulement : elle n’a pas de colonnes à montrer (*Champs*) et elle a ses propres groupes (*Lignes*). Elle filtre, trie et colore par les mêmes champs que la liste. Une règle de couleur teinte la tuile de l’icône.

## Les puces

Chaque chose qui s’applique est une puce, à gauche de la bande : *Groupé par type*, *Taille est au moins 1 Mo*, *Type ↑, Nom ↑*, *Couleur : 2 règles*…

- un clic sur la puce ouvre le menu qui la règle (*Lignes*, *Filtre*, *Tri*, *Couleur*) ;
- une croix apparaît sous le pointeur : elle retire ce que la puce montre ;
- un filtre **épinglé** a un petit interrupteur à gauche qui l’allume ou l’éteint (éteint, il est gris), et un clic sur son texte n’ouvre **que le réglage de sa valeur** : les cases d’une liste, ou le champ de la valeur, prêt à être tapé (Entrée le ferme). Voir [les filtres épinglés](help:filtres#les-filtres-epingles).

## Le menu Champs de l’en-tête

Les colonnes viennent du fichier (nom, date, taille, type, étiquettes, dernière ouverture), des propriétés (une section par groupe) et, dans la section **PDF**, de ce que l’indexation a lu des PDF : *Pages*, *Titre PDF*, *Auteur PDF*, *Sujet PDF*, *Mots-clés PDF*, *Créé avec (PDF)*, *Producteur PDF*, *Version PDF*, *Création PDF* et *Modification PDF* (vides pour un autre fichier ou un PDF pas encore indexé). Elles se trient et se filtrent comme les autres.

Le clic droit sur l’en-tête ouvre le même réglage des colonnes que le bouton **Champs**. En bas :

- *Grouper par…* (la liste seulement : l’arbre ne groupe pas) ;
- *Filtrer…*, *Trier par plusieurs colonnes…* et *Colorer…*, **seulement quand la barre est masquée** : barre affichée, ses boutons font la même chose ;
- *Afficher la barre de vue* ou *Masquer la barre de vue*.

## Ce qui est gardé

Gardés entre deux lancements : la barre affichée ou non, les filtres de la liste, de l’arbre et des icônes (ceux de la barre avec leur interrupteur et leur épingle, et ceux des entonnoirs, sauf celui du nom qui est le champ de recherche). Le tri suivant, le groupement et les couleurs durent jusqu’à la fermeture de l’application.

Un dossier qui doit toujours se présenter d’une façon a sa place dans un [fichier .vues](help:vues).

## Enregistrer comme vue

L’action **Enregistrer comme vue…** (palette, ⌘P) écrit la liste ou l’arbre tel qu’il est montré dans un fichier `.vues` du dossier (*Vue liste.vues*, *Vue arbre.vues*), dont le nom se tape aussitôt. Le fichier a une vue en tableau avec :

- les colonnes affichées, dans leur ordre, avec leurs largeurs et les colonnes épinglées à gauche ;
- le tri (la clé principale puis les suivantes) et le groupement ;
- les filtres de la barre, avec leur interrupteur et leur épingle, et ceux des entonnoirs (sauf le nom, qui est le champ de recherche) ;
- les règles de couleur.

La liste prend les éléments du dossier seul, l’arbre ceux des sous-dossiers aussi. Une valeur est écrite comme le `.vues` la lit : *1,5 Mo* devient un nombre d’octets, *lundi* une date, une étiquette son chemin dans l’arbre. Un filtre sur la colonne **Type** n’a pas d’équivalent dans un `.vues` : il est noté en commentaire dans le fichier et signalé ; pour le tri, le groupement et les colonnes, *Type* devient l’extension.

