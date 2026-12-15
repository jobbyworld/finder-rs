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

## Les liens d’un diagramme ou d’un SVG

Dans un diagramme mermaid, `click` lie un nœud à un titre de la note ou à une autre note ; un clic sur le nœud l’ouvre (la main le montre au survol, la cible s’affiche en bulle) :

```mermaid
flowchart LR
  A[Contexte] --> B[Décision] --> C[Suite]
  click A href "#Contexte"
  click B "[[Décisions 2026#Budget]]"
  click C "suite.md#Calendrier"
```

- `"#Titre"` : un titre de cette note ;
- `"[[Autre note]]"`, `"[[Autre note#Titre]]"` : une autre note, comme un [lien](help:notes#les-liens) (une note qui manque est proposée à la création) ;
- `"fichier.md#Titre"` : un fichier à côté de la note ; une adresse `https://…` s’ouvre dans le navigateur.

Une image SVG de la note (`![[schema.svg]]`, `![](img/schema.svg)`) suit ses liens de la même façon : chaque `<a href="…">` du fichier devient une zone cliquable, avec les mêmes cibles. Une cible relative l’est au dossier du SVG (`autre.md` dans `img/schema.svg` ouvre `img/autre.md`).

## Les tables des matières

`[TOC]` seul sur sa ligne montre la table des matières de la note ; un clic sur un titre y va. Deux réglages s’écrivent après `TOC` :

- `niveaux=2` : seulement les deux premiers niveaux de titres de la table ;
- `local` : seulement les sous-titres de la section où est la table, pour un sommaire de chapitre.

`[TOC local niveaux=1]`, placé sous un titre de chapitre, donne la liste de ses sections. Le menu `/` propose *Table des matières* et *Sommaire du chapitre*.

## Les tâches et les mentions

Une ligne `- [ ]` est une tâche ; sa case se coche d’un clic, et un clic droit choisit un autre état (en cours, annulée, reportée…). Les échéances, priorités et récurrences d’Obsidian, les blocs `[todo]` / `[done]` qui rassemblent les tâches de la note, les mentions `@nom` et le bloc `[mention]` sont décrits dans [Les tâches et les mentions](help:taches).

## Les inclusions

`![[Autre note]]` montre l’autre note **dans** celle-ci, dans un cadre avec son titre (un clic sur le titre l’ouvre) ; `![[Autre note#Titre]]` une seule section, `![[image.png|300]]` une image (300 points de large), `![[Vue.vues]]` une [vue](help:vues), `![[doc.pdf#page=3]]` un [extrait de PDF](help:notes#un-extrait-de-pdf). Le contenu inclus se lit seulement : il se modifie dans sa propre note. Une note incluse qui manque, ou qui s’inclut elle-même, est dite dans son cadre. Un changement de la note incluse sur le disque se voit après un instant.

## Un extrait de PDF

`![[doc.pdf]]` montre la première page du PDF dans la note. Après `#`, en option, séparés par `&`, avec les noms et l’unité du PDF : le **point** (1/72 de pouce).

- `page=3` : la page (à partir de 1) ;
- `viewrect=gauche,haut,largeur,hauteur` : la zone montrée, comme dans un lien vers un PDF d’Acrobat (ses paramètres d’ouverture) : depuis le coin en haut à gauche de la page telle qu’elle s’affiche, y vers le bas (`viewrect=72,100,300,200`) ;
- `fitr=gauche,bas,droite,haut` : la même zone écrite comme une destination `/FitR` du fichier : dans l’espace du PDF, y vers le haut depuis le bas de la page (`fitr=72,492,372,692` sur une page Letter de 792 points de haut). Les nombres d’une destination du PDF se recopient tels quels.

Sans zone, la page entière. Plutôt que de taper les nombres : tracer la zone dans le visualiseur PDF avec l’outil *Copier une zone* : le lien est copié au relâché (voir [copier une zone](help:pdf#copier-une-zone)).

Après la barre, en option, la taille en points : `|400` la largeur, `|x200` la hauteur, `|400x200` la zone tenue dans 400 sur 200. La zone garde ses proportions. Sans taille, elle est montrée à sa taille (un point de la page pour un point de l’écran), au plus la largeur de la colonne.

```
![[rapport.pdf#page=2&viewrect=0,396,612,396|500]]
```

Un clic sur l’extrait ouvre le PDF à sa page, en haut de sa zone. Un PDF changé sur le disque est redessiné. Une page qui n’existe pas, une zone hors de la page, un PDF protégé par un mot de passe ou une option inconnue sont dits à la place de l’extrait. L’extrait se voit dans le mode Édition ; l’aperçu du panneau de droite ne montre pas les inclusions.

## L’enregistrement

Rien n’est à enregistrer à la main : ce qui est tapé est écrit un instant après la dernière frappe, et quand la note est quittée. Le Finder écrit avec prudence :

- rien n’est écrit si le texte est vide ou si l’en-tête n’est pas fermé ;
- l’écriture remplace le fichier d’un coup (jamais un fichier à moitié écrit) ;
- si **le fichier a changé sur le disque** pendant la saisie (un autre programme, une synchronisation), rien n’est écrasé : la note dit *Le fichier a changé sur le disque* et propose **Écraser avec ma saisie** ou **Recharger le fichier** ;
- une saisie qui ne peut pas être écrite quand la note est quittée est gardée à côté, dans `<nom> (saisie non enregistrée HHMMSS).md`.

Un changement fait par un autre programme, sans saisie en cours, s’affiche tout seul.

## La note journalière et les modèles

L’action *Note journalière* ouvre la note du jour. Si elle n’existe pas, elle est créée d’abord (jamais par-dessus un fichier). Trois réglages, dans *Réglages › Notes* :

- **Dossier des notes journalières** : `Documents/Journal` s’il est vide ; *Choisir le dossier…* ouvre le sélecteur du système ;
- **Nom de la note journalière** : un format de date, `YYYY-MM-DD` s’il est vide. `dddd D MMMM YYYY` donne « lundi 14 décembre 2026 » ; un `/` fait des sous-dossiers (`YYYY/MM/YYYY-MM-DD`) ;
- **Modèle de la note journalière** : un modèle du dossier des modèles. Sans modèle, la note commence par la date en titre.

Dans la palette, *Nouvelle note ›* ouvre une page, comme les étiquettes : un champ pour le **nom** de la note (facultatif), puis *Note vide* et les **modèles**. ↑↓ choisissent, Entrée crée la note dans le dossier affiché et l’ouvre ; ← ou Échap reviennent aux actions. Sans nom, la note prend le nom du modèle (`Réunion.md`, puis `Réunion 2.md`) ; une note vide sans nom est créée comme avant, et son nom se tape dans la liste.

Les modèles sont les fichiers `.md` du **dossier des modèles** (`Documents/Modèles` s’il est vide, réglé dans *Réglages › Notes*), sous-dossiers compris. Ces variables d’Obsidian y sont remplacées à la création :

| Variable | Remplacée par |
|---|---|
| `{{title}}` | le nom de la note |
| `{{date}}` | la date, `2026-12-14` |
| `{{time}}` | l’heure, `09:30` |
| `{{date:dddd D MMMM YYYY}}` | la date dans ce format : « lundi 14 décembre 2026 » |
| `{{time:HH[h]mm}}` | l’heure dans ce format : « 09h30 » |

Les formats : `YYYY` l’année, `MM` / `M` le mois en chiffres, `MMMM` / `MMM` son nom (« décembre », « déc. »), `DD` / `D` le jour, `dddd` / `ddd` le jour de la semaine (« lundi », « lun. »), `HH` `mm` `ss` l’heure ; un texte entre crochets est recopié tel quel.

## Les actions des notes

Dans la [palette](help:barre-d-outils#la-palette-des-actions) : *Nouvelle note* (une note vide ou un [modèle](help:notes#la-note-journaliere-et-les-modeles)), *Note journalière*, *Numéroter les titres des notes*, *Replier les sections des notes* (un chevron à droite de chaque titre, au survol), *Sommaire flottant des notes* (une icône en haut à gauche, un trait par titre, qui ouvre le plan au survol, jusqu’au niveau 3), *Exporter en PDF* (le PDF est écrit à côté de la note), *Ouvrir avec Typora*, *Créer un coffre Obsidian*.
