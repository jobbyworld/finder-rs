# La barre d’outils

> Résume `finder-rs/src/app/bars.rs` (`toolbar`, `folder_name`) et les actions de `finder-rs/src/actions.rs`. À
> changer avec eux.

La bande en haut de la fenêtre (voir [les parties de la fenêtre](help:fenetre)). Ses boutons sont groupés ; le pointeur posé sur un bouton dit ce qu’il fait et son raccourci. Les raccourcis sont écrits avec ⌘ : c’est Ctrl sous Windows et Linux.

## À gauche

- **La barre latérale** : quand elle est masquée, son bouton est ici (⌘B) ; ouverte, il est dans la barre latérale. Voir [la barre latérale](help:barre-laterale).
- **Précédent / Suivant** (⌘← / ⌘→) : l’historique, comme dans un navigateur. Un arrêt de l’historique est un dossier, et le fichier ouvert dans la visionneuse avec son mode et son défilement. Les boutons latéraux de la souris font la même chose.
- **Dossier parent** (⌘↑) ; quand un fichier est ouvert, ce bouton devient **Revenir au dossier** (⌘↑ ou Échap) et ferme le fichier.
- **Ouvrir avec l’app système** : un fichier dans son application par défaut, un dossier dans le Finder ou l’Explorateur.
- **Le nom du dossier** (ou du fichier ouvert), avec son icône : un clic montre ses dossiers parents, pour y aller ; le clic droit sur l’un d’eux offre *Ouvrir* et *Copier le chemin*. L’espace libre de la bande déplace la fenêtre.

## À droite

- **Les modes d’un fichier** ouvert, seulement pour une note ou un `.vues` (des icônes) : *Édition* et *Source* pour une note, *Vue* et *Source* pour un `.vues`. Voir [les notes](help:notes#les-modes).
- **Arbre, Liste, Icônes** (⌘1, ⌘2, ⌘3) : la façon de montrer le dossier. Voir [les vues de fichiers](help:vues-de-fichiers). Ces boutons sont masqués quand un fichier est ouvert : ses modes prennent leur place.
- **Rechercher** : ne garde dans la vue que les éléments dont le nom contient le texte ; Échap l’efface. Les recherches plus fines sont dans [le panneau de droite](help:panneau-de-droite#recherche).
- **Volets** (⌘J) : montre ou masque le [panneau de droite](help:panneau-de-droite), et lui seul. Son **clic droit** coche les sections du panneau (Aperçu, Actions, Étiquettes, Propriétés) et propose *Réinitialiser la disposition*.
- **Thème** (le soleil, la lune) : son menu choisit le thème, montre ou masque chaque **onglet du dock** (un œil ouvert pour un onglet affiché, fermé pour un onglet retiré : Base SQL, Activités, Récents, Index, Recherche, Aide ; le menu reste ouvert pour en changer plusieurs), et ouvre les *Réglages…* (⌘,) et l’*Aide* (F1). Les terminaux n’y sont pas : ils s’ouvrent par l’action *Ouvrir un terminal* (⌘T) ou le + d’une barre d’onglets.

La barre suit l’onglet qui a le focus. Quand c’est un **terminal**, elle montre son nom et son dossier, et à droite trois boutons : suivre le dossier du Finder, *cd ici*, redémarrer (voir [le terminal](help:terminal#le-terminal-au-premier-plan)). Quand c’est l’**aide**, la page lue. Quand tous les onglets sont fermés, *Aucun onglet*.

Quand la fenêtre est étroite, le champ de recherche puis les boutons de vue se retirent pour laisser la place au nom.

## La palette des actions

⌘P, la barre d’espace (quand rien n’est en cours de saisie) ou le **clic droit** sur un fichier ouvrent la palette : un champ qui cherche parmi les actions possibles maintenant (ouvrir, renommer, copier, créer une note, indexer…), avec leurs raccourcis. ↑ ↓ choisissent, Entrée lance, Échap ferme. L’entrée *Étiquettes* (ou → quand le champ est vide) fait glisser la page des étiquettes : une case par étiquette pour la sélection, Espace coche, ← revient. *Nouvelle note* et *Ouvrir un terminal* font glisser leur page de la même façon (les modèles, les [terminaux](help:terminal#ouvrir-un-terminal)). Le clic droit n’a pas d’autre menu : la palette en tient lieu.

La même palette est la section *Actions* du [panneau de droite](help:panneau-de-droite).
