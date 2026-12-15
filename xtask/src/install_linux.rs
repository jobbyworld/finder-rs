//! `cargo xtask install-linux`: installs Finder for the current user on Linux (freedesktop: KDE, GNOME…), so that it
//! is in the menu of the applications and its window can be pinned to the taskbar.
//!
//! ```text
//! cargo xtask install-linux [--profile P] [--prefix DIR]   (builds target/<P> first; P is dist by default)
//! cargo xtask install-linux --uninstall [--prefix DIR]
//! ```
//!
//! `--prefix` is `~/.local` by default. Copied there: `bin/finder` and `bin/finder-ctl` (copies, not links: a later
//! build changes nothing until the task is run again), `share/icons/hicolor/256x256/apps/finder-rs.png` and
//! `share/applications/Finder.desktop`. The desktop entry has `StartupWMClass=Finder`, the `app_id` that
//! `finder-rs/src/main.rs` gives the window (Wayland) and its class (X11): the taskbar finds the launcher of a window by
//! it. The caches of the menus and icons are refreshed when their tools are there (`update-desktop-database`,
//! `gtk-update-icon-cache`, `kbuildsycoca6` / `kbuildsycoca5`).

use crate::{build_app, build_ctl, option, profile, repo};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The name of the icon in the theme (not `finder`, which an icon theme may already have for another program)
const ICON: &str = "finder-rs";
/// The desktop entry: its name (without `.desktop`) is the `app_id` of the window
const DESKTOP: &str = "Finder.desktop";

fn prefix(args: &[String]) -> Result<PathBuf, String> {
    if let Some(dir) = option(args, "--prefix") {
        return Ok(PathBuf::from(dir));
    }
    std::env::var_os("HOME").map(|home| Path::new(&home).join(".local")).ok_or_else(|| "HOME is not set".to_string())
}

fn desktop_entry(bin: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
Type=Application\n\
Name=Finder\n\
GenericName=Gestionnaire de fichiers\n\
Comment=Navigateur de fichiers et de notes (finder-rs)\n\
Exec={} %f\n\
Icon={ICON}\n\
Terminal=false\n\
Categories=System;FileTools;FileManager;\n\
StartupWMClass=Finder\n",
        bin.join("finder").display()
    )
}

fn install_file(from: &Path, to: &Path, mode: u32) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // removed first: copying over an executable that runs fails (« Text file busy »); the running one keeps its inode
    let _ = std::fs::remove_file(to);
    std::fs::copy(from, to).map_err(|e| format!("{} → {}: {e}", from.display(), to.display()))?;
    set_mode(to, mode)?;
    println!("  {}", to.display());
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

/// Runs a tool that refreshes a cache, if it is installed; its failure is not an error
fn refresh(program: &str, args: &[&str]) {
    let _ = Command::new(program).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

fn refresh_caches(share: &Path) {
    let applications = share.join("applications");
    let hicolor = share.join("icons/hicolor");
    refresh("update-desktop-database", &[&applications.to_string_lossy()]);
    refresh("gtk-update-icon-cache", &["-f", "-t", &hicolor.to_string_lossy()]);
    // KDE: the menu and the taskbar read the sycoca database
    refresh("kbuildsycoca6", &[]);
    refresh("kbuildsycoca5", &[]);
}

pub fn run(args: &[String]) -> Result<(), String> {
    if !cfg!(target_os = "linux") {
        return Err("install-linux is for Linux (macOS: cargo xtask bundle-macos)".to_string());
    }
    let prefix = prefix(args)?;
    let bin = prefix.join("bin");
    let share = prefix.join("share");
    let icon = share.join("icons/hicolor/256x256/apps").join(format!("{ICON}.png"));
    let desktop = share.join("applications").join(DESKTOP);

    if args.iter().any(|a| a == "--uninstall") {
        for path in [bin.join("finder"), bin.join("finder-ctl"), icon, desktop] {
            match std::fs::remove_file(&path) {
                Ok(()) => println!("removed {}", path.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
        refresh_caches(&share);
        return Ok(());
    }

    let profile = profile(args);
    let app = build_app(&profile)?;
    let ctl = build_ctl(&profile)?;
    println!("installing in {}", prefix.display());
    install_file(&app, &bin.join("finder"), 0o755)?;
    install_file(&ctl, &bin.join("finder-ctl"), 0o755)?;
    install_file(&repo().join("assets/app_icon/finder_256.png"), &icon, 0o644)?;
    std::fs::create_dir_all(desktop.parent().expect("in applications")).map_err(|e| e.to_string())?;
    std::fs::write(&desktop, desktop_entry(&bin)).map_err(|e| format!("{}: {e}", desktop.display()))?;
    println!("  {}", desktop.display());
    refresh_caches(&share);
    println!("Finder is in the menu of the applications; start it, then pin it to the taskbar from its icon.");
    Ok(())
}
