# Le terminal

> Résume `finder-rs/src/terminals.rs` et `crates/finder-terminal`. À changer avec eux.

Le Finder a un **terminal** dans un onglet du tiroir du bas (voir [le dock](help:dock)), sous la vue centrale : un vrai shell (zsh, bash, PowerShell…), dessiné dans la fenêtre. L’action *Terminal* (⌘T) ou son œil dans le menu du bouton du thème l’affiche ou le retire. Il n’existe que si l’application est construite avec le terminal.

## Le shell

- il s’ouvre dans le dossier affiché, puis **reste où il est** quand on navigue. L’action *Suivre le dossier du Finder (oui/non)* le fait suivre : à chaque changement de dossier, le shell y fait un `cd` (jusqu’à la fermeture de l’application) ;
- *cd ici : aller au dossier affiché* fait le `cd` une fois, même sans le suivi ;
- *Redémarrer le shell* en ouvre un nouveau dans le dossier affiché ;
- *Ouvrir avec le terminal système* ouvre l’application Terminal du système sur le dossier.

Ces actions sont dans la [palette](help:barre-d-outils#la-palette-des-actions).

## Taper, copier, coller

Quand le terminal a le focus (un clic dedans), les touches vont au shell : les raccourcis du Finder ne se déclenchent pas.

- la souris **sélectionne** du texte (un double clic un mot, un triple clic la ligne) ; ⌘C copie la sélection (Ctrl+C sous Windows et Linux quand il y a une sélection, sinon Ctrl+C interrompt la commande) ; ⌘V ou Ctrl+V colle ;
- la molette remonte l’**historique** (10 000 lignes) ;
- un programme qui lit la souris (un éditeur, `htop`) la reçoit ; ⇧ tenue la garde pour la sélection.

Les couleurs suivent le thème clair ou sombre, et la feuille de style peut les donner (section `"app"`, clé `terminal`). Une police Nerd Font installée est prise pour les icônes des invites.

## Python

Si l’application est construite avec Python, un second onglet **Python** ouvre l’invite du Python le plus récent trouvé sur la machine (depuis 3.13 l’invite a des couleurs). *Redémarrer Python* en lance une nouvelle. Ce n’est pas un Python intégré : c’est celui du système.
