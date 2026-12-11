# La barre de vue des fichiers : ce qui reste à trancher

La liste et l'arbre ont une barre de vue (`finder_widgets::view_bar`) : des filtres *Où [colonne] [opérateur]
[valeur]* (avec un interrupteur et une épingle), un tri sur plusieurs colonnes, des groupes (la liste) et des règles de
couleur. Elle n'apparaît que si quelque chose s'applique ou si elle est demandée (l'action *Barre de vue*, le clic droit
sur l'en-tête).

## La mémorisation (à approfondir)

Aujourd'hui, seule l'option « barre affichée » est gardée entre deux lancements (`Saved::view_bar`). Les filtres, les
critères de tri suivants, le groupement et les couleurs vivent dans l'état de la vue (`ColumnsState`) jusqu'à la
fermeture de l'application, sans être enregistrés.

Recommandation, à discuter avant de l'implémenter :

- **Pas de mémorisation par dossier.** Un dossier qui se présente autrement qu'un autre, sans que rien ne le signale,
  rend l'application difficile à comprendre. Le besoin d'une présentation propre à un dossier existe déjà sous une forme
  explicite et visible : un fichier `.vues` posé dans ce dossier (requête, colonnes, filtres, tri, couleurs, groupes).
- **Une mémorisation globale, par type de vue (liste, arbre)**, comme les largeurs et les colonnes masquées :
  - gardés entre deux lancements : le tri suivant, le groupement, les règles de couleur, les filtres épinglés (éteints
    ou non) ;
  - temporaires : les filtres non épinglés. Un filtre oublié et gardé masquerait des fichiers à la session suivante ;
    l'épingle dit « je veux le retrouver ».
- **Un pont vers les `.vues`** : une action « Enregistrer comme vue… » qui écrit un `.vues` du dossier avec les
  filtres, le tri et les couleurs de la barre (les opérateurs de `view_bar::Op` ont leur pendant dans
  `finder_notes::vues_rules`).

Questions ouvertes :

- Les onglets partagent-ils l'état de la barre, ou chaque onglet a-t-il le sien (aujourd'hui : celui de la vue) ?
- Un filtre épinglé reste-t-il quand on change de dossier (aujourd'hui : oui, il suit la vue) ? Le titre de l'onglet
  ou la barre de chemin devraient-ils signaler qu'un filtre cache des fichiers ?
- Les filtres des entonnoirs de l'en-tête et ceux de la barre : faut-il les fondre en un seul modèle (les entonnoirs
  écriraient des conditions de la barre) ?

## Le menu d'une puce de filtre (à faire)

Aujourd'hui un clic sur une puce de filtre ouvre le menu *Filtre* entier (toutes les conditions). Pour un filtre
épinglé, on pourra le remplacer par un petit menu d'édition propre au type de la colonne, qui ne touche que ce filtre :

- **liste** (une colonne de choix, une méta-propriété à options) : les options à cocher, avec une recherche, et
  l'opérateur (*est l'un de*, *n'est aucun de*, *est vide*…) ;
- **texte** : l'opérateur (*contient*, *est*…) et un champ de saisie qui filtre pendant la frappe ;
- **date** : l'opérateur (*à partir du*, *avant le*, *est le*…) et la date (saisie libre ou raccourcis : aujourd'hui,
  cette semaine, ce mois) ;
- **nombre** : l'opérateur et la valeur (avec les unités : 10 Ko, 1,5 Mo).

L'interrupteur, l'épingle et la suppression restent sur la puce ; le menu *Filtre* de la barre garde la vue
d'ensemble de toutes les conditions.
