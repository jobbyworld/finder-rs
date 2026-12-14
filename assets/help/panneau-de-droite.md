# Le panneau de droite

> Résume `finder-rs/src/sidepanel.rs` (les sections), `app/preview.rs` (Aperçu), `tagsui.rs` (Étiquettes, Récents),
> `metaui.rs` (Propriétés), `search.rs` (Recherche), `indexsearch.rs` (Index) et `activity_pane` de `dock.rs`. À
> changer avec eux.

À droite du [dock](help:dock), une colonne de **sections** qui se replient, sur la sélection : Aperçu, Actions, Étiquettes, Propriétés. Récents, Recherche, Index et Activités sont des onglets d’outils du dock (plus bas). **Volets** (⌘J), dans la [barre d’outils](help:barre-d-outils#a-droite), la montre ou la masque ; le clic droit sur ce bouton coche les sections présentes et propose *Réinitialiser la disposition*.

## Les sections

- un **clic** sur le titre d’une section fermée l’ouvre et ferme les autres ; sur une section ouverte, la replie ;
- **⇧ + clic** ouvre ou replie celle-ci seulement, les autres restent comme elles sont ;
- l’**épingle**, au bout du titre, met la section en haut et la garde toujours ouverte ;
- un titre se **glisse** pour changer l’ordre ; la poignée sous une section ouverte change sa hauteur ;
- le bord gauche du panneau se tire pour sa largeur.

Les sections, leur ordre, leur hauteur et la largeur sont gardés entre deux lancements.

## Aperçu

Le fichier sélectionné quand c’est un PDF (sa première page), une note Markdown (rendue, sans ses propriétés) ou une image. Sa hauteur se règle avec la poignée sous la section et reste mémorisée. Sans rien à montrer (aucune sélection, plusieurs éléments, un dossier, un autre type de fichier, le fichier déjà ouvert dans la visionneuse), la section disparaît. Le nom, la taille et les dates sont dans [Propriétés](help:#proprietes).

## Actions

La [palette des actions](help:barre-d-outils#la-palette-des-actions), toujours ouverte : un champ de recherche, les actions possibles avec leurs raccourcis, et la page des étiquettes.

## Étiquettes

Pour mettre des étiquettes sur la sélection : un champ *Chercher ou créer un tag* (un chemin `Travail/Facture` crée l’étiquette sous sa parente ; Entrée pose la première trouvée, ou crée celle tapée), puis l’arbre des étiquettes avec une case chacune : cochée si tous les éléments sélectionnés l’ont, vide si aucun, mixte si certains. Une étiquette posée sur un dossier vaut pour ce qu’il contient. L’arbre se range comme celui de la [barre latérale](help:barre-laterale#etiquettes) ; la pastille de couleur change sa couleur.

## Propriétés

Les **méta-propriétés** de l’élément sélectionné (ou du dossier affiché, ou du fichier ouvert quand rien n’est sélectionné). Sous son icône et son nom, un champ *Filtrer* et deux menus d’icônes : l’ordre (*Par groupe* ou *De A à Z*) et les propriétés listées (*Toutes*, *Renseignées*, *Du markdown*). Le premier groupe, **Système**, donne le *Nom*, l’*Extension*, la *Taille* et les dates de création, de modification et d’ouverture : *Nom* et *Extension* se tapent, **Entrée renomme** l’élément (Échap annule) ; un nom vide, un séparateur ou le nom d’un autre élément du dossier sont refusés. Pour un PDF déjà lu par l’indexation, un groupe **PDF**, en lecture seule, suit : les *Pages*, le titre, l’auteur, le sujet, les mots-clés, les logiciels qui l’ont créé, la version, les dates que le document donne, s’il est chiffré, les droits qu’il refuse (impression, copie…) et l’erreur de lecture s’il y en a une ; seules les lignes renseignées sont listées. Puis une ligne par propriété, avec l’éditeur de son type (texte, texte long, nombre, date, case, liste d’options, formule). Plusieurs éléments sélectionnés : une valeur commune pour tous. Une valeur posée sur un dossier vaut pour ce qu’il contient, en italique, *hérité de …*, sauf une valeur propre. Une marque à droite du nom dit d’où vient la valeur : écrite dans le fichier (une note), gardée dans la base, héritée d’un dossier, un résumé du dossier ou calculée par une formule.

La gestion des définitions et les règles d’indexation sont des pages des **Réglages** (⌘,) :

- *Propriétés* : les définitions (nom, type, description, groupe, options d’une liste, partage des options), avec *Chercher ou créer une propriété…* ; une propriété se glisse dans un autre groupe ;
- *Règles d’indexation* : des motifs de chemins qui remplissent des propriétés à partir des noms des dossiers, avec un aperçu de ce qu’ils remplissent.

Les propriétés sont aussi des colonnes de la [liste](help:vues-de-fichiers#la-liste) et des champs `meta.*` des [fichiers .vues](help:vues).

## Onglets du dock : Récents, Recherche, Index, Activités

Ces quatre outils s’ouvrent en **onglets d’outils** du dock, à droite de la vue centrale, par les actions *Afficher les récents*, *Afficher la recherche*, *Afficher l’index* et *Afficher les activités* (palette ⌘P), ou par leur œil dans le menu du bouton du thème. Leur croix les ferme ; l’action les rouvre. Comme tout onglet, on peut les glisser ailleurs dans le dock.

### Récents

Les éléments ouverts en dernier, les plus récents en haut, en cartes ; *Charger plus* au bout.

### Recherche

Une recherche sur le disque, dans le dossier affiché et ses sous-dossiers : *Nom contient…* (casse et accents ignorés), les types (Dossiers, Images, PDF, Documents, Audio, Vidéos, Archives, Code, Autres), la taille minimale et maximale, *Modifié depuis (jours)*, le nombre de pages d’un PDF, *Inclure les fichiers cachés*. Les résultats arrivent pendant la recherche ; *Arrêter* l’interrompt.

### Index

Une recherche dans la **base du Finder** (ce qui a été visité ou indexé), immédiate : le nom, les critères des PDF (*Critères PDF* : titre, auteur, sujet, créateur, pages, dates, chiffré, droits…) et les propriétés (*+ Ajouter un critère*). *Tout l’index* cherche partout, sinon dans le dossier affiché. *Indexer « … »* enregistre le dossier et ses PDF dans l’index ; une ligne dit combien d’éléments et de PDF l’index connaît.

### Activités

De haut en bas :

- **L’indexation en cours** : sa progression, le dossier lu, et une croix pour l’annuler.
- **Épinglés** : les dossiers (ou fichiers) surveillés même quand aucune vue ne les affiche, gardés d’un lancement à l’autre. L’épingle les désépingle (ils restent surveillés tant qu’une vue les affiche), la croix arrête aussitôt de les surveiller. Une épingle ne surveille que le premier niveau du dossier ; le bouton de l’arbre surveille aussi **tous ses sous-dossiers** (« et ses sous-dossiers » sur la ligne ; gardé d’un lancement à l’autre). Sur une grande arborescence partagée, le journal reçoit alors beaucoup plus de lignes. On épingle un dossier par l’épingle de sa ligne dans *Surveillés par les vues*, ou par l’action *Épingler la surveillance* (la sélection, sinon le dossier affiché).
- **Lecteurs réseau** : au démarrage, puis chaque minute, chaque épingle est vérifiée sans bloquer la fenêtre. Un lecteur réseau absent garde son épingle avec un avertissement : *le suivi ne peut pas être effectué* (aussi dans une fenêtre d’avis et dans le journal) ; *Réessayer* le vérifie de suite, et le suivi reprend tout seul quand il revient.
- **Surveillés par les vues** (replié) : les dossiers que les vues affichent ; ils ne sont plus surveillés quelques secondes après qu’aucune vue ne les montre.
- **Le journal** : les changements vus sur le disque (*Créé*, *Modifié*, *Renommé* avec l’ancien et le nouveau nom, *Supprimé*), les indexations, les règles des propriétés et les alertes, du plus récent au plus ancien, sous le titre de leur jour. Les écritures répétées d’un même fichier en deux secondes ne font qu’une ligne (« ×3 »). Les filtres *Tout*, *Fichiers*, *Indexation*, *Alertes* et le champ de texte choisissent les lignes ; la corbeille vide le journal.

Un clic sur une ligne ouvre ce qu’elle montre : un dossier dans la vue, un fichier que le Finder sait afficher (note, PDF, image, texte) directement dans sa prévisualisation, un autre fichier sélectionné dans son dossier.
