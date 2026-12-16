//! `cargo xtask <command>`: the tooling of the repository, in Rust.
//!
//! ```text
//! cargo xtask bundle-macos [--binary PATH] [--out DIR] [--name NAME] [--bundle-id ID] [--version V] [--no-dmg] [--link]
//!                           [--profile P]       (builds target/<P> first unless --binary; P is dist by default)
//! cargo xtask install-linux [--profile P] [--prefix DIR] [--uninstall]   (menu entry and taskbar pinning)
//! cargo xtask shellext install|uninstall|status [--program PATH]      (Windows 11: "Ouvrir avec Finder")
//! cargo xtask debug [FOLDER] [--log FILE] [--profile P]               (builds target/<P>, runs it with --debug)
//! cargo xtask shots [--profile P] [--only A,B] [--out DIR] [--compare DIR]   (the captures of xtask/shots.txt)
//! ```
//!
//! `--profile` is a cargo profile of the workspace: `dist` (fat LTO, the smallest that runs fast; slow to build),
//! `fast` (thin LTO, quick rebuilds), `small`, `release` or `dev`.

mod bundle_macos;
mod install_linux;
mod shellext;
mod shots;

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

/// The profile given by `--profile`, `dist` by default.
pub fn profile(args: &[String]) -> String {
    option(args, "--profile").unwrap_or_else(|| "dist".to_string())
}

/// `cargo build --profile <profile> -p finder-rs`, so that what is bundled or run is the code of the checkout (cargo
/// does nothing when the build is up to date). Returns the executable.
pub fn build_app(profile: &str) -> Result<PathBuf, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args(["build", "--profile", profile, "-p", "finder-rs"])
        .current_dir(repo())
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build --profile {profile} failed: {status}"));
    }
    // the folder of a profile is its name, except `dev` (target/debug)
    let dir = if profile == "dev" { "debug" } else { profile };
    let binary = repo().join("target").join(dir).join(if cfg!(windows) { "finder.exe" } else { "finder" });
    if binary.is_file() { Ok(binary) } else { Err(format!("{} not found after the build", binary.display())) }
}

/// `cargo build --profile <profile> -p finder-ctl`: the command line and MCP server of the tags and properties, put
/// beside the app in the bundle. Returns the executable.
pub fn build_ctl(profile: &str) -> Result<PathBuf, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .args(["build", "--profile", profile, "-p", "finder-ctl"])
        .current_dir(repo())
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("cargo build --profile {profile} -p finder-ctl failed: {status}"));
    }
    let dir = if profile == "dev" { "debug" } else { profile };
    let binary = repo().join("target").join(dir).join(if cfg!(windows) { "finder-ctl.exe" } else { "finder-ctl" });
    if binary.is_file() { Ok(binary) } else { Err(format!("{} not found after the build", binary.display())) }
}

fn debug(args: &[String]) -> Result<(), String> {
    let binary = build_app(&profile(args))?;
    // what is not `--profile P` goes to the application
    let mut rest = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--profile" {
            iter.next();
        } else {
            rest.push(arg);
        }
    }
    let status = std::process::Command::new(&binary)
        .arg("--debug")
        .args(rest)
        .status()
        .map_err(|e| format!("{}: {e}", binary.display()))?;
    if status.success() { Ok(()) } else { Err(format!("finder exited with {status}")) }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("bundle-macos") => bundle_macos::run(&args[1..]),
        Some("install-linux") => install_linux::run(&args[1..]),
        Some("shellext") => shellext::run(&args[1..]),
        Some("debug") => debug(&args[1..]),
        Some("shots") => shots::run_all(&args[1..]),
        _ => Err("usage: cargo xtask bundle-macos | install-linux | shellext install|uninstall|status | debug [folder] | shots".to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
