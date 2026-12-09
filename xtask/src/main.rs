//! `cargo xtask <command>`: the tooling of the repository, in Rust.
//!
//! ```text
//! cargo xtask bundle-macos [--binary PATH] [--out DIR] [--name NAME] [--bundle-id ID] [--version V] [--no-dmg]
//!                                                                     (builds target/dist first unless --binary)
//! cargo xtask shellext install|uninstall|status [--program PATH]      (Windows 11: "Ouvrir avec Finder")
//! cargo xtask debug [FOLDER] [--log FILE]                             (builds target/dist, runs it with --debug)
//! ```

mod bundle_macos;
mod shellext;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The root of the repository (this crate is `xtask/` in it).
pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask is in the repository").to_path_buf()
}

/// The value after `--flag`, if given.
pub fn option(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

/// The version of the application, read from `finder-rs/Cargo.toml`.
pub fn app_version() -> String {
    let text = std::fs::read_to_string(repo().join("finder-rs/Cargo.toml")).unwrap_or_default();
    text.lines()
        .find_map(|l| l.strip_prefix("version = ").map(|v| v.trim().trim_matches('"').to_string()))
        .unwrap_or_else(|| "0.0.0".to_string())
}

/// `cargo build --profile dist -p finder-rs`, so that what is bundled or run is the code of the checkout (cargo
/// does nothing when the build is up to date).
pub fn build_dist() -> Result<(), String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args(["build", "--profile", "dist", "-p", "finder-rs"])
        .current_dir(repo())
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("cargo build --profile dist failed: {status}")) }
}

fn debug(args: &[String]) -> Result<(), String> {
    build_dist()?;
    let binary = repo().join("target/dist").join(if cfg!(windows) { "finder.exe" } else { "finder" });
    if !binary.is_file() {
        return Err(format!("{} not found (cargo build --profile dist -p finder-rs)", binary.display()));
    }
    let status = std::process::Command::new(&binary)
        .arg("--debug")
        .args(args)
        .status()
        .map_err(|e| format!("{}: {e}", binary.display()))?;
    if status.success() { Ok(()) } else { Err(format!("finder exited with {status}")) }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("bundle-macos") => bundle_macos::run(&args[1..]),
        Some("shellext") => shellext::run(&args[1..]),
        Some("debug") => debug(&args[1..]),
        _ => Err("usage: cargo xtask bundle-macos | shellext install|uninstall|status | debug [folder]".to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
