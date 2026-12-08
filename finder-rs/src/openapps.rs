//! "Ouvrir dans Zed / Typora / Claude": detection of the installed application (macOS, Windows,
//! Linux) and the command that opens the targets (the same as `zed_command`, `typora_command`,
//! `open_in_claude`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// A macOS application in /Applications or ~/Applications
pub fn app_installed(name: &str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let mut bases = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME") {
        bases.push(PathBuf::from(home).join("Applications"));
    }
    bases.iter().any(|b| b.join(format!("{name}.app")).exists())
}

/// The first of these programs found in the PATH
fn which(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) { &["", ".exe", ".cmd", ".bat"] } else { &[""] };
    for dir in std::env::split_paths(&path) {
        for name in names {
            for ext in exts {
                let candidate = dir.join(format!("{name}{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// A command and its fixed arguments
pub type Launcher = Vec<String>;

fn strings(items: &[&str]) -> Launcher {
    items.iter().map(|s| s.to_string()).collect()
}

fn zed_command_uncached() -> Option<Launcher> {
    if app_installed("Zed") {
        return Some(strings(&["open", "-a", "Zed"])); // never blocks, the CLI is often not installed
    }
    which(&["zed", "zeditor"]).map(|p| vec![p.to_string_lossy().into_owned()])
}

fn typora_command_uncached() -> Option<Launcher> {
    if app_installed("Typora") {
        return Some(strings(&["open", "-a", "Typora"]));
    }
    let mut candidates: Vec<PathBuf> = which(&["typora"]).into_iter().collect();
    if cfg!(windows) {
        for base in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(dir) = std::env::var_os(base) {
                candidates.push(Path::new(&dir).join("Programs/Typora/Typora.exe"));
                candidates.push(Path::new(&dir).join("Typora/Typora.exe"));
            }
        }
    }
    candidates.into_iter().find(|p| p.exists()).map(|p| vec![p.to_string_lossy().into_owned()])
}

/// The command that opens files in Zed, None when it is not installed (looked up once)
pub fn zed_command() -> Option<&'static Launcher> {
    static CACHE: OnceLock<Option<Launcher>> = OnceLock::new();
    CACHE.get_or_init(zed_command_uncached).as_ref()
}

/// The command that opens files in Typora, None when it is not installed (looked up once)
pub fn typora_command() -> Option<&'static Launcher> {
    static CACHE: OnceLock<Option<Launcher>> = OnceLock::new();
    CACHE.get_or_init(typora_command_uncached).as_ref()
}

/// Claude Desktop: on macOS when installed, on Windows always
pub fn claude_available() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| cfg!(windows) || app_installed("Claude"))
}

pub fn launch(command: &Launcher, targets: &[PathBuf]) {
    if let Some((program, args)) = command.split_first() {
        let _ = Command::new(program).args(args).args(targets).spawn();
    }
}

/// Opens a new window of the terminal of the system in `folder`: PowerShell on Windows, Terminal on macOS,
/// the first terminal found elsewhere.
pub fn open_terminal(folder: &Path) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").args(["-a", "Terminal"]).arg(folder).spawn();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        // Windows Terminal, new window with the default profile; the folder is passed to `-d` (a new window
        // is the default of `wt`), without the `\\?\` prefix. Without `wt`: a console of PowerShell.
        let text = folder.to_string_lossy();
        let text = text.strip_prefix("\\\\?\\").unwrap_or(&text).replace('/', "\\");
        if Command::new("wt.exe").arg("-d").arg(&text).spawn().is_err() {
            let _ = Command::new("powershell.exe").args(["-NoLogo", "-NoExit"]).current_dir(&text).creation_flags(CREATE_NEW_CONSOLE).spawn();
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        for terminal in ["x-terminal-emulator", "gnome-terminal", "konsole", "xfce4-terminal", "xterm"] {
            if Command::new(terminal).current_dir(folder).spawn().is_ok() {
                break;
            }
        }
    }
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|e| matches!(e.to_string_lossy().to_lowercase().as_str(), "md" | "markdown"))
}

/// Opens an URL with the application the OS registered for its scheme. eframe's native backends
/// ignore `Context::open_url` for a custom scheme such as `claude://`, so the OS is asked directly.
pub fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(url).spawn();
    #[cfg(windows)]
    let _ = Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(url).spawn();
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = Command::new("xdg-open").arg(url).spawn();
}

/// `claude://code/new?folder=...` or `claude://cowork/new?folder=...`
pub fn claude_url(mode: &str, folder: &Path) -> String {
    let mut out = String::new();
    for b in folder.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    format!("claude://{mode}/new?folder={out}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_percent_encoded() {
        assert_eq!(claude_url("code", Path::new("/a b/é")), "claude://code/new?folder=%2Fa%20b%2F%C3%A9");
    }
}
