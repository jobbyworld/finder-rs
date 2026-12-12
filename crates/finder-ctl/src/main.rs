//! `finder-ctl`: the tags and the meta properties of the Finder (`tags.db`) from a terminal, and an MCP server over
//! stdio (`finder-ctl mcp`) so that Claude can read and change them. Every change goes through
//! `finder_store::ops` (checked whole before it is written, the front matter of the notes kept in step); the app
//! running sees it within a second (it follows `PRAGMA data_version`).

mod cli;
mod guide;
mod mcp;

use std::path::PathBuf;

use finder_store::tagstore::TagStore;

/// Opens the base: `--db`, else `FINDER_TAGS`, else the one of the app
pub fn open(db: Option<&PathBuf>) -> Result<TagStore, String> {
    let path = db.cloned().unwrap_or_else(finder_store::tagstore::default_path);
    TagStore::open(Some(&path)).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("mcp") => {
            let db = cli::Args::parse(&args[1..]).value("db").map(PathBuf::from);
            mcp::serve(db)
        }
        _ => cli::run(&args),
    };
    std::process::exit(code);
}
