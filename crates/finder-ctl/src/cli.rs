//! The commands of the terminal: each reads or changes the base through `finder_store::ops` and writes text, or JSON
//! with `--json`.

use std::io::Read;
use std::path::PathBuf;

use finder_store::indexops::{self, IgnoreChange, IgnoreReport, RuleChange, RuleReport};
use finder_store::ops::{self, Batch, Change, Op, Report, SetMode};
use serde_json::Value as Json;

pub const HELP: &str = "\
finder-ctl: les tags et les propriétés du Finder (tags.db) depuis un terminal

Usage: finder-ctl [--db FICHIER] [--json] COMMANDE ...

Tags (un tag est son chemin dans l'arbre: Travail/Facture; un nom seul suffit s'il est unique)
  tags list                                  l'arbre des tags et leur nombre d'éléments
  tags of CHEMIN... [--own]                  les tags d'éléments (avec ceux des dossiers et des parents, sauf --own)
  tags find TAG [--exact]                    les éléments qui portent le tag (ou un tag sous lui, sauf --exact)
  tags add -t TAG [-t TAG] CHEMIN... [--create]
  tags rm -t TAG [-t TAG] CHEMIN...
  tags create TAG [--color #rrggbb]
  tags rename TAG NOM
  tags move TAG [PARENT]                     sans PARENT: au premier niveau
  tags color TAG #rrggbb
  tags delete TAG

Propriétés (meta, ou props)
  meta list                                  les propriétés, leur type et leurs options
  meta help PROP                             ce que prend une propriété: formats, exemples, valeurs utilisées
  meta of CHEMIN... [--own]                  les valeurs (héritées des dossiers et formules comprises, sauf --own)
  meta set CHEMIN... -v 'Prop=valeur' [-v ...] [--add | --remove] [--create-options]
                                             une liste à plusieurs choix: 'Thèmes=a, b'; 'Prop=' retire la valeur;
                                             --add / --remove ajoutent ou retirent des options; une date: 15/03/2026,
                                             2026-03-15, demain...
  meta unset CHEMIN... -p Prop [-p ...]
  meta create NOM --type text|longtext|number|bool|date|choice|formula
              [--options 'a, b'] [--multiple] [--open] [--unit €] [--time] [--range] [--formula '{stem}']
              [--description TEXTE]
  meta option add PROP LIBELLÉ | rename PROP ANCIEN NOUVEAU | merge PROP DE VERS | remove PROP LIBELLÉ

Recherche dans l'index de l'app (les dossiers affichés ou indexés)
  find [NOM] [--under DOSSIER] [--kind all|files|folders|pdf|image] [--tag TAG]
       [-w 'Statut=Validé'] [-w 'Montant>=100'] [-w 'Client~dupont'] [-w '!Échéance'] [--limit N]

Index (les fichiers que connaît l'app)
  index status [DOSSIER]                     l'index entier (totaux, dossiers de départ) ou un dossier: lu quand,
                                             combien d'éléments, exclu par une règle
  index run DOSSIER                          indexe le dossier et tout ce qu'il contient (avec --dry-run: compte et
                                             liste ce que les règles laissent de côté, n'écrit rien)
  index check CHEMIN...                      un chemin est-il exclu (par quelle règle) et dans l'index
  index ignore [list]                        les dossiers que l'indexation laisse de côté
  index ignore add NOM... | rm NOM... | hidden on|off | reset
                                             un nom de dossier (casse ignorée, * au début ou à la fin: *.app, cache*)
                                             ou un début de chemin (/Volumes/Backup)

Règles des propriétés (des noms de dossiers lus dans des propriétés)
  rules list
  rules preview RACINE MOTIF [--limit N]     ce que donnerait '{Client}/{Projet}' aux dossiers de l'index
  rules add RACINE MOTIF [--name NOM] [--no-apply]
  rules enable|disable RÈGLE                 RÈGLE: son numéro, son nom ou son motif
  rules edit RÈGLE [--name NOM] [--pattern MOTIF] [--root DOSSIER] [--no-apply]
  rules rm RÈGLE                             retire aussi les valeurs qu'elle a écrites
  rules apply                                applique toutes les règles aux dossiers de l'index

Guide (celui que lit Claude par le MCP)
  guide [THÈME]                              start, tags, properties, values, find, batch, recipes, index

Lot
  apply FICHIER|-                            un lot JSON: {\"ops\": [{\"op\": \"tag\", ...}, ...]} (voir docs/finder-ctl.md)

Toute modification accepte --dry-run (dit ce qui changerait, n'écrit rien) et --allow-missing (chemins absents
du disque). Un lot est vérifié en entier avant d'être écrit, dans une transaction.

Serveur MCP (stdio) pour Claude:  finder-ctl mcp [--db FICHIER]
  claude mcp add finder -- finder-ctl mcp
";

/// The options that take a value
const WITH_VALUE: [&str; 20] = ["db", "t", "tag", "v", "value", "p", "prop", "color", "type", "options", "unit", "formula", "description", "under", "kind", "w", "limit", "name", "pattern", "root"];

/// The words of a command: the positional ones, the flags and the options with their value, in order
pub struct Args {
    pub pos: Vec<String>,
    flags: Vec<String>,
    opts: Vec<(String, String)>,
}

impl Args {
    pub fn parse(args: &[String]) -> Args {
        let mut out = Args { pos: vec![], flags: vec![], opts: vec![] };
        let mut it = args.iter();
        let mut rest = false;
        while let Some(a) = it.next() {
            if rest || a == "-" || !a.starts_with('-') || a.len() < 2 {
                out.pos.push(a.clone());
                continue;
            }
            if a == "--" {
                rest = true;
                continue;
            }
            let name = a.trim_start_matches('-');
            if let Some((n, v)) = name.split_once('=') {
                out.opts.push((n.to_owned(), v.to_owned()));
            } else if WITH_VALUE.contains(&name) || name == "where" {
                if let Some(v) = it.next() {
                    out.opts.push((name.to_owned(), v.clone()));
                }
            } else {
                out.flags.push(name.to_owned());
            }
        }
        out
    }

    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }

    pub fn value(&self, name: &str) -> Option<&str> {
        self.opts.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn values(&self, names: &[&str]) -> Vec<String> {
        self.opts.iter().filter(|(n, _)| names.contains(&n.as_str())).map(|(_, v)| v.clone()).collect()
    }
}

/// Runs a command; the code the process ends with
pub fn run(args: &[String]) -> i32 {
    let a = Args::parse(args);
    let json = a.flag("json");
    match command(&a) {
        Ok(out) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&out.json).unwrap_or_default());
            } else if !out.text.is_empty() {
                println!("{}", out.text.trim_end());
            }
            0
        }
        Err(e) if e == HELP => {
            print!("{HELP}");
            0
        }
        Err(e) => {
            if json {
                println!("{}", serde_json::json!({ "error": e }));
            } else {
                eprintln!("finder-ctl: {e}");
            }
            1
        }
    }
}

