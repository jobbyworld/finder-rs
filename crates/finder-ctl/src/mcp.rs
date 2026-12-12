//! The MCP server of `finder-ctl` (Model Context Protocol, JSON-RPC 2.0, one message per line on stdin and stdout):
//! `initialize`, `ping`, `tools/list` and `tools/call`. The tools read and change the tags and the meta properties
//! through `finder_store::ops`; the writes are checked whole before anything is written, and can be dry runs.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use finder_store::indexops::{self, IgnoreChange, RuleChange};
use finder_store::ops::{self, Batch, FindQuery, Op};
use finder_store::tagstore::TagStore;
use serde_json::{json, Value as Json};

const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "\
Finder (finder-rs) keeps tags and meta properties of files and folders in its SQLite base; these tools read and change \
them, and the running app shows the changes within a second.
- A tag is named by its path in the tree, `Travail/Facture` (case ignored); a single name is enough when it is unique. \
An item also has the tags of the folders above it (how: folder) and the parents of its tags (how: parent).
- A property is named by its name; a value is given as a person types it: a choice by its option label (several \
labels in an array for a property that takes several), a number, true/false or oui/non, a date `15/03/2026`, \
`2026-03-15` or `demain`. null removes a value. A folder's value is inherited by what it holds.
- Call `guide` (topic `start`) once before working, and `property_help` before writing a property you have not \
written yet: they give the formats, examples and the values already in use. Closed lists refuse unknown labels \
unless create_options is true.
- Every write takes dry_run: it returns the changes without writing. A batch (apply) is checked whole and written in \
one transaction, or not at all. Paths are absolute (or ~/...) and must exist unless allow_missing.
- find_files searches the app's index (the folders shown or indexed in the app), not the whole disk. index_status says \
what the index knows of a folder; index_folder records a folder and everything under it, leaving out what \
index_ignore_list names (index_ignore_set changes it, index_check says why a path is left out). Property rules \
(property_rules_*) read folder names into properties: `{Client}/{Projet}` under a root; preview before adding. \
Guide topic `index` explains both.";

