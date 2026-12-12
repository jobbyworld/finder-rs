//! `cargo xtask bundle-macos`: Finder.app (and a .dmg) from the executable of finder-rs. Without `--binary` it
//! first builds `target/<profile>/finder` (`cargo build --profile <profile> -p finder-rs`; `--profile`, `dist` by
//! default), so the bundle is never an old build.
//!
//! The bundle holds the executable, `finder-ctl` beside it (the tags and properties from a terminal, and the MCP
//! server: `Finder.app/Contents/MacOS/finder-ctl mcp`), an Info.plist, the icon and the style sheets: nothing else to
//! install. With `--binary`, a `finder-ctl` next to that executable is taken, if there is one. It is
//! signed ad hoc (`codesign -s -`), so on another Mac the first start asks the user to confirm in
//! System Settings > Privacy.
//!
//! `--link` makes a bundle for this Mac only: `Contents/MacOS/finder` is a symbolic link to the executable (absolute
//! path) and `Resources/style_sheets` one to `assets/style_sheets`, so a `cargo build` of the same profile is enough
//! to update the app (quit it and start it again). No `.dmg` and no signature of the bundle (codesign refuses a main
//! executable that is a link; the executable keeps the signature of the linker).

use crate::{app_version, build_app, build_ctl, option, profile, repo};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A symbolic link (`--link` makes a bundle for a Mac; the task compiles elsewhere so that its tests run there too)
#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn symlink(_target: &Path, _link: &Path) -> Result<(), String> {
    Err("--link needs a system with symbolic links (macOS)".to_owned())
}

fn run_tool(program: &str, args: &[&str]) -> Result<(), String> {
    let status = Command::new(program).args(args).status().map_err(|e| format!("{program}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{program} failed: {status}")) }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(())
}

fn info_plist(name: &str, bundle_id: &str, version: &str, icon: bool) -> String {
    let icon = if icon { "\t<key>CFBundleIconFile</key>\n\t<string>finder</string>\n" } else { "" };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n<dict>\n\
\t<key>CFBundleName</key>\n\t<string>{name}</string>\n\
\t<key>CFBundleDisplayName</key>\n\t<string>{name}</string>\n\
\t<key>CFBundleIdentifier</key>\n\t<string>{bundle_id}</string>\n\
\t<key>CFBundleVersion</key>\n\t<string>{version}</string>\n\
\t<key>CFBundleShortVersionString</key>\n\t<string>{version}</string>\n\
\t<key>CFBundleExecutable</key>\n\t<string>finder</string>\n\
\t<key>CFBundlePackageType</key>\n\t<string>APPL</string>\n\
\t<key>LSMinimumSystemVersion</key>\n\t<string>11.0</string>\n\
\t<key>NSHighResolutionCapable</key>\n\t<true/>\n\
\t<key>NSSupportsAutomaticGraphicsSwitching</key>\n\t<true/>\n\
\t<key>NSAppleEventsUsageDescription</key>\n\t<string>Finder moves files to the Trash through the system Finder.</string>\n\
{icon}</dict>\n</plist>\n"
    )
}

pub fn run(args: &[String]) -> Result<(), String> {
    let repo = repo();
    let binary = match option(args, "--binary") {
        Some(path) => PathBuf::from(path),
        None => build_app(&profile(args))?,
    };
    let out = option(args, "--out").map(PathBuf::from).unwrap_or_else(|| repo.join("dist"));
    let name = option(args, "--name").unwrap_or_else(|| "Finder".to_string());
    let bundle_id = option(args, "--bundle-id").unwrap_or_else(|| "org.finder-rs.Finder".to_string());
    let version = option(args, "--version").unwrap_or_else(app_version);
    if !binary.is_file() {
        return Err(format!("executable not found: {}", binary.display()));
    }
    let app = out.join(format!("{name}.app"));
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(|e| e.to_string())?;
    }
    let macos = app.join("Contents/MacOS");
    let resources = app.join("Contents/Resources");
    std::fs::create_dir_all(&macos).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&resources).map_err(|e| e.to_string())?;
    let link = args.iter().any(|a| a == "--link");
    if link {
        let target = binary.canonicalize().map_err(|e| format!("{}: {e}", binary.display()))?;
        symlink(&target, &macos.join("finder"))?;
    } else {
        std::fs::copy(&binary, macos.join("finder")).map_err(|e| e.to_string())?;
    }
    // finder-ctl beside the app: built with the same profile, or the one next to `--binary`
    let ctl = match option(args, "--binary") {
        Some(_) => Some(binary.with_file_name("finder-ctl")).filter(|p| p.is_file()),
        None => Some(build_ctl(&profile(args))?),
    };
    if let Some(ctl) = ctl {
        if link {
            let target = ctl.canonicalize().map_err(|e| format!("{}: {e}", ctl.display()))?;
            symlink(&target, &macos.join("finder-ctl"))?;
        } else {
            std::fs::copy(&ctl, macos.join("finder-ctl")).map_err(|e| e.to_string())?;
        }
    }
    let icon = repo.join("assets/app_icon/finder.icns");
    let has_icon = icon.is_file();
    if has_icon {
        std::fs::copy(&icon, resources.join("finder.icns")).map_err(|e| e.to_string())?;
    }
    // the style sheets the app can be themed with (it embeds a copy too; this folder lets one add or edit sheets)
    let sheets = repo.join("assets/style_sheets");
    if sheets.is_dir() && link {
        symlink(&sheets, &resources.join("style_sheets"))?;
    } else if sheets.is_dir() {
        copy_dir(&sheets, &resources.join("style_sheets"))?;
    }
    std::fs::write(app.join("Contents/Info.plist"), info_plist(&name, &bundle_id, &version, has_icon)).map_err(|e| e.to_string())?;
    if link {
        println!("-> {} (linked to {})", app.display(), binary.display());
        return Ok(());
    }
    run_tool("codesign", &["--force", "--deep", "-s", "-", &app.to_string_lossy()])?;
    println!("-> {}", app.display());
    if !args.iter().any(|a| a == "--no-dmg") {
        let dmg = out.join(format!("{name}.dmg"));
        let _ = std::fs::remove_file(&dmg);
        // `diskutil image create from` takes a folder whose content becomes the volume: stage the app in one.
        let stage = out.join(format!("{name}.dmg-stage"));
        let _ = std::fs::remove_dir_all(&stage);
        std::fs::create_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
        run_tool("cp", &["-R", &app.to_string_lossy(), &stage.to_string_lossy()])?;
        let (stage_s, dmg_s) = (stage.to_string_lossy(), dmg.to_string_lossy());
        let made = run_tool("diskutil", &["image", "create", "from", "--format", "UDZO", "--volumeName", &name, &stage_s, &dmg_s]);
        // `diskutil image` exists from macOS 15; before that, the deprecated `hdiutil` is all there is
        let made = made.or_else(|_| run_tool("hdiutil", &["create", "-volname", &name, "-srcfolder", &stage_s, "-ov", "-format", "UDZO", &dmg_s]));
        let _ = std::fs::remove_dir_all(&stage);
        made?;
        println!("-> {}", dmg.display());
    }
    Ok(())
}
