# Les notes Markdown

> Résume `finder-rs/src/notes.rs` (l’écriture gardée), `finder-rs/src/viewer.rs` (les modes), `crates/finder-notes/src/note_view.rs`
> et `crates/finder-notes/src/embed.rs` (liens et inclusions). À changer avec eux.

Un fichier `.md` s’ouvre dans la visionneuse, à la place de la liste du dossier, comme une note d’Obsidian : le texte mis en forme, avec ses propriétés dans le [panneau de droite](help:panneau-de-droite#proprietes). Échap, Retour arrière (hors saisie) ou le bouton **Revenir au dossier** (↑) de la barre d’outils reviennent au dossier.

## Les modes

Deux boutons, à droite de la [barre d’outils](help:barre-d-outils#a-droite) :

- **Édition** : le texte mis en forme, que l’on tape directement (les titres, les listes, les tableaux, le code et les diagrammes mermaid se dessinent) ;
- **Source** : le Markdown brut, avec son en-tête YAML.

Le mode est gardé dans l’historique : Précédent revient à la note dans le mode et au défilement où elle était.

## Les propriétés

Les propriétés de la note sont celles du panneau de droite, qui montre l’en-tête YAML (`---` … `---`) avec les autres propriétés. Le bloc *Propriétés* en tête de la note est un réglage (*Réglages › Notes › Bloc Propriétés dans la note*, désactivé par défaut) ; il se montre quand même si le panneau de droite est masqué. Il a une ligne par propriété, avec son type (*Texte*, *Nombre*, *Case à cocher*, *Date*, *Date et heure*, *Liste*, *Étiquettes*, *Alias*). *Ajouter une propriété* en crée une ; le menu d’une propriété la renomme, change son type ou la supprime. Un en-tête mal fermé n’est pas touché : la note dit de le corriger dans le mode Source.

## Les liens

- `[[Autre note]]`, `[[Autre note#Titre]]`, `[[Autre note|texte]]` : un clic ouvre la note, au titre s’il est donné. La note est trouvée par la base du Finder, pas en parcourant le disque ;
- un lien vers une note qui **n’existe pas** demande *Créer la note « … » ?*, avec le dossier où elle sera créée ;
- `[texte](autre.md#partie)` : un fichier à côté de la note ;
- un lien web s’ouvre dans le navigateur.

## Les inclusions

`![[Autre note]]` montre l’autre note **dans** celle-ci, dans un cadre avec son titre (un clic sur le titre l’ouvre) ; `![[Autre note#Titre]]` une seule section, `![[image.png|300]]` une image (300 points de large), `![[Vue.vues]]` une [vue](help:vues) ; un PDF inclus est un lien vers le fichier. Le contenu inclus se lit seulement : il se modifie dans sa propre note. Une note incluse qui manque, ou qui s’inclut elle-même, est dite dans son cadre. Un changement de la note incluse sur le disque se voit après un instant.

## L’enregistrement

Rien n’est à enregistrer à la main : ce qui est tapé est écrit un instant après la dernière frappe, et quand la note est quittée. Le Finder écrit avec prudence :

- rien n’est écrit si le texte est vide ou si l’en-tête n’est pas fermé ;
- l’écriture remplace le fichier d’un coup (jamais un fichier à moitié écrit) ;
- si **le fichier a changé sur le disque** pendant la saisie (un autre programme, une synchronisation), rien n’est écrasé : la note dit *Le fichier a changé sur le disque* et propose **Écraser avec ma saisie** ou **Recharger le fichier** ;
- une saisie qui ne peut pas être écrite quand la note est quittée est gardée à côté, dans `<nom> (saisie non enregistrée HHMMSS).md`.

Un changement fait par un autre programme, sans saisie en cours, s’affiche tout seul.

## Les actions des notes

Dans la [palette](help:barre-d-outils#la-palette-des-actions) : *Nouvelle note*, *Numéroter les titres des notes*, *Replier les sections des notes* (un chevron dans la marge), *Sommaire flottant des notes* (un bouton qui ouvre le plan pendant la lecture), *Exporter en PDF* (le PDF est écrit à côté de la note), *Ouvrir avec Typora*, *Créer un coffre Obsidian*.
