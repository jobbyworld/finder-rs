# Les filtres et les filtres rapides

> Résume le § 6.4 *Quick filters and color rules* et le § 10 *The view of a file* de
> `docs/vues-format.md`, et les filtres de `crates/finder-widgets/src/view_bar.rs`. À
> changer avec eux.

Un filtre ne garde que les lignes qui répondent à sa condition. Les vues de fichiers (liste, arbre, icônes) et les
fichiers `.vues` écrivent leurs filtres de la même façon, avec des menus : personne n’a à taper de formule.

## Une condition

Une ligne du menu **Filtre** se lit comme une phrase :

`[interrupteur] Où [champ] [opérateur] [valeur] [épingle] [×]`

- **le champ** : une colonne de la vue (le nom, la date, la taille, une propriété…), choisie dans une liste par
  sections — *Fichier*, puis les groupes des propriétés, et dans un `.vues` *PDF* et *Formules* — avec une recherche ;
- **l’opérateur** : dépend du type du champ (voir [les opérateurs](help:filtres#les-operateurs)) ;
- **la valeur** : tapée, ou cochée dans la liste des valeurs d’un champ à choix (avec une recherche) ;
- **l’interrupteur** allume ou éteint le filtre sans le perdre ;
- **l’épingle** le montre en puce au-dessus de la vue (voir [les filtres épinglés](help:filtres#les-filtres-epingles)) ;
- **×** le supprime.

Les conditions suivantes commencent par *et* : une ligne doit répondre à toutes. *+ Ajouter*, en haut du menu, choisit
le champ d’une nouvelle condition. Une valeur que le champ ne comprend pas (un nombre qui n’en est pas un) est dite en
rouge sous la condition, et la condition ne filtre rien.

## Les filtres épinglés

Un filtre épinglé reste visible comme une **puce** : au-dessus des fichiers dans une vue de fichiers, sous la barre
dans un `.vues`.

- l’interrupteur de la puce l’allume ou l’éteint ;
- un clic sur le texte d’un filtre qui a une valeur n’ouvre **que le réglage de cette valeur** : les cases à cocher
  d’une liste, ou le champ de la valeur, qui prend le curseur (Entrée le ferme). Le champ et l’opérateur se changent
  dans le menu **Filtre** ;
- dans un `.vues`, *+ Filtre* au bout des puces ajoute un filtre épinglé à la vue affichée.

## Les opérateurs

Dans les vues de fichiers :

| Type | Opérateurs |
|---|---|
| texte | contient, ne contient pas, est, n’est pas, est vide, n’est pas vide |
| nombre | est au moins, est au plus, est supérieur à, est inférieur à, est égal à, est différent de, est vide, n’est pas vide |
| date | à partir du, jusqu’au, est le, après le, avant le, est vide, n’est pas vide |
| choix (type, étiquettes, propriété à options) | est l’un de, n’est aucun de, contient, est vide, n’est pas vide |

Dans un `.vues`, en plus : *commence par*, *ne commence pas par*, *finit par* pour un texte ; *est coché*, *n’est pas
coché* pour une case ; *a l’étiquette*, *n’a pas l’étiquette*, *a l’une des étiquettes*, *n’a aucune des étiquettes*
pour les étiquettes (une étiquette compte avec ses enfants : *Client* trouve *Client/Actif*). La casse est ignorée.

## Les valeurs comprises

- **un nombre** : `10`, `2,5`, et une taille avec son unité : `10 Ko`, `1,5 Mo` ;
- **une date**, dans une vue de fichiers : `01/05/2026`, `12 mars`, `hier`, `aujourd’hui`, `lundi`, `lundi dernier`,
  `il y a 2 semaines`, `fin du mois`… ; dans un `.vues` : `2025-01-31`, `31/01/2025`, `aujourd’hui`, `demain`,
  `hier`, `+7`, `-30` (des jours à partir d’aujourd’hui). Une date est un jour entier : *est le 12 mars* garde toute
  la journée ;
- **une liste** (*est l’un de*, *n’est aucun de*) : les cases cochées.

Une comparaison est fausse sur un champ vide : *Taille est au moins 1 Mo* ne garde pas un dossier sans taille.

## Les filtres des en-têtes

Dans la liste et l’arbre, l’entonnoir d’une colonne pose aussi un filtre. Il est montré en puce
(*Taille : 1 Mo – 10 Mo*) et sous *Filtres des en-têtes* dans le menu **Filtre**, où une croix le retire ; il se
change par l’entonnoir. Celui du nom est le champ de recherche.

## Dans un fichier .vues

Le menu **Filtre** d’un `.vues` a deux listes : *Toutes les vues* (les filtres de la cible, `target.quickFilters`) et
*Cette vue* (`quickFilters` de la vue). Sous elles, *Conditions avancées (expressions)* ouvre les filtres écrits comme
des formules : voir [les expressions](help:expressions). Les filtres rapides allumés s’ajoutent (*et*) aux filtres de la
vue ; chaque changement est écrit dans le fichier.

Les **règles de couleur** (bouton **Couleur**) s’écrivent comme les filtres, avec une pastille de couleur à la place de
l’interrupteur : la première règle qui répond donne sa couleur à la ligne, à la carte, à l’événement ou à la barre.