fn tools() -> Json {
    let paths = json!({"type": "array", "items": {"type": "string"}, "description": "absolute paths of files or folders (~ allowed)"});
    let dry = json!({"type": "boolean", "description": "return the changes without writing them", "default": false});
    let missing = json!({"type": "boolean", "description": "accept paths that are not on the disk", "default": false});
    let values = json!({
        "type": "object",
        "description": "property name -> value: a string as typed in the app, a number, a boolean, an array of option labels, or null to remove",
        "additionalProperties": {"type": ["string", "number", "boolean", "array", "null"], "items": {"type": "string"}}
    });
    json!([
        {
            "name": "guide",
            "title": "Guide of this server",
            "description": "How to use these tools: call it once with topic `start` before working. Topics: start (the order of work), tags (the tree, inheritance), properties (types, lists, inheritance), values (how to write each type, with examples), find (the search and its conditions), batch (apply and all its operations), recipes (common requests), index (indexing a folder, the folders left out, the property rules). Without topic: the list.",
            "inputSchema": {"type": "object", "properties": {"topic": {"type": "string", "enum": ["start", "tags", "properties", "values", "find", "batch", "recipes", "index"]}}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "property_help",
            "title": "What a property takes",
            "description": "For one property: its definition, the formats it reads with examples that are valid for it, what to know (inheritance, shared list, links) and the values already used in the base, most used first. Call it before writing a property for the first time.",
            "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "tags_list",
            "title": "List the tags",
            "description": "Every tag in the order of the tree: path, color, depth and how many items have it put on them.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "tags_of",
            "title": "Tags of items",
            "description": "The tags of files or folders: their own ones, and unless own_only those of their folders (how: folder) and the parents of their tags (how: parent).",
            "inputSchema": {"type": "object", "properties": {"paths": paths, "own_only": {"type": "boolean", "default": false}}, "required": ["paths"]},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "tags_find",
            "title": "Items with a tag",
            "description": "The files and folders a tag is put on (with the tags under it unless exact). The items inside a tagged folder are not listed: they have the tag by the folder.",
            "inputSchema": {"type": "object", "properties": {"tag": {"type": "string"}, "exact": {"type": "boolean", "default": false}}, "required": ["tag"]},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "properties_list",
            "title": "List the properties",
            "description": "The meta properties: name, type (text, longtext, number, bool, date, choice, formula), options of a list and whether it is open or takes several, unit, formula, and how many items hold a value.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "properties_of",
            "title": "Property values of items",
            "description": "The values of the properties on files or folders as the app shows them: own, inherited from a folder (from), a summary of what a folder holds, formulas. own_only: only the values put on the items themselves.",
            "inputSchema": {"type": "object", "properties": {"paths": paths, "own_only": {"type": "boolean", "default": false}}, "required": ["paths"]},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "find_files",
            "title": "Search the index",
            "description": "Searches the app's index of files by part of the name, folder, kind, tag and conditions on properties: `Statut=Validé`, `Montant>=100`, `Échéance<=31/12/2026`, `Client~dupont` (contains), `Statut` (has a value), `!Statut` (has none).",
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string"},
                "under": {"type": "string", "description": "folder searched with its sub-folders"},
                "kind": {"type": "string", "enum": ["all", "files", "folders", "pdf", "image"]},
                "tag": {"type": "string"},
                "where": {"type": "array", "items": {"type": "string"}},
                "limit": {"type": "integer", "default": 200}
            }},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "tags_add",
            "title": "Put tags on items",
            "description": "Puts tags on files or folders. create makes the tags that do not exist (with the levels above them).",
            "inputSchema": {"type": "object", "properties": {"paths": paths, "tags": {"type": "array", "items": {"type": "string"}}, "create": {"type": "boolean", "default": false}, "dry_run": dry, "allow_missing": missing}, "required": ["paths", "tags"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}
        },
        {
            "name": "tags_remove",
            "title": "Take tags off items",
            "description": "Takes tags put on files or folders off them (a tag they have by a folder stays: take it off the folder).",
            "inputSchema": {"type": "object", "properties": {"paths": paths, "tags": {"type": "array", "items": {"type": "string"}}, "dry_run": dry}, "required": ["paths", "tags"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true}
        },
        {
            "name": "properties_set",
            "title": "Set property values",
            "description": "Puts values of properties on files or folders (a markdown note also gets them in its front matter). mode add/remove adds or removes options of a list that takes several. create_options adds unknown labels to a closed list.",
            "inputSchema": {"type": "object", "properties": {
                "paths": paths, "values": values,
                "mode": {"type": "string", "enum": ["replace", "add", "remove"], "default": "replace"},
                "create_options": {"type": "boolean", "default": false}, "dry_run": dry, "allow_missing": missing
            }, "required": ["paths", "values"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true}
        },
        {
            "name": "properties_unset",
            "title": "Remove property values",
            "description": "Removes the own values of properties from files or folders.",
            "inputSchema": {"type": "object", "properties": {"paths": paths, "properties": {"type": "array", "items": {"type": "string"}}, "dry_run": dry}, "required": ["paths", "properties"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true}
        },
        {
            "name": "apply",
            "title": "Apply a batch",
            "description": "Runs several operations as one: checked whole, then written in one transaction, or nothing. Each op is an object with \"op\": \
tag {paths, tags, create}, untag {paths, tags}, set {paths, values, mode, create_options}, unset {paths, properties}, \
create_tag {tag, color}, rename_tag {tag, name}, move_tag {tag, parent}, recolor_tag {tag, color}, delete_tag {tag}, \
create_property {name, type, description, options, multiple, open, unit, time, range, formula}, \
add_option {property, option}, rename_option {property, option, to}, merge_option {property, from, into}, remove_option {property, option}.",
            "inputSchema": {"type": "object", "properties": {
                "ops": {"type": "array", "items": {"type": "object", "properties": {"op": {"type": "string"}}, "required": ["op"]}},
                "dry_run": dry, "allow_missing": missing
            }, "required": ["ops"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": true}
        },
        {
            "name": "index_status",
            "title": "What the index knows",
            "description": "Without path: the totals of the index and the folders it started from (the folders read whose parent never was), with their entries. With path: whether the index has it, when the folder was last read, how many entries are under it and how many sub-folders were never read, and the rule that leaves it out if any.",
            "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "limit": {"type": "integer", "default": 50, "description": "most starting folders listed"}}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "index_folder",
            "title": "Index a folder",
            "description": "Records a folder and everything under it in the index, as the app's action Indexer le dossier: links not followed, the front matter of the notes and the PDF metadata read, what the ignore rules name left out; then the property rules are applied. Can take a while on a big folder. dry_run walks without writing: what would be recorded and what the rules leave out (first 50).",
            "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "dry_run": dry}, "required": ["path"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}
        },
        {
            "name": "index_check",
            "title": "Is a path left out",
            "description": "For each path: whether the indexation leaves it out (it or a folder above it), by which rule and at which folder, and whether the index has it.",
            "inputSchema": {"type": "object", "properties": {"paths": paths}, "required": ["paths"]},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "index_ignore_list",
            "title": "Folders left out of the indexation",
            "description": "The ignore rules of the indexation, shared with the app: hidden (entries starting with a dot) and names: a folder name (case ignored, * at the start and/or the end: *.app, cache*) or the start of a path (/Volumes/Backup: everything under it). stored false: the defaults.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "index_ignore_set",
            "title": "Change the folders left out",
            "description": "Adds or removes ignore rules, sets hidden, or resets to the defaults (applied first). Checked whole: removing a rule that is not there writes nothing. Folders already in the index stay: index their parent again to drop them.",
            "inputSchema": {"type": "object", "properties": {
                "add": {"type": "array", "items": {"type": "string"}},
                "remove": {"type": "array", "items": {"type": "string"}},
                "hidden": {"type": "boolean"},
                "reset": {"type": "boolean", "default": false},
                "dry_run": dry
            }},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}
        },
        {
            "name": "property_rules_list",
            "title": "List the property rules",
            "description": "The property rules: under a root folder, the folder names are read with a pattern (`{Client}/{Projet}`: the first level below the root is the Client, the next the Projet) into properties of those names. Each with its id, name, enabled, the properties it names, the unknown ones, and how many values it wrote.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "property_rules_preview",
            "title": "Preview a property rule",
            "description": "What a pattern under a root would give the folders the index knows (index the root first): the number of folders and a sample with each value and whether the property takes it. Pattern: `{Prop}` per level; `*` or `_` any folder, no value; plain text a folder of that name; `[Statut=Terminé]` after a level sets a value; `{Projet!Archives|Old}` refuses those names.",
            "inputSchema": {"type": "object", "properties": {"root": {"type": "string"}, "pattern": {"type": "string"}, "limit": {"type": "integer", "default": 20}}, "required": ["root", "pattern"]},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "property_rules_add",
            "title": "Add a property rule",
            "description": "Adds a property rule and (unless apply is false) applies all the rules to the folders of the index. A value typed by a person is never replaced. Create the properties the pattern names first.",
            "inputSchema": {"type": "object", "properties": {"root": {"type": "string"}, "pattern": {"type": "string"}, "name": {"type": "string"}, "apply": {"type": "boolean", "default": true}, "dry_run": dry}, "required": ["root", "pattern"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": false}
        },
        {
            "name": "property_rules_update",
            "title": "Change a property rule",
            "description": "Enables, disables, renames a rule or changes its pattern or root (rule: its id, name or pattern), then applies the rules unless apply is false (a disabled rule's values go away).",
            "inputSchema": {"type": "object", "properties": {
                "rule": {"type": "string"}, "enabled": {"type": "boolean"}, "name": {"type": "string"}, "pattern": {"type": "string"}, "root": {"type": "string"},
                "apply": {"type": "boolean", "default": true}, "dry_run": dry
            }, "required": ["rule"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": true}
        },
        {
            "name": "property_rules_remove",
            "title": "Remove a property rule",
            "description": "Removes a rule (its id, name or pattern) and the values it wrote; values typed by a person stay.",
            "inputSchema": {"type": "object", "properties": {"rule": {"type": "string"}, "dry_run": dry}, "required": ["rule"]},
            "annotations": {"readOnlyHint": false, "destructiveHint": true}
        },
        {
            "name": "property_rules_apply",
            "title": "Apply the property rules",
            "description": "Applies every enabled rule again to the folders of the index (after an indexation or a change of properties).",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}
        }
    ])
}

/// Serves until stdin closes; the code the process ends with
pub fn serve(db: Option<PathBuf>) -> i32 {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut store: Option<TagStore> = None;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Json>(&line) {
            Ok(Json::Array(batch)) => {
                let answers: Vec<Json> = batch.iter().filter_map(|m| handle(m, &db, &mut store)).collect();
                (!answers.is_empty()).then(|| Json::Array(answers))
            }
            Ok(message) => handle(&message, &db, &mut store),
            Err(e) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}})),
        };
        if let Some(answer) = answer {
            if writeln!(stdout, "{answer}").and_then(|_| stdout.flush()).is_err() {
                break;
            }
        }
    }
    0
}

/// The answer to a message; none for a notification
pub fn handle(message: &Json, db: &Option<PathBuf>, store: &mut Option<TagStore>) -> Option<Json> {
    let id = message.get("id").cloned();
    let method = message.get("method").and_then(Json::as_str).unwrap_or_default();
    let params = message.get("params").cloned().unwrap_or(Json::Null);
    let result: Result<Json, (i64, String)> = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Json::as_str).unwrap_or(PROTOCOLS[0]);
            let version = PROTOCOLS.iter().find(|p| **p == asked).copied().unwrap_or(PROTOCOLS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "finder", "title": "Finder: tags et propriétés", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Json::as_str).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            Ok(match call(name, &args, db, store) {
                Ok(value) => {
                    // a page of the guide is given as its text, the rest as JSON
                    let text = match (name, value.get("text").and_then(Json::as_str)) {
                        ("guide", Some(t)) => t.to_owned(),
                        _ => serde_json::to_string_pretty(&value).unwrap_or_default(),
                    };
                    json!({"content": [{"type": "text", "text": text}], "structuredContent": value, "isError": false})
                }
                Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
            })
        }
        m if m.starts_with("notifications/") => return None,
        "" => Err((-32600, "invalid request".into())),
        other => Err((-32601, format!("method not found: {other}"))),
    };
    let id = id?;
    Some(match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    })
}

