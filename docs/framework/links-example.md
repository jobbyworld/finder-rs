# Exemple : des liens dans un tableau

Ouvrez cette note dans le Finder (un clic suffit, en Rendu comme en Édition ; en Édition le lien montre son source quand le curseur y est). La note `autre.md` est dans le même dossier.

| Type                   | Lien                                  | Ouvre                       |
| ---------------------- | ------------------------------------- | --------------------------- |
| Lien web               | [egui](https://github.com/emilk/egui) | le navigateur               |
| Adresse nue            | https://example.org                   | le navigateur               |
| Mail                   | [écrire](mailto:nom@example.org)      | l'application de courrier   |
| Note voisine           | [autre](autre.md)                     | la note `autre.md`          |
| Titre d'une note       | [partie](autre.md#une-partie)         | la note, au titre           |
| Wikilink               | [[autre]]                             | la note `autre`             |
| Wikilink avec libellé  | [[autre\|le libellé]]                 | la note `autre`             |
| Wikilink vers un titre | [[autre#Une partie]]                  | la note, au titre           |
| Plusieurs liens        | [egui](https://egui.rs) et [[autre]]  | le navigateur, puis la note |

Un lien dans un paragraphe : [autre](autre.md), [[autre]] et https://example.org.
