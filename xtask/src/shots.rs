//! `cargo xtask shots [--profile P] [--only NAME,...] [--out DIR] [--compare DIR]`: the captures of the look.
//!
//! Each line of `xtask/shots.txt` is run in a home of its own (`target/shots/home/NAME`, made fresh: the default
//! layout and settings, an empty base), with `FINDER_SHOT`: the app saves its window to `DIR/NAME.png` and quits.
//! With `--compare DIR`, each capture is compared to the one of the same name in DIR (byte for byte: a PNG that
//! differs is listed, to be looked at). The paths under the home are the ones of macOS, Linux and Windows.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

struct Shot {
    name: String,
    folder: PathBuf,
    env: Vec<(String, String)>,
}

/// The lines of `shots.txt`: comments and empty lines left out
fn scenarios(repo: &Path) -> Result<Vec<Shot>, String> {
    let path = repo.join("xtask/shots.txt");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut shots = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut parts = line.split(';').map(str::trim);
        let name = parts.next().unwrap_or_default().to_owned();
        let folder = repo.join(parts.next().unwrap_or_default());
        let mut env = Vec::new();
        for part in parts {
            let (key, value) = part.split_once('=').ok_or_else(|| format!("{name}: « {part} » n'est pas KEY=value"))?;
            // a file given relative to the repository
            let value = if matches!(key.trim(), "FINDER_OPEN" | "FINDER_SELECT") && !value.trim().starts_with('/') { repo.join(value.trim()).to_string_lossy().into_owned() } else { value.trim().to_owned() };
            env.push((key.trim().to_owned(), value));
        }
        shots.push(Shot { name, folder, env });
    }
    Ok(shots)
}

/// Runs one capture; the app has 40 seconds
fn run(binary: &Path, shot: &Shot, home: &Path, out: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(home);
    std::fs::create_dir_all(home).map_err(|e| format!("{}: {e}", home.display()))?;
    let png = out.join(format!("{}.png", shot.name));
    let _ = std::fs::remove_file(&png);
    let mut command = Command::new(binary);
    command
        .arg(&shot.folder)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("APPDATA", home.join("AppData/Roaming"))
        .env("LOCALAPPDATA", home.join("AppData/Local"))
        .env("FINDER_TAGS", home.join("tags.db"))
        .env("FINDER_SHOT", &png)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for (key, value) in &shot.env {
        command.env(key, value);
    }
    let mut child = command.spawn().map_err(|e| format!("{}: {e}", binary.display()))?;
    let start = Instant::now();
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if start.elapsed() > Duration::from_secs(40) {
            let _ = child.kill();
            return Err(format!("{}: pas de capture en 40 s", shot.name));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if png.is_file() { Ok(()) } else { Err(format!("{}: l'app s'est arrêtée sans capture", shot.name)) }
}

pub fn run_all(args: &[String]) -> Result<(), String> {
    let repo = crate::repo();
    let binary = crate::build_app(&crate::option(args, "--profile").unwrap_or_else(|| "fast".to_owned()))?;
    let out = crate::option(args, "--out").map(PathBuf::from).unwrap_or_else(|| repo.join("target/shots"));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let only: Option<Vec<String>> = crate::option(args, "--only").map(|o| o.split(',').map(|s| s.trim().to_owned()).collect());
    let compare = crate::option(args, "--compare").map(PathBuf::from);
    let mut failed = Vec::new();
    let mut changed = Vec::new();
    for shot in scenarios(&repo)?.iter().filter(|s| only.as_ref().is_none_or(|o| o.contains(&s.name))) {
        let home = repo.join("target/shots/home").join(&shot.name);
        match run(&binary, shot, &home, &out) {
            Ok(()) => {
                let png = out.join(format!("{}.png", shot.name));
                let note = match &compare {
                    Some(dir) => match std::fs::read(dir.join(format!("{}.png", shot.name))) {
                        Ok(before) if std::fs::read(&png).is_ok_and(|now| now == before) => "identique",
                        Ok(_) => {
                            changed.push(shot.name.clone());
                            "DIFFÉRENTE"
                        }
                        Err(_) => "nouvelle",
                    },
                    None => "",
                };
                println!("{:<12} {} {note}", shot.name, png.display());
            }
            Err(message) => {
                println!("{:<12} ÉCHEC : {message}", shot.name);
                failed.push(shot.name.clone());
            }
        }
    }
    if !changed.is_empty() {
        println!("à regarder : {}", changed.join(", "));
    }
    if failed.is_empty() { Ok(()) } else { Err(format!("captures manquées : {}", failed.join(", "))) }
}
