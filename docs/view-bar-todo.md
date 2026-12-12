# La barre de vue des fichiers : ce qui reste à trancher

La liste et l'arbre ont une barre de vue (`finder_widgets::view_bar`) : des filtres *Où [colonne] [opérateur]
[valeur]* (avec un interrupteur et une épingle), un tri sur plusieurs colonnes, des groupes (la liste) et des règles de
couleur. Elle n'apparaît que si quelque chose s'applique ou si elle est demandée (l'action *Barre de vue*, le clic droit
sur l'en-tête).

## La mémorisation (à approfondir)

Gardés entre deux lancements : l'option « barre affichée » (`Saved::view_bar`) et les filtres de la liste et de
l'arbre, ceux de la barre (avec leur interrupteur et leur épingle) et ceux des entonnoirs de l'en-tête, sauf celui du
nom qui est le champ de recherche (`Saved::view_filters`, `views::SavedFilters`), ceux de l'onglet affiché à la
fermeture. Les critères de tri suivants, le groupement et les couleurs vivent dans l'état de la vue (`ColumnsState`)
jusqu'à la fermeture de l'application, sans être enregistrés.

Recommandation, à discuter avant de l'implémenter :

- **Pas de mémorisation par dossier.** Un dossier qui se présente autrement qu'un autre, sans que rien ne le signale,
  rend l'application difficile à comprendre. Le besoin d'une présentation propre à un dossier existe déjà sous une forme
  explicite et visible : un fichier `.vues` posé dans ce dossier (requête, colonnes, filtres, tri, couleurs, groupes).
- **Une mémorisation globale, par type de vue (liste, arbre)**, comme les largeurs et les colonnes masquées :
  - gardés entre deux lancements : le tri suivant, le groupement, les règles de couleur, les filtres épinglés (éteints
    ou non) ;
  - les filtres non épinglés sont gardés aussi (demandé) : un filtre oublié masque des fichiers à la session suivante,
    la puce sous l'en-tête le signale.
- **Un pont vers les `.vues`** : fait (2026-12-12). L'action « Enregistrer comme vue… » écrit un `.vues` du dossier
  avec les colonnes, le tri, le groupement, les filtres et les couleurs de la barre (`finder_notes::vues_from_bar`).
  Reste : un filtre sur *Type* n'a pas de champ dans un `.vues` (il est écrit en commentaire).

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