/// What a command answers: the JSON, and the text for a person
struct Out {
    json: Json,
    text: String,
}

fn out(value: impl serde::Serialize, text: String) -> Result<Out, String> {
    Ok(Out { json: serde_json::to_value(value).map_err(|e| e.to_string())?, text })
}

fn command(a: &Args) -> Result<Out, String> {
    let pos: Vec<&str> = a.pos.iter().map(String::as_str).collect();
    let db = a.value("db").map(PathBuf::from);
    let store = || crate::open(db.as_ref());
    let rest = |from: usize| a.pos.get(from..).map(<[String]>::to_vec).unwrap_or_default();
    let write = |ops: Vec<Op>| -> Result<Out, String> {
        let batch = Batch { dry_run: a.flag("dry-run"), allow_missing: a.flag("allow-missing"), ops };
        let report = ops::apply(&mut crate::open(db.as_ref())?, &batch)?;
        let text = report_text(&report);
        out(report, text)
    };
    match pos.as_slice() {
        [] | ["help"] | ["--help"] => Err(HELP.into()),
        _ if a.flag("help") || a.flag("h") => Err(HELP.into()),
        ["tags", "list", ..] => {
            let tags = ops::tags(&store()?);
            let text = tags.iter().map(|t| format!("{}{}  {}  ({})", "  ".repeat(t.depth), t.name, t.color, t.items)).collect::<Vec<_>>().join("\n");
            out(tags, text)
        }
        ["tags", "of", ..] => {
            let items = ops::tags_of(&store()?, &rest(2), !a.flag("own"))?;
            let text = items
                .iter()
                .map(|i| {
                    let tags: Vec<String> = i.tags.iter().map(|t| if t.how == "own" { t.tag.clone() } else { format!("{} ({})", t.tag, if t.how == "folder" { "dossier" } else { "parent" }) }).collect();
                    format!("{}: {}", i.path, if tags.is_empty() { "-".to_owned() } else { tags.join(", ") })
                })
                .collect::<Vec<_>>()
                .join("\n");
            out(items, text)
        }
        ["tags", "find", tag, ..] => {
            let paths = ops::tagged(&store()?, tag, a.flag("exact"))?;
            let text = paths.join("\n");
            out(paths, text)
        }
        ["tags", "add", ..] => write(vec![Op::Tag { paths: rest(2), tags: tags_of(a)?, create: a.flag("create") }]),
        ["tags", "rm", ..] | ["tags", "remove", ..] => write(vec![Op::Untag { paths: rest(2), tags: tags_of(a)? }]),
        ["tags", "create", tag, ..] => write(vec![Op::CreateTag { tag: tag.to_string(), color: a.value("color").map(str::to_owned) }]),
        ["tags", "rename", tag, name, ..] => write(vec![Op::RenameTag { tag: tag.to_string(), name: name.to_string() }]),
        ["tags", "move", tag, rest @ ..] => write(vec![Op::MoveTag { tag: tag.to_string(), parent: rest.first().map(|p| p.to_string()) }]),
        ["tags", "color", tag, color, ..] => write(vec![Op::RecolorTag { tag: tag.to_string(), color: color.to_string() }]),
        ["tags", "delete", tag, ..] => write(vec![Op::DeleteTag { tag: tag.to_string() }]),
        ["meta" | "props", "list", ..] => {
            let props = ops::props(&store()?);
            let text = props
                .iter()
                .map(|p| {
                    let mut line = format!("{} ({}", p.name, p.ty);
                    if let Some(list) = p.list {
                        line += &format!(", {}{}", if list == "open" { "ouverte" } else { "fermée" }, if p.multiple { ", plusieurs" } else { "" });
                    }
                    line += &format!(", {} valeurs)", p.usage);
                    if !p.options.is_empty() {
                        line += &format!(": {}", p.options.join(", "));
                    }
                    if !p.formula.is_empty() {
                        line += &format!(": {}", p.formula);
                    }
                    line
                })
                .collect::<Vec<_>>()
                .join("\n");
            out(props, text)
        }
        ["guide", rest @ ..] => {
            let text = crate::guide::page(rest.first().copied())?;
            out(serde_json::json!({ "text": text }), text)
        }
        ["meta" | "props", "help", name, ..] => {
            let help = ops::prop_help(&store()?, name)?;
            let p = &help.property;
            let mut lines = vec![format!("{} ({}{})", p.name, p.ty, if p.options.is_empty() { String::new() } else { format!(": {}", p.options.join(", ")) })];
            lines.extend(help.accepts.iter().map(|a| format!("  prend: {a}")));
            lines.push(format!("  exemples: {}", help.examples.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("  ")));
            lines.extend(help.notes.iter().map(|n| format!("  note: {n}")));
            if !help.in_use.is_empty() {
                lines.push(format!("  dans la base: {}", help.in_use.join(", ")));
            }
            let text = lines.join("\n");
            out(help, text)
        }
        ["meta" | "props", "of", ..] => {
            let items = ops::props_of(&store()?, &rest(2), !a.flag("own"))?;
            let text = items
                .iter()
                .map(|i| {
                    let mut lines = vec![format!("{}:", i.path)];
                    for v in &i.values {
                        let how = match (v.how, &v.from) {
                            ("inherited", Some(from)) => format!("  (de {from})"),
                            ("summary", _) => "  (résumé)".into(),
                            ("formula", _) => "  (formule)".into(),
                            _ => String::new(),
                        };
                        lines.push(format!("  {}: {}{how}", v.property, v.value));
                    }
                    lines.join("\n")
                })
                .collect::<Vec<_>>()
                .join("\n");
            out(items, text)
        }
        ["meta" | "props", "set", ..] => {
            let mut values = serde_json::Map::new();
            for v in a.values(&["v", "value"]) {
                let (name, value) = v.split_once('=').ok_or_else(|| format!("«{v}»: écrire Propriété=valeur"))?;
                let value = if value.trim().is_empty() { Json::Null } else { Json::String(value.to_owned()) };
                values.insert(name.trim().to_owned(), value);
            }
            let mode = match (a.flag("add"), a.flag("remove")) {
                (true, true) => return Err("--add ou --remove, pas les deux".into()),
                (true, _) => SetMode::Add,
                (_, true) => SetMode::Remove,
                _ => SetMode::Replace,
            };
            write(vec![Op::Set { paths: rest(2), values, create_options: a.flag("create-options"), mode }])
        }
        ["meta" | "props", "unset", ..] => write(vec![Op::Unset { paths: rest(2), properties: a.values(&["p", "prop"]) }]),
        ["meta" | "props", "create", name, ..] => write(vec![Op::CreateProperty {
            name: name.to_string(),
            ty: a.value("type").ok_or("--type manquant")?.to_owned(),
            description: a.value("description").unwrap_or_default().to_owned(),
            options: a.value("options").map(|o| o.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect()).unwrap_or_default(),
            multiple: a.flag("multiple"),
            open: a.flag("open"),
            unit: a.value("unit").unwrap_or_default().to_owned(),
            time: a.flag("time"),
            range: a.flag("range"),
            formula: a.value("formula").unwrap_or_default().to_owned(),
        }]),
        ["meta" | "props", "option", "add", p, o, ..] => write(vec![Op::AddOption { property: p.to_string(), option: o.to_string() }]),
        ["meta" | "props", "option", "rename", p, o, to, ..] => write(vec![Op::RenameOption { property: p.to_string(), option: o.to_string(), to: to.to_string() }]),
        ["meta" | "props", "option", "merge", p, from, into, ..] => write(vec![Op::MergeOption { property: p.to_string(), from: from.to_string(), into: into.to_string() }]),
        ["meta" | "props", "option", "remove", p, o, ..] => write(vec![Op::RemoveOption { property: p.to_string(), option: o.to_string() }]),
        ["find", rest @ ..] => {
            let q = ops::FindQuery {
                name: rest.join(" "),
                under: a.value("under").map(str::to_owned),
                kind: a.value("kind").map(str::to_owned),
                tag: a.value("tag").map(str::to_owned),
                conditions: a.values(&["w", "where"]),
                limit: a.value("limit").map(|l| l.parse().map_err(|_| format!("--limit {l}: un nombre"))).transpose()?.unwrap_or(0),
            };
            let found = ops::find(&store()?, &q)?;
            let mut text = found.rows.iter().map(|r| r.path.clone() + if r.is_dir { "/" } else { "" }).collect::<Vec<_>>().join("\n");
            if found.more {
                text += "\n… (plus de résultats: --limit)";
            }
            out(found, text)
        }
        ["apply", file, ..] => {
            let mut text = String::new();
            if *file == "-" {
                std::io::stdin().read_to_string(&mut text).map_err(|e| e.to_string())?;
            } else {
                text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            }
            let mut batch: Batch = serde_json::from_str(&text).map_err(|e| format!("lot JSON invalide: {e}"))?;
            batch.dry_run |= a.flag("dry-run");
            batch.allow_missing |= a.flag("allow-missing");
            let report = ops::apply(&mut crate::open(db.as_ref())?, &batch)?;
            let text = report_text(&report);
            out(report, text)
        }
        ["index", "status", rest @ ..] => {
            let s = store()?;
            match rest.first() {
                Some(path) => {
                    let st = indexops::folder_status(&s, path)?;
                    let mut lines = vec![format!("{}: {}", st.path, if st.known { "dans l'index" } else { "pas dans l'index" })];
                    if st.is_dir {
                        lines.push(format!("  lu: {}", st.last_read.as_deref().unwrap_or("jamais")));
                        lines.push(format!("  dessous: {} éléments dont {} dossiers ({} jamais lus)", st.entries, st.folders, st.folders_not_read));
                    }
                    if let (Some(rule), Some(at)) = (&st.ignored_by, &st.ignored_at) {
                        lines.push(format!("  exclu par «{rule}» ({at})"));
                    }
                    let text = lines.join("\n");
                    out(st, text)
                }
                None => {
                    let st = indexops::status(&s, limit(a)?);
                    let mut lines = vec![format!("{} fichiers, {} dossiers{}", st.files, st.folders, st.database.as_ref().map(|d| format!(" ({d})")).unwrap_or_default())];
                    lines.extend(st.roots.iter().map(|r| format!("  {}  {} éléments  lu {}", r.path, r.entries, r.last_read.as_deref().unwrap_or("?"))));
                    if st.more_roots {
                        lines.push("  … (--limit)".into());
                    }
                    let text = lines.join("\n");
                    out(st, text)
                }
            }
        }
        ["index", "run" | "folder", path, ..] => {
            let run = indexops::index(&mut store()?, path, a.flag("dry-run"))?;
            let mut lines = vec![];
            if run.dry_run {
                lines.push("simulation (--dry-run): rien n'est écrit".into());
            }
            lines.push(format!("{}: {} fichiers, {} dossiers{} ({} s)", run.path, run.files, run.folders, if run.dry_run { " seraient indexés" } else { " indexés" }, run.seconds));
            if run.dry_run {
                lines.push(format!("laissés de côté: {}", run.ignored_count));
                lines.extend(run.ignored.iter().map(|i| format!("  {}  («{}»)", i.path, i.rule)));
            } else if run.rule_values > 0 || !run.unknown_properties.is_empty() {
                lines.push(format!("règles des propriétés: {} valeurs écrites", run.rule_values));
            }
            if !run.unknown_properties.is_empty() {
                lines.push(format!("attention: propriétés inconnues: {}", run.unknown_properties.join(", ")));
            }
            lines.extend(run.warnings.iter().map(|w| format!("attention: {w}")));
            let text = lines.join("\n");
            out(run, text)
        }
        ["index", "check", ..] => {
            let checks = indexops::check(&store()?, &rest(2))?;
            let text = checks
                .iter()
                .map(|c| {
                    let state = match (&c.rule, &c.at) {
                        (Some(rule), Some(at)) => format!("exclu par «{rule}» ({at})"),
                        _ => "indexable".into(),
                    };
                    format!("{}: {state}, {}", c.path, if c.indexed { "dans l'index" } else { "pas dans l'index" })
                })
                .collect::<Vec<_>>()
                .join("\n");
            out(checks, text)
        }
        ["index", "ignore"] | ["index", "ignore", "list", ..] => {
            let info = indexops::ignore_rules(&store()?);
            let text = ignore_text(info.hidden, &info.names, info.stored);
            out(info, text)
        }
        ["index", "ignore", verb, ..] => {
            let words = rest(3);
            let mut change = IgnoreChange { dry_run: a.flag("dry-run"), ..Default::default() };
            match *verb {
                "add" => change.add = words,
                "rm" | "remove" => change.remove = words,
                "hidden" => {
                    change.hidden = Some(match words.first().map(String::as_str) {
                        Some("on" | "oui" | "true" | "yes") => true,
                        Some("off" | "non" | "false" | "no") => false,
                        _ => return Err("index ignore hidden on|off".into()),
                    })
                }
                "reset" => change.reset = true,
                other => return Err(format!("index ignore {other}: add, rm, hidden ou reset")),
            }
            if (*verb == "add" || *verb == "rm" || *verb == "remove") && change.add.is_empty() && change.remove.is_empty() {
                return Err("aucun nom".into());
            }
            let report = indexops::set_ignore(&mut store()?, &change)?;
            let text = ignore_report_text(&report);
            out(report, text)
        }
        ["rules", "list", ..] | ["rules"] => {
            let all = indexops::rules(&store()?);
            let text = if all.is_empty() {
                "aucune règle".to_owned()
            } else {
                all.iter()
                    .map(|r| {
                        let mut line = format!("#{} {}{}  {}  sous {}  ({} valeurs)", r.id, if r.name.is_empty() { String::new() } else { format!("{}: ", r.name) }, r.pattern, if r.enabled { "active" } else { "désactivée" }, r.root, r.values);
                        if !r.unknown.is_empty() {
                            line += &format!("  propriétés inconnues: {}", r.unknown.join(", "));
                        }
                        line
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            out(all, text)
        }
        ["rules", "preview", root, pattern, ..] => {
            let p = indexops::preview(&store()?, root, pattern, limit(a)?)?;
            let mut lines = vec![format!("{} dossiers de l'index reçoivent des valeurs", p.folders)];
            for f in &p.sample {
                let values: Vec<String> = f.values.iter().map(|v| format!("{}={}{}", v.property, v.text, if v.accepted { "" } else { " (refusé)" })).collect();
                lines.push(format!("  {}: {}", f.folder, values.join(", ")));
            }
            if !p.unknown.is_empty() {
                lines.push(format!("attention: propriétés inconnues: {}", p.unknown.join(", ")));
            }
            let text = lines.join("\n");
            out(p, text)
        }
        ["rules", "add", root, pattern, ..] => {
            let r = indexops::add_rule(&mut store()?, root, pattern, a.value("name").unwrap_or_default(), !a.flag("no-apply"), a.flag("dry-run"))?;
            let text = rule_report_text(&r);
            out(r, text)
        }
        ["rules", verb @ ("enable" | "disable"), rule, ..] => {
            let change = RuleChange { enabled: Some(*verb == "enable"), ..Default::default() };
            let r = indexops::update_rule(&mut store()?, rule, &change, !a.flag("no-apply"), a.flag("dry-run"))?;
            let text = rule_report_text(&r);
            out(r, text)
        }
        ["rules", "edit", rule, ..] => {
            let change = RuleChange { enabled: None, name: a.value("name").map(str::to_owned), pattern: a.value("pattern").map(str::to_owned), root: a.value("root").map(str::to_owned) };
            let r = indexops::update_rule(&mut store()?, rule, &change, !a.flag("no-apply"), a.flag("dry-run"))?;
            let text = rule_report_text(&r);
            out(r, text)
        }
        ["rules", "rm" | "remove" | "delete", rule, ..] => {
            let r = indexops::remove_rule(&mut store()?, rule, a.flag("dry-run"))?;
            let text = rule_report_text(&r);
            out(r, text)
        }
        ["rules", "apply", ..] => {
            let (written, unknown) = indexops::apply_rules(&mut store()?);
            let mut text = format!("{written} valeurs écrites");
            if !unknown.is_empty() {
                text += &format!("\nattention: propriétés inconnues: {}", unknown.join(", "));
            }
            out(serde_json::json!({ "values_written": written, "unknown_properties": unknown }), text)
        }
        _ => Err(format!("commande inconnue ou incomplète «{}» (finder-ctl help)", a.pos.join(" "))),
    }
}

fn limit(a: &Args) -> Result<usize, String> {
    a.value("limit").map(|l| l.parse().map_err(|_| format!("--limit {l}: un nombre"))).transpose().map(Option::unwrap_or_default)
}

fn ignore_text(hidden: bool, names: &[String], stored: bool) -> String {
    let mut lines = vec![format!("éléments cachés (.*): {}", if hidden { "ignorés" } else { "indexés" })];
    lines.extend(names.iter().map(|n| format!("  {n}")));
    if !stored {
        lines.push("(règles par défaut: la base n'en garde pas encore)".into());
    }
    lines.join("\n")
}

fn ignore_report_text(r: &IgnoreReport) -> String {
    let mut lines = vec![];
    if r.dry_run {
        lines.push("simulation (--dry-run): rien n'est écrit".to_owned());
    }
    if r.reset {
        lines.push("~ règles par défaut".into());
    }
    lines.extend(r.added.iter().map(|n| format!("+ {n}")));
    lines.extend(r.removed.iter().map(|n| format!("- {n}")));
    if let Some(h) = r.hidden {
        lines.push(format!("~ éléments cachés {}", if h { "ignorés" } else { "indexés" }));
    }
    if lines.len() == usize::from(r.dry_run) {
        lines.push("rien à changer".into());
    }
    lines.push(ignore_text(r.rules.hidden, &r.rules.names, r.rules.stored));
    lines.join("\n")
}

fn rule_report_text(r: &RuleReport) -> String {
    let mut lines = vec![];
    if r.dry_run {
        lines.push("simulation (--dry-run): rien n'est écrit".to_owned());
    }
    if let Some(rule) = &r.rule {
        let verb = match r.action {
            "added" => "+",
            "removed" => "-",
            _ => "~",
        };
        lines.push(format!("{verb} règle #{} {}  sous {}{}", rule.id, rule.pattern, rule.root, if rule.enabled { "" } else { " (désactivée)" }));
    }
    if let Some(n) = r.values_written {
        lines.push(format!("règles appliquées: {n} valeurs écrites"));
    }
    lines.extend(r.warnings.iter().map(|w| format!("attention: {w}")));
    lines.join("\n")
}

fn tags_of(a: &Args) -> Result<Vec<String>, String> {
    let tags: Vec<String> = a.values(&["t", "tag"]).iter().flat_map(|t| t.split(',').map(|s| s.trim().to_owned())).filter(|t| !t.is_empty()).collect();
    if tags.is_empty() {
        return Err("aucun tag: -t TAG".into());
    }
    Ok(tags)
}

/// A report as lines: `+` added, `-` removed, `~` changed
pub fn report_text(r: &Report) -> String {
    let mut lines: Vec<String> = r
        .changes
        .iter()
        .map(|c| match c {
            Change::TagCreated { tag } => format!("+ tag {tag}"),
            Change::Tagged { path, tag } => format!("{path}: + {tag}"),
            Change::Untagged { path, tag } => format!("{path}: - {tag}"),
            Change::TagRenamed { tag, to } => format!("~ tag {tag} → {to}"),
            Change::TagMoved { tag, parent } => format!("~ tag {tag} sous {}", parent.as_deref().unwrap_or("(premier niveau)")),
            Change::TagRecolored { tag, color } => format!("~ tag {tag} {color}"),
            Change::TagDeleted { tag, items } => format!("- tag {tag} ({items} éléments)"),
            Change::PropertyCreated { property, ty } => format!("+ propriété {property} ({ty})"),
            Change::OptionAdded { property, option } => format!("+ option {property}: {option}"),
            Change::OptionRenamed { property, option, to } => format!("~ option {property}: {option} → {to}"),
            Change::OptionMerged { property, from, into, items } => format!("~ option {property}: {from} fusionnée dans {into} ({items} éléments)"),
            Change::OptionRemoved { property, option, items } => format!("- option {property}: {option} ({items} éléments)"),
            Change::ValueSet { path, property, value, previous } => match previous {
                Some(p) => format!("{path}: {property} = {value} (avant: {p})"),
                None => format!("{path}: {property} = {value}"),
            },
            Change::ValueRemoved { path, property, previous } => format!("{path}: - {property} (était {previous})"),
        })
        .collect();
    if lines.is_empty() {
        lines.push("rien à changer".into());
    }
    if r.unchanged > 0 {
        lines.push(format!("({} déjà ainsi)", r.unchanged));
    }
    for w in &r.warnings {
        lines.push(format!("attention: {w}"));
    }
    if r.dry_run {
        lines.insert(0, "simulation (--dry-run): rien n'est écrit".into());
    }
    lines.join("\n")
}
