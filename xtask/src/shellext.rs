//! `cargo xtask shellext install|uninstall|status`: "Ouvrir avec Finder" in the SHORT context menu of the
//! Windows 11 Explorer (no "Show more options").
//!
//! `shellext/` is a DLL (an `IExplorerCommand`) declared by a *sparse* package (an AppxManifest.xml with
//! FileExplorerContextMenus for files, folders and the background of a folder). The package is registered for the
//! current user with `Add-AppxPackage -Register ... -ExternalLocation`: that needs the Developer Mode of Windows,
//! not an administrator and not a certificate.
//!
//! `install` changes, under the current user only: `%LOCALAPPDATA%\finder-rs\shellext\` (the DLL, the icon, the
//! program to start in `finder_open.cfg`, the manifest) and the package `FinderRs.OpenWith`. `uninstall` removes
//! them (and the package `pyegui.FinderOpen` of the older versions). Both can be run twice.

use crate::{option, repo};
use std::path::{Path, PathBuf};
use std::process::Command;

const PACKAGE: &str = "FinderRs.OpenWith";
const OLD_PACKAGE: &str = "pyegui.FinderOpen";
const DLL_NAME: &str = "finder_shellext.dll";
// the manifest of an application needs an .exe name; it is never run
const STUB_NAME: &str = "finder_shellext_stub.exe";
// the same as CLSID_FINDER_OPEN in shellext/src/lib.rs
const CLSID: &str = "7B1C4E52-3A9D-4F6B-8E21-5D0A9C3F7B14";

fn install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("finder-rs").join("shellext")
}

fn manifest() -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Package
  xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:uap10="http://schemas.microsoft.com/appx/manifest/uap/windows10/10"
  xmlns:desktop4="http://schemas.microsoft.com/appx/manifest/desktop/windows10/4"
  xmlns:desktop5="http://schemas.microsoft.com/appx/manifest/desktop/windows10/5"
  xmlns:com="http://schemas.microsoft.com/appx/manifest/com/windows10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap uap10 desktop4 desktop5 com rescap">
  <Identity Name="{PACKAGE}" Publisher="CN=finder-rs" Version="1.0.0.0" ProcessorArchitecture="neutral" />
  <Properties>
    <DisplayName>Ouvrir avec Finder</DisplayName>
    <PublisherDisplayName>finder-rs</PublisherDisplayName>
    <Logo>logo.png</Logo>
    <uap10:AllowExternalContent>true</uap10:AllowExternalContent>
  </Properties>
  <Resources><Resource Language="en-us" /></Resources>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.22000.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>
  <Capabilities><rescap:Capability Name="runFullTrust" /></Capabilities>
  <Applications>
    <Application Id="FinderOpen" Executable="{STUB_NAME}" uap10:TrustLevel="mediumIL" uap10:RuntimeBehavior="win32App">
      <uap:VisualElements AppListEntry="none" DisplayName="Ouvrir avec Finder" Description="Open with Finder"
        BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png" />
      <Extensions>
        <desktop4:Extension Category="windows.fileExplorerContextMenus">
          <desktop4:FileExplorerContextMenus>
            <desktop5:ItemType Type="*"><desktop5:Verb Id="FinderOpenFile" Clsid="{CLSID}" /></desktop5:ItemType>
            <desktop5:ItemType Type="Directory"><desktop5:Verb Id="FinderOpenFolder" Clsid="{CLSID}" /></desktop5:ItemType>
            <desktop5:ItemType Type="Directory\Background"><desktop5:Verb Id="FinderOpenBackground" Clsid="{CLSID}" /></desktop5:ItemType>
          </desktop4:FileExplorerContextMenus>
        </desktop4:Extension>
        <com:Extension Category="windows.comServer">
          <com:ComServer>
            <com:SurrogateServer DisplayName="Ouvrir avec Finder">
              <com:Class Id="{CLSID}" Path="{DLL_NAME}" ThreadingModel="STA" />
            </com:SurrogateServer>
          </com:ComServer>
        </com:Extension>
      </Extensions>
    </Application>
  </Applications>
</Package>
"#
    )
}