fn arg<T: serde::de::DeserializeOwned + Default>(args: &Json, name: &str) -> Result<T, String> {
    match args.get(name) {
        None | Some(Json::Null) => Ok(T::default()),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("{name}: {e}")),
    }
}

fn required<T: serde::de::DeserializeOwned>(args: &Json, name: &str) -> Result<T, String> {
    let v = args.get(name).filter(|v| !v.is_null()).ok_or_else(|| format!("argument manquant: {name}"))?;
    serde_json::from_value(v.clone()).map_err(|e| format!("{name}: {e}"))
}

/// Wraps a list in an object (the structured content of a tool is an object)
fn listed(key: &str, value: impl serde::Serialize) -> Result<Json, String> {
    Ok(json!({ key: serde_json::to_value(value).map_err(|e| e.to_string())? }))
}

fn to_json(value: impl serde::Serialize) -> Result<Json, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// A rule named by its id (a number or a string) or its name
fn rule_name(args: &Json) -> Result<String, String> {
    match args.get("rule") {
        Some(Json::Number(n)) => Ok(n.to_string()),
        Some(Json::String(t)) => Ok(t.clone()),
        _ => Err("argument manquant: rule".into()),
    }
}

fn call(name: &str, args: &Json, db: &Option<PathBuf>, store: &mut Option<TagStore>) -> Result<Json, String> {
    // the guide needs no base
    if name == "guide" {
        let text = crate::guide::page(arg::<Option<String>>(args, "topic")?.as_deref())?;
        return Ok(json!({ "text": text }));
    }
    if store.is_none() {
        *store = Some(crate::open(db.as_ref())?);
    }
    let s = store.as_mut().ok_or("base non ouverte")?;
    let write = |s: &mut TagStore, ops: Vec<Op>| -> Result<Json, String> {
        let batch = Batch { dry_run: arg(args, "dry_run")?, allow_missing: arg(args, "allow_missing")?, ops };
        serde_json::to_value(ops::apply(s, &batch)?).map_err(|e| e.to_string())
    };
    match name {
        "tags_list" => listed("tags", ops::tags(s)),
        "tags_of" => listed("items", ops::tags_of(s, &required::<Vec<String>>(args, "paths")?, !arg::<bool>(args, "own_only")?)?),
        "tags_find" => listed("paths", ops::tagged(s, &required::<String>(args, "tag")?, arg(args, "exact")?)?),
        "properties_list" => listed("properties", ops::props(s)),
        "property_help" => serde_json::to_value(ops::prop_help(s, &required::<String>(args, "name")?)?).map_err(|e| e.to_string()),
        "properties_of" => listed("items", ops::props_of(s, &required::<Vec<String>>(args, "paths")?, !arg::<bool>(args, "own_only")?)?),
        "find_files" => {
            let q: FindQuery = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
            serde_json::to_value(ops::find(s, &q)?).map_err(|e| e.to_string())
        }
        "tags_add" => write(s, vec![Op::Tag { paths: required(args, "paths")?, tags: required(args, "tags")?, create: arg(args, "create")? }]),
        "tags_remove" => write(s, vec![Op::Untag { paths: required(args, "paths")?, tags: required(args, "tags")? }]),
        "properties_set" => write(s, vec![Op::Set { paths: required(args, "paths")?, values: required(args, "values")?, create_options: arg(args, "create_options")?, mode: arg(args, "mode")? }]),
        "properties_unset" => write(s, vec![Op::Unset { paths: required(args, "paths")?, properties: required(args, "properties")? }]),
        "apply" => write(s, required(args, "ops")?),
        "index_status" => match arg::<Option<String>>(args, "path")? {
            Some(path) => to_json(indexops::folder_status(s, &path)?),
            None => to_json(indexops::status(s, arg(args, "limit")?)),
        },
        "index_folder" => to_json(indexops::index(s, &required::<String>(args, "path")?, arg(args, "dry_run")?)?),
        "index_check" => listed("paths", indexops::check(s, &required::<Vec<String>>(args, "paths")?)?),
        "index_ignore_list" => to_json(indexops::ignore_rules(s)),
        "index_ignore_set" => {
            let change: IgnoreChange = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
            to_json(indexops::set_ignore(s, &change)?)
        }
        "property_rules_list" => listed("rules", indexops::rules(s)),
        "property_rules_preview" => to_json(indexops::preview(s, &required::<String>(args, "root")?, &required::<String>(args, "pattern")?, arg(args, "limit")?)?),
        "property_rules_add" => to_json(indexops::add_rule(
            s,
            &required::<String>(args, "root")?,
            &required::<String>(args, "pattern")?,
            &arg::<String>(args, "name")?,
            arg::<Option<bool>>(args, "apply")?.unwrap_or(true),
            arg(args, "dry_run")?,
        )?),
        "property_rules_update" => {
            let change = RuleChange { enabled: arg(args, "enabled")?, name: arg(args, "name")?, pattern: arg(args, "pattern")?, root: arg(args, "root")? };
            to_json(indexops::update_rule(s, &rule_name(args)?, &change, arg::<Option<bool>>(args, "apply")?.unwrap_or(true), arg(args, "dry_run")?)?)
        }
        "property_rules_remove" => to_json(indexops::remove_rule(s, &rule_name(args)?, arg(args, "dry_run")?)?),
        "property_rules_apply" => {
            let (written, unknown) = indexops::apply_rules(s);
            Ok(json!({"values_written": written, "unknown_properties": unknown}))
        }
        other => Err(format!("outil inconnu: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(store: &mut Option<TagStore>, message: Json) -> Json {
        handle(&message, &None, store).expect("an answer")
    }

    fn call_tool(store: &mut Option<TagStore>, name: &str, arguments: Json) -> Json {
        ask(store, json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": arguments}}))["result"].clone()
    }

    #[test]
    fn the_server_says_its_tools_and_runs_them_on_the_base() {
        let mut store = Some(TagStore::open(Some(std::path::Path::new(":memory:"))).unwrap());
        let init = ask(&mut store, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}));
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}), &None, &mut store).is_none());
        let list = ask(&mut store, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"properties_set") && names.contains(&"apply") && names.contains(&"guide"));
        let guide = call_tool(&mut store, "guide", json!({"topic": "start"}));
        assert!(guide["content"][0]["text"].as_str().unwrap().starts_with("# start"));

        let made = call_tool(&mut store, "apply", json!({"ops": [
            {"op": "create_property", "name": "Statut", "type": "choice", "options": ["À faire", "Fini"]},
            {"op": "tag", "paths": ["/x/a.pdf"], "tags": ["Travail/Facture"], "create": true}
        ], "allow_missing": true}));
        assert_eq!(made["isError"], false, "{made}");
        let set = call_tool(&mut store, "properties_set", json!({"paths": ["/x/a.pdf"], "values": {"Statut": "Fini"}, "allow_missing": true}));
        assert_eq!(set["structuredContent"]["changes"][0]["change"], "value_set");
        let help = call_tool(&mut store, "property_help", json!({"name": "statut"}));
        assert_eq!(help["structuredContent"]["examples"][0], "À faire");
        let of = call_tool(&mut store, "properties_of", json!({"paths": ["/x/a.pdf"]}));
        assert_eq!(of["structuredContent"]["items"][0]["values"][0]["value"], "Fini");
        let tags = call_tool(&mut store, "tags_of", json!({"paths": ["/x/a.pdf"], "own_only": true}));
        assert_eq!(tags["structuredContent"]["items"][0]["tags"][0]["tag"], "Travail/Facture");
        // an error is a result of the tool, not of the protocol
        let bad = call_tool(&mut store, "properties_set", json!({"paths": ["/x/a.pdf"], "values": {"Statut": "Inconnu"}, "allow_missing": true}));
        assert_eq!(bad["isError"], true);
        let unknown = ask(&mut store, json!({"jsonrpc": "2.0", "id": 9, "method": "nope"}));
        assert_eq!(unknown["error"]["code"], -32601);
    }

    #[test]
    fn the_index_tools_read_and_change_the_rules() {
        let mut store = Some(TagStore::open(Some(std::path::Path::new(":memory:"))).unwrap());
        let tools = ask(&mut store, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
        assert!(tools["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "index_folder"));
        let list = call_tool(&mut store, "index_ignore_list", json!({}));
        assert_eq!(list["structuredContent"]["stored"], false);
        let set = call_tool(&mut store, "index_ignore_set", json!({"add": ["Archives"], "hidden": false}));
        assert_eq!(set["isError"], false, "{set}");
        assert_eq!(set["structuredContent"]["rules"]["stored"], true);
        let checked = call_tool(&mut store, "index_check", json!({"paths": ["/x/archives/a.pdf", "/x/.git"]}));
        let paths = &checked["structuredContent"]["paths"];
        assert_eq!((paths[0]["rule"].as_str(), paths[1]["ignored"].as_bool()), (Some("Archives"), Some(false)));
        let bad = call_tool(&mut store, "property_rules_preview", json!({"root": "/x", "pattern": "rien"}));
        assert_eq!(bad["isError"], true);
        let rules = call_tool(&mut store, "property_rules_list", json!({}));
        assert_eq!(rules["structuredContent"]["rules"], json!([]));
        let memory = call_tool(&mut store, "index_folder", json!({"path": std::env::temp_dir()}));
        assert_eq!(memory["isError"], true, "a base in memory is not indexed");
    }
}
