# Les conditions avancées (expressions)

> Résume le § 3 *Filters* et le § 4 *Expressions* de `docs/vues-format.md`. À changer avec
> lui.

Les [filtres rapides](help:filtres) suffisent le plus souvent. Pour ce qu’ils ne disent pas (un *ou*, une regex, un
calcul sur une date), un `.vues` accepte des **conditions écrites comme des formules** : menu **Filtre**, puis
*Conditions avancées (expressions)*.

## Les groupes de conditions

Chaque liste (*Filtres de cette vue*, *Filtres de toutes les vues*) commence par un choix :

- *Toutes les conditions* (et) ;
- *Au moins une condition* (ou) ;
- *Aucune des conditions* (non).

*Ajouter une condition* ouvre un champ où taper une expression ; *Ajouter un groupe* place un groupe dans le groupe. Une
expression qui ne se lit pas est suivie de son erreur, et n’est pas écrite tant qu’elle n’est pas corrigée.

Dans le fichier :

```yaml
filters:
  and:
    - '["pdf", "docx", "md"].contains(file.ext)'
    - or:
        - 'meta.Priorité >= 3'
        - 'file.hasTag("Urgent")'
    - not:
        - 'file.inFolder("Archives")'
```

## Les champs

| Champ | Ce que c’est |
|---|---|
| `file.name`, `file.basename`, `file.ext` | le nom, sans l’extension, l’extension (minuscules, sans le point) |
| `file.path`, `file.folder` | le chemin, le dossier parent |
| `file.isDir`, `file.size` | dossier ou non, la taille en octets |
| `file.mtime`, `file.lastOpened`, `file.openCount` | la date de modification, de dernière ouverture, le nombre d’ouvertures |
| `file.tags`, `file.ownTags` | les étiquettes (avec celles héritées des dossiers), les étiquettes propres |
| `meta.Statut` ou `Statut` | une propriété ; `meta["Date de fin"]` pour un nom avec des espaces |
| `pdf.pages`, `pdf.title`, `pdf.author`… | les données d’un PDF (vides pour un autre fichier) |
| `formula.x` | une formule du fichier (menu **…**, *Formules*) |

Une propriété à choix se compare par le **libellé** de l’option : `meta.Statut == "Validé"`. Une propriété sans valeur
prend celle du dossier le plus proche au-dessus qui en a une.

## Les opérateurs et les fonctions

- comparaisons : `== != < <= > >=` ; logique : `&& || !` ; calcul : `+ - * / %` ;
- textes : `"texte"`, `.contains("x")`, `.startsWith("x")`, `.endsWith("x")`, `.lower()`, `.isEmpty()`, une regex
  `/rapport-\d+/i` ;
- dates : `today()`, `now()`, `date("2025-01-01")`, et une durée : `today() + "7 days"`, `file.mtime > now() - "30d"` ;
- autres : `if(cond, a, b)`, `number()`, `list()`, `max()`, `min()`, `abs()`, `floor()`, `ceil()`, `round()`.

Une expression qui ne donne pas un vrai ou faux est vraie quand elle n’est pas vide.

## Les méthodes d’une ligne

- `file.hasTag("Client/Actif")` : une des étiquettes est celle-là ou une de ses enfants ;
- `file.inFolder("a/b")` : le chemin est dans ce dossier de la racine, ou dessous (toujours avec `/`) ;
- `file.hasProperty("Échéance")` : la propriété a une valeur, propre ou héritée ;
- `file.tags.contains("A/B")` : l’étiquette exacte ; `containsAny`, `containsAll` aussi.

Pour trouver un dossier par son nom à toute profondeur : `file.path.contains("/Archives/")`.