/// Runs a PowerShell script: (success, output).
fn powershell(script: &str) -> (bool, String) {
    match Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .output()
    {
        Ok(done) => (
            done.status.success(),
            format!("{}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)).trim().to_string(),
        ),
        Err(e) => (false, e.to_string()),
    }
}

fn package_installed(name: &str) -> bool {
    let (ok, out) = powershell(&format!("(Get-AppxPackage -Name {name} | Measure-Object).Count"));
    ok && out.trim() == "1"
}

fn remove_package(name: &str) -> Result<(), String> {
    let (ok, out) = powershell(&format!("Get-AppxPackage -Name {name} | Remove-AppxPackage"));
    if ok { Ok(()) } else { Err(format!("Remove-AppxPackage failed: {out}")) }
}

/// The DLL built by cargo in `shellext/` (its own workspace).
fn build_dll() -> Result<(PathBuf, PathBuf), String> {
    let crate_dir = repo().join("shellext");
    let release = crate_dir.join("target/release");
    let (dll, stub) = (release.join(DLL_NAME), release.join(STUB_NAME));
    if dll.exists() && stub.exists() {
        return Ok((dll, stub));
    }
    println!("building the DLL (cargo build --release)...");
    let status = Command::new("cargo").args(["build", "--release"]).current_dir(&crate_dir).status().map_err(|e| e.to_string())?;
    if status.success() && dll.exists() && stub.exists() { Ok((dll, stub)) } else { Err("cargo build failed".to_string()) }
}

fn remove_folder(dir: &Path) -> Result<(), String> {
    // the DLL can stay loaded for a moment by the process that hosted it
    for _ in 0..10 {
        if !dir.exists() {
            break;
        }
        let _ = std::fs::remove_dir_all(dir);
        if dir.exists() {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
    if dir.exists() {
        return Err(format!("{} could not be removed (a file is in use)", dir.display()));
    }
    if let Some(parent) = dir.parent() {
        let _ = std::fs::remove_dir(parent); // only when empty
    }
    Ok(())
}

fn install(args: &[String]) -> Result<(), String> {
    let repo = repo();
    let program = option(args, "--program").map(PathBuf::from).unwrap_or_else(|| repo.join("target/dist/finder.exe"));
    let icon = repo.join("assets/app_icon/finder.ico");
    let logo = repo.join("assets/app_icon/finder_256.png");
    for path in [&program, &icon, &logo] {
        if !path.exists() {
            return Err(format!("missing: {} (cargo build --profile dist -p finder-rs for the program)", path.display()));
        }
    }
    let program = program.canonicalize().map_err(|e| e.to_string())?;
    let (dll, stub) = build_dll()?;
    for name in [PACKAGE, OLD_PACKAGE] {
        if package_installed(name) {
            remove_package(name)?; // an update: the package goes first, its DLL is in use
        }
    }
    let dir = install_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if std::fs::copy(&dll, dir.join(DLL_NAME)).is_err() {
        std::thread::sleep(std::time::Duration::from_secs(1)); // still loaded by the hosting process of the previous registration
        std::fs::copy(&dll, dir.join(DLL_NAME)).map_err(|e| e.to_string())?;
    }
    std::fs::copy(&stub, dir.join(STUB_NAME)).map_err(|e| e.to_string())?;
    std::fs::copy(&icon, dir.join("finder.ico")).map_err(|e| e.to_string())?;
    std::fs::copy(&logo, dir.join("logo.png")).map_err(|e| e.to_string())?;
    // the program to start, without the `\\?\` prefix of canonicalize
    let program_text = program.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    std::fs::write(dir.join("finder_open.cfg"), format!("{program_text}\n")).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("AppxManifest.xml"), manifest()).map_err(|e| e.to_string())?;
    let (ok, out) = powershell(&format!(
        "Add-AppxPackage -Register '{}' -ExternalLocation '{}'",
        dir.join("AppxManifest.xml").display(),
        dir.display()
    ));
    if !ok {
        let _ = remove_folder(&dir);
        return Err(format!("Add-AppxPackage failed (is the Developer Mode of Windows on?): {out}"));
    }
    println!("installed: 'Ouvrir avec Finder' is in the short context menu (restart explorer.exe if it does not show up).");
    Ok(())
}

fn uninstall() -> Result<(), String> {
    for name in [PACKAGE, OLD_PACKAGE] {
        if package_installed(name) {
            remove_package(name)?;
        }
    }
    remove_folder(&install_dir())?;
    println!("removed: package and folder.");
    Ok(())
}

fn status() {
    let installed = package_installed(PACKAGE) && install_dir().join(DLL_NAME).exists();
    println!("{}", if installed { "installed" } else { "none" });
}

pub fn run(args: &[String]) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Windows only".to_string());
    }
    match args.first().map(String::as_str) {
        Some("install") => install(&args[1..]),
        Some("uninstall") => uninstall(),
        Some("status") => {
            status();
            Ok(())
        }
        _ => Err("usage: cargo xtask shellext install [--program PATH] | uninstall | status".to_string()),
    }
}
