# Le terminal

> Résume `finder-rs/src/terminals.rs`, `finder-rs/src/terminal_profiles.rs`, `finder-rs/src/app/terminal_ui.rs` et `crates/finder-terminal`. À changer avec eux.

Le Finder ouvre des **terminaux** dans des onglets du dock (voir [le dock](help:dock)) : un vrai shell (zsh, bash, PowerShell…), une invite Python ou tout autre programme, dessiné dans la fenêtre. Ils n’existent que si l’application est construite avec le terminal.

## Ouvrir un terminal

- l’action **Ouvrir un terminal** de la [palette](help:barre-d-outils#la-palette-des-actions) fait glisser une page, comme *Nouvelle note* : la liste des terminaux configurés, ↑ ↓ pour choisir, Entrée pour ouvrir, ← pour revenir. La dernière ligne, *Configurer les terminaux…*, ouvre les réglages ;
- ⌘T ouvre directement le **premier** terminal de la liste ;
- le **+** d’une barre d’onglets (les dossiers, les terminaux) ouvre un terminal dans cette barre, ou un nouvel onglet de dossier ;
- on peut en ouvrir autant qu’on veut, du même terminal ou de plusieurs. La croix de son onglet le ferme et arrête son programme.

Les onglets de terminaux ouverts sont rouverts au lancement suivant, dans le dossier où ils étaient.

## Configurer les terminaux

*Réglages › Terminal* liste les terminaux, chacun dans une carte :

- **Nom** : le titre de son onglet et de la palette ;
- **Commande** : le programme lancé (vide : le shell de l’utilisateur) ;
- **Arguments** : séparés par des espaces, `"entre guillemets"` pour un argument qui en contient ;
- **Démarrer dans le dossier courant** : coché, il s’ouvre dans le dossier affiché ; sinon dans le dossier personnel ;
- **Position** : où son onglet s’ouvre par défaut, dans le *Tiroir du bas*, dans la *Vue centrale* (à côté des dossiers) ou *À droite* (avec les onglets d’outils). Le + d’une barre l’ouvre dans cette barre.

Les flèches ↑ ↓ changent l’ordre (le premier est celui de ⌘T), *Ouvrir* le lance, la corbeille le retire, *Ajouter un terminal* en crée un. Au départ il y a *Shell* et, si l’application l’a, *Python* (le Python le plus récent trouvé sur la machine, avec `-q`) ; *Rétablir Shell et Python* les remet s’ils ont été retirés. La même page règle l’opacité du terminal ; sa police et sa taille sont dans *Polices*.

## Le terminal au premier plan

Quand un terminal a le focus (un clic dans son onglet), la [barre d’outils](help:barre-d-outils) montre son nom et son dossier, et trois boutons : **suivre le dossier du Finder**, **cd ici** et **redémarrer**. La [barre du bas](help:barre-du-bas) montre son dossier (un clic sur un dossier du chemin y fait un `cd`) et l’état du programme (en cours, terminé avec son code).

- un terminal s’ouvre dans son dossier puis **reste où il est** quand on navigue. *Suivre le dossier du Finder (oui/non)* le fait suivre : à chaque changement de dossier, il y fait un `cd` ;
- *cd ici : aller au dossier affiché* fait le `cd` une fois ;
- *Redémarrer le terminal* relance son programme ; un programme terminé se relance aussi par Entrée ;
- *Ouvrir avec le terminal système* ouvre l’application Terminal du système sur le dossier.

Ces actions agissent sur le terminal au premier plan, sinon sur le dernier qui l’a été.

## Taper, copier, coller

Quand le terminal a le focus, les touches vont au programme : les raccourcis du Finder ne se déclenchent pas.

- la souris **sélectionne** du texte (un double clic un mot, un triple clic la ligne) ; ⌘C copie la sélection (Ctrl+C sous Windows et Linux quand il y a une sélection, sinon Ctrl+C interrompt la commande) ; ⌘V ou Ctrl+V colle ;
- la molette remonte l’**historique** (10 000 lignes) ;
- un programme qui lit la souris (un éditeur, `htop`) la reçoit ; ⇧ tenue la garde pour la sélection.

Les couleurs suivent le thème clair ou sombre, et la feuille de style peut les donner (section `"app"`, clé `terminal`). Une police Nerd Font installée est prise pour les icônes des invites.
