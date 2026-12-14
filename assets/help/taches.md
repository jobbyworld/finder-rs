# Les tâches et les mentions

> Résume egui-md : `md-core/src/live/tasks.rs` (états, métadonnées, récurrence), `md-core/src/live/syntax.rs` (mentions, blocs) et `egui-md/src/live/widgets.rs` (les blocs dessinés). À changer avec eux.

Dans une [note](help:notes), une ligne `- [ ] texte` est une tâche : la case se dessine dans la marge et un clic la coche. Le Finder lit la syntaxe de l’extension *Tasks* d’Obsidian et les champs de *Dataview* : une note écrite dans Obsidian garde ses tâches, et une note écrite ici se relit dans Obsidian.

## Les états

Le caractère entre les crochets dit l’état ; chacun a sa case.

| Écrit | État | Case |
|---|---|---|
| `- [ ]` | à faire | vide |
| `- [/]` | en cours | à moitié pleine |
| `- [x]` | faite | cochée, texte barré |
| `- [-]` | annulée | un trait, texte barré |
| `- [>]` | reportée | › |
| `- [<]` | planifiée | ‹ |
| `- [?]` | question | ? |
| `- [!]` | importante | ! en rouge |
| `- [*]` | étoile | ★ |

Un **clic** sur la case passe une tâche faite ou annulée à faire, toute autre à faite. Un **clic droit** sur la case ouvre la liste des états pour en choisir un. Tout autre caractère entre les crochets est accepté et dessiné dans la case.

## Les dates et la priorité

Après le texte de la tâche, des émojis suivis d’une date `AAAA-MM-JJ` :

| Émoji | Sens |
|---|---|
| 📅 | échéance |
| ⏳ | prévue le |
| 🛫 | début |
| ➕ | créée le |
| ✅ | faite le |
| ❌ | annulée le |

La priorité, sans date : 🔺 la plus haute, ⏫ haute, 🔼 moyenne, 🔽 basse, ⏬ la plus basse.

Chacun se dessine en pastille : une **échéance dépassée en rouge**, celle du jour en orange, une priorité haute en rouge, moyenne en orange, basse en bleu. Sur une tâche faite ou annulée, les pastilles restent grises.

Les champs de Dataview valent les émojis : `[due:: 2026-12-20]`, `[scheduled:: …]`, `[start:: …]`, `[created:: …]`, `[completion:: …]`, `[cancelled:: …]`, `(priority:: high)`, `[repeat:: every week]`.

```markdown
- [/] Écrire le rapport ⏫ 🛫 2026-12-01 📅 2026-12-10 #travail
- [ ] Ranger le grenier [due:: 2027-03-01]
```

## La date de fin

Cocher une tâche écrit `✅` et la date du jour à la fin de sa ligne ; l’annuler écrit `❌` et la date. Décocher retire la date. La date ajoutée se place avant une ancre de bloc finale (`^id`). Une annulation (⌘Z) défait le tout.

## Les tâches récurrentes

`🔁` suivi d’une règle, en anglais comme dans Obsidian :

- `every day`, `every 3 days` ;
- `every weekday` : du lundi au vendredi ;
- `every week`, `every 2 weeks`, `every week on Monday, Thursday`, `every Tuesday` ;
- `every month`, `every month on the 15th`, `every 3 months on the last day` ;
- `every year`, `every 2 years`.

Quand une tâche récurrente est cochée, sa **prochaine occurrence** apparaît au-dessus d’elle, case vide : la date de référence (l’échéance, sinon la date prévue, sinon le début) passe à la date suivante de la règle, et les autres dates gardent leur écart avec elle. Avec `when done` à la fin de la règle (`🔁 every 3 months when done`), la date suivante se compte depuis le jour où la tâche est cochée. Une tâche récurrente sans aucune de ces dates, ou une règle que le Finder ne lit pas, ne laisse pas d’occurrence.

## Les dépendances

`🆔 nom` donne un identifiant à une tâche ; `⛔ nom` sur une autre dit qu’elle l’attend (plusieurs : `⛔ a,b`). Tant qu’une tâche attendue n’est ni faite ni annulée, la pastille ⛔ est rouge ; elle redevient grise quand la dernière est cochée.

```markdown
- [ ] Rédiger l’article 🆔 redac
- [ ] Relire l’article ⛔ redac
```

## Les blocs de tâches

Une ligne seule `[todo]` montre les tâches de la note **à faire ou en cours** ; `[done]` celles **faites ou annulées**. Placé en haut d’une longue note, le bloc fait remonter ses actions. Dans le bloc, cocher une case coche la ligne d’origine (avec sa date de fin) ; un clic sur le texte met le curseur sur la tâche. L’échéance est montrée, en rouge si elle est dépassée, et ⛔ marque une tâche qui en attend une autre.

Des réglages s’écrivent après le mot, séparés par des espaces :

- `local` : seulement les tâches de la section où est le bloc ;
- `#tag` : seulement celles qui portent l’étiquette (`#projet` retient aussi `#projet/client`) ; plusieurs étiquettes : toutes ;
- `@nom` ou `@[nom composé]` : seulement celles qui mentionnent la personne.

`[todo local #urgent]` donne les urgences du chapitre. Les formes `[[todo]]` et `<!-- todo -->` valent `[todo]`.

## Les mentions

Une personne se mentionne de trois façons :

- `@joachim` : un mot qui commence par une lettre (lettres, chiffres, `_`, `-`, `.`) ;
- `@[Jean Dupont]` : un nom avec des espaces ;
- `@[Léa : relire le chapitre 2]` : la personne et ce qu’elle doit faire.

La mention se dessine en pastille de la couleur d’accent ; les crochets sont masqués tant que le curseur n’est pas dessus. Taper `@` propose les personnes déjà mentionnées dans la note ; Entrée insère le nom (entre crochets s’il a des espaces).

Pour ne pas se confondre avec d’autres écritures, le `@` doit commencer un mot : une adresse (`jean@exemple.fr`) n’est pas une mention, ni un `@` dans du code, dans un lien, devant un chiffre ou précédé de `\`. `@[texte](adresse)` reste un lien et `@[[note]]` un lien vers une note. Obsidian n’a pas de mentions : il montre le texte tel quel ; son équivalent est un lien vers une note de la personne, `[[@Joachim]]`.

## Le bloc des mentions

Une ligne seule `[mention]` (ou `[mentions]`) rassemble les mentions de la note **par personne**, dans l’ordre où elles apparaissent ; les majuscules ne comptent pas (`@[Jean Dupont]` et `@[jean dupont]` vont ensemble). Chaque ligne montre la case de la tâche si la mention en est une (la cocher coche l’origine), l’action de `@[nom : action]` en gras, et le texte de la ligne : un clic y met le curseur.

Réglages, comme pour les tâches :

- `@nom`, `@[nom composé]` : ces personnes seulement (l’une ou l’autre) ;
- `#tag`, `local` : comme `[todo]` ;
- `tâches` : seulement les mentions dans des tâches ; `todo` : dans des tâches ouvertes ; `done` : dans des tâches faites ou annulées.

`[mention @[Jean Dupont] todo]` donne ce qui reste à faire à Jean Dupont. Les mentions écrites sur la ligne d’un bloc (`[todo @joachim]`) ne comptent pas.
