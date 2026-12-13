# Tester le serveur MCP du Finder dans Claude

`finder-ctl mcp` est un serveur MCP (stdio, JSON-RPC une ligne par message) qui lit et écrit la base du Finder
(`tags.db`) : étiquettes, propriétés, index et règles d’indexation. L’application ouverte montre les changements
en moins d’une seconde. La liste des outils et leurs options : [finder-ctl.md](finder-ctl.md#the-mcp-server) ;
le guide que lit le modèle : [`assets/finder-ctl/guide.md`](../assets/finder-ctl/guide.md).

## 1. Construire

```bash
cargo build --release -p finder-ctl
```

Vérifié le 2026-12-13 avec ce binaire : chaque appel des exemples ci-dessous a été joué sur la base de test.
Le binaire est `target/release/finder-ctl` (dans le bundle : `Finder.app/Contents/MacOS/finder-ctl`).

## 2. Une base et un dossier de test

Pour ne pas toucher à votre vraie base, donnez au serveur une base à part avec `FINDER_TAGS`, et un dossier à
explorer :

```bash
mkdir -p ~/finder-mcp-test && cd ~/finder-mcp-test
mkdir -p "Clients/Dupont/Site web" "Clients/Dupont/Logo" "Clients/Martin/Catalogue" Notes Factures
printf -- '---\nThème: Projet\nqui: [LN]\n---\n# Réunion\n' > Notes/reunion.md
printf -- '# Idées\n' > Notes/idees.md
touch Factures/2026-01.pdf Factures/2026-02.pdf
```

Indexer une note crée les propriétés de son front matter (ici `Thème` et `qui`, en texte et en liste). Ne mettez pas
`Statut` dans une note avant de créer la propriété `Statut` en liste : elle serait créée en texte, et toute valeur
y serait acceptée.

Pour voir les changements dans l’application en même temps, lancez-la sur la même base :

```bash
FINDER_TAGS=~/finder-mcp-test/tags.db cargo run --release -p finder-rs -- ~/finder-mcp-test
```

## 3. Déclarer le serveur

**Claude Code** (une ligne ; `--scope user` pour tous les projets, sinon le projet courant) :

```bash
claude mcp add finder -e FINDER_TAGS=$HOME/finder-mcp-test/tags.db -- $PWD/target/release/finder-ctl mcp
```

Sans `-e FINDER_TAGS=…`, le serveur écrit dans la vraie base de l’application. Pour retirer le serveur :
`claude mcp remove finder`.

**Claude Desktop** (`~/Library/Application Support/Claude/claude_desktop_config.json`, puis relancer Claude) :

```json
{
  "mcpServers": {
    "finder": {
      "command": "/Users/vous/GitHub/finder-rs/target/release/finder-ctl",
      "args": ["mcp"],
      "env": { "FINDER_TAGS": "/Users/vous/finder-mcp-test/tags.db" }
    }
  }
}
```

## 4. Vérifier qu’il répond

- `claude mcp list` : `finder` doit être *connected*.
- Dans une session Claude Code, `/mcp` montre le serveur et ses outils (`guide`, `find_files`, `tags_add`…).
- Sans Claude, à la main (le serveur répond une ligne JSON par requête) :

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"essai","version":"0"}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"index_status","arguments":{}}}' \
| FINDER_TAGS=~/finder-mcp-test/tags.db target/release/finder-ctl mcp
```

## 5. Des exemples à demander à Claude

Chaque exemple donne la phrase à écrire, ce que Claude devrait appeler, et ce qu’on doit voir. Les écritures
passent d’abord par `dry_run` : Claude montre ce qui changerait, puis écrit quand vous dites oui.

### Prendre en main

> Lis le guide du Finder et dis-moi ce que tu peux faire.

`guide {topic: "start"}`. Claude résume : étiquettes, propriétés, recherche, index.

### Indexer

> Indexe le dossier ~/finder-mcp-test.

`index_status {path}` (pas encore lu), puis `index_folder {path}`. Réponse : le nombre de dossiers et de fichiers
indexés. `find_files` ne voit que ce que l’index connaît : sans cette étape, les recherches reviennent vides.

> Le dossier Notes est-il dans l’index ? Et pourquoi node_modules n’y est pas ?

`index_check {paths: [...]}` : dans l’index ou non, et la règle qui laisse un dossier de côté.

### Étiquettes

> Mets l’étiquette Clients/Dupont sur le dossier Clients/Dupont, crée-la si elle n’existe pas.

`tags_add {paths: ["~/finder-mcp-test/Clients/Dupont"], tags: ["Clients/Dupont"], create: true, dry_run: true}`,
puis sans `dry_run`. Dans l’application, la barre latérale montre l’étiquette ; les sous-dossiers en héritent.

> Quels éléments ont l’étiquette Dupont ?

`tags_find {tag: "Dupont"}` : le dossier, et ce qu’il contient (*how: folder*).

> Tague tous les PDF de Factures « Facture ».

`find_files {under: ".../Factures", kind: "pdf"}`, puis `tags_add`. Claude peut proposer de taguer le dossier
plutôt que chaque fichier.

### Propriétés

> Crée une propriété Statut, une liste avec les options À faire, En cours, Terminé.

`apply {ops: [{"op": "create_property", "name": "Statut", "type": "choice", "options": [...]}]}`. Claude doit
vous demander le type et les options si vous ne les donnez pas.

> Mets le statut Terminé sur Clients/Dupont/Logo et une échéance au 15/03/2026 sur Site web.

`property_help {name: "Statut"}` puis `properties_set {..., dry_run: true}`. Une option inconnue (« Fini ») est
refusée avec la liste des options : Claude corrige ou vous demande.

> Quelles propriétés a la note reunion.md ?

`properties_of {paths: [".../Notes/reunion.md"]}` : `Thème` et `qui`, lus de son front matter.

### Rechercher

> Quels dossiers de Clients n’ont pas de statut ?

`find_files {kind: "folders", under: ".../Clients", where: ["!Statut"]}` : tous sauf Logo (le dossier Clients
lui-même compris).

> Liste ce qui est à rendre avant fin mars 2026.

`find_files {where: ["Échéance<=31/03/2026"]}` : Site web.

### Règles d’indexation

> Les dossiers sous Clients sont nommés client puis projet. Fais-en des propriétés Client et Projet.

`property_rules_preview {root: ".../Clients", pattern: "{Client}/{Projet}"}` : Claude montre l’exemple
(Dupont / Site web, Dupont / Logo, Martin / Catalogue), puis, après votre accord, crée les propriétés et
`property_rules_add` (5 valeurs écrites). Les propriétés nommées par le motif doivent exister : sinon l’aperçu les
marque non acceptées. Dans l’application, la colonne Client se remplit dans la liste.

> Désactive cette règle.

`property_rules_list` puis `property_rules_update {rule, enabled: false}` : les valeurs qu’elle avait écrites
disparaissent ; celles tapées à la main restent.

### Plusieurs changements d’un coup

> Range les notes du dossier Notes : réunion en Terminé, idées en À faire, et tague-les toutes Notes.

Un seul `apply` (vérifié en entier, écrit en une transaction ou pas du tout), avec `dry_run` d’abord.

## 6. Ce qu’il faut vérifier

- Chaque écriture est d’abord montrée (`dry_run`), et rien n’est écrit tant que vous n’avez pas dit oui.
- Une valeur refusée (option inconnue, date illisible, chemin absent) revient comme erreur avec la raison, et
  Claude la corrige plutôt que d’inventer.
- L’application ouverte sur la même base montre les changements en moins d’une seconde (étiquettes, colonnes).
- `finder-ctl` en ligne de commande lit la même chose : `finder-ctl tags of ~/finder-mcp-test/Clients/Dupont`
  (`cargo run -p finder-ctl -- help` pour la liste des commandes).

## 7. Si ça ne marche pas

| Symptôme | Cause probable |
|---|---|
| `finder` absent de `/mcp` ou *failed* | chemin du binaire faux, ou binaire pas construit ; lancez la commande de la section 4 |
| les recherches reviennent vides | le dossier n’est pas indexé : demandez `index_folder` |
| les changements n’apparaissent pas dans l’application | l’application et le serveur n’ont pas la même `FINDER_TAGS` |
| « la propriété existe déjà » | elle a été créée avant, souvent par le front matter d’une note : `properties_list` |
| un nouveau binaire n’est pas pris | relancez la session Claude (le serveur est démarré une fois par session) |

Pour repartir de zéro : supprimez `~/finder-mcp-test/tags.db` (et `-wal`, `-shm`).
