//! Network drives: is a path on a drive of the network (an SMB, NFS or WebDAV share), and is it there now.
//! The check of a share that is gone can block for tens of seconds: [`probe`] runs it on a thread.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// What a probe found
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub exists: bool,
    pub network: bool,
}

/// Looks on a thread whether the path is there and on a network drive
pub fn probe(path: PathBuf) -> mpsc::Receiver<Found> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        // the kind of the drive first: it does not touch the share (the check of a share that is gone waits)
        let network = is_network(&path);
        let _ = tx.send(Found { exists: path.exists(), network });
    });
    rx
}

/// The path is on a drive of the network. May block on a share that is gone (macOS): call it on a thread
pub fn is_network(path: &Path) -> bool {
    os::is_network(path)
}

/// A path without the `\\?\` prefix that `canonicalize` gives on Windows (`\\?\UNC\server\share` is
/// `\\server\share`, `\\?\C:\x` is `C:\x`): the form the views and the database use. Unchanged elsewhere
pub fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let Some(rest) = text.strip_prefix(r"\\?\") else { return path.to_path_buf() };
    if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
        return PathBuf::from(format!(r"\\{}", &rest[4..]));
    }
    // a drive letter only: a verbatim path of another kind keeps its prefix
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// A path written with the `\\?\` prefix of Windows is a share when it is `\\?\UNC\…`, else a plain `\\server\share`
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_unc(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        return rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\");
    }
    path.starts_with(r"\\") && !path.starts_with(r"\\.\")
}

/// The root of the drive of a path (`C:\`), the `\\?\` prefix left out
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn drive_root(path: &str) -> Option<String> {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let mut chars = path.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => Some(format!("{letter}:\\")),
        _ => None,
    }
}

/// The kinds of file systems of the network, as Linux and macOS name them
#[cfg_attr(target_os = "windows", allow(dead_code))]
fn network_fs(kind: &str) -> bool {
    matches!(kind, "nfs" | "nfs4" | "cifs" | "smb" | "smb2" | "smb3" | "smbfs" | "afpfs" | "webdav" | "davfs" | "fuse.davfs2" | "fuse.sshfs" | "sshfs" | "9p")
}

/// The kind of the file system of the longest mount point that holds `path`, in the lines of `/proc/self/mounts`
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
fn mount_kind<'a>(mounts: &'a str, path: &Path) -> Option<&'a str> {
    mounts
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let (_, point, kind) = (fields.next()?, fields.next()?, fields.next()?);
            // the spaces of a mount point are written \040
            let point = point.replace("\\040", " ");
            path.starts_with(&point).then_some((point.len(), kind))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, kind)| kind)
}

#[cfg(target_os = "windows")]
mod os {
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;

    /// DRIVE_REMOTE of GetDriveTypeW
    const DRIVE_REMOTE: u32 = 4;

    pub fn is_network(path: &Path) -> bool {
        let text = path.to_string_lossy();
        if super::is_unc(&text) {
            return true;
        }
        let Some(root) = super::drive_root(&text) else { return false };
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: a string ended by a zero, read during the call only
        unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) == DRIVE_REMOTE }
    }
}

#[cfg(target_os = "macos")]
mod os {
    use std::ffi::{CStr, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    pub fn is_network(path: &Path) -> bool {
        // the path itself, else the first folder above it that is there
        let Some(found) = path.ancestors().find(|p| p.exists()) else { return false };
        let Ok(c) = CString::new(found.as_os_str().as_bytes()) else { return false };
        let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: a path ended by a zero and a buffer of the size statfs writes
        if unsafe { libc::statfs(c.as_ptr(), &mut stat) } != 0 {
            return false;
        }
        // SAFETY: f_fstypename is a string ended by a zero
        let kind = unsafe { CStr::from_ptr(stat.f_fstypename.as_ptr()) };
        super::network_fs(&kind.to_string_lossy())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod os {
    use std::path::Path;

    pub fn is_network(path: &Path) -> bool {
        let Ok(mounts) = std::fs::read_to_string("/proc/self/mounts") else { return false };
        super::mount_kind(&mounts, path).is_some_and(super::network_fs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verbatim_prefix_is_left_out() {
        assert_eq!(plain(Path::new(r"\\?\UNC\192.168.10.1\Partage\Dossier")), PathBuf::from(r"\\192.168.10.1\Partage\Dossier"));
        assert_eq!(plain(Path::new(r"\\?\C:\Users\moi")), PathBuf::from(r"C:\Users\moi"));
        assert_eq!(plain(Path::new(r"\\?\Volume{abc}\x")), PathBuf::from(r"\\?\Volume{abc}\x"));
        assert_eq!(plain(Path::new("/Users/moi")), PathBuf::from("/Users/moi"));
    }

    #[test]
    fn the_shares_of_windows_are_known_by_their_form() {
        assert!(is_unc(r"\\serveur\partage\dossier"));
        assert!(is_unc(r"\\?\UNC\serveur\partage"));
        assert!(is_unc(r"\\?\unc\serveur\partage"));
        assert!(!is_unc(r"\\?\C:\Users"));
        assert!(!is_unc(r"\\.\pipe\x"));
        assert!(!is_unc(r"C:\Users"));
        assert_eq!(drive_root(r"\\?\Z:\Projets").as_deref(), Some(r"Z:\"));
        assert_eq!(drive_root(r"z:\a").as_deref(), Some(r"z:\"));
        assert_eq!(drive_root(r"\\serveur\partage"), None);
    }

    #[test]
    fn the_longest_mount_point_gives_the_kind() {
        let mounts = "/dev/sda1 / ext4 rw 0 0\n//nas/docs /mnt/nas\\040docs cifs rw 0 0\nnas:/x /mnt/nfs nfs4 rw 0 0\n";
        assert_eq!(mount_kind(mounts, Path::new("/mnt/nas docs/a")), Some("cifs"));
        assert_eq!(mount_kind(mounts, Path::new("/mnt/nfs/b")), Some("nfs4"));
        assert_eq!(mount_kind(mounts, Path::new("/home/x")), Some("ext4"));
        assert!(network_fs("cifs") && network_fs("smbfs") && !network_fs("ext4") && !network_fs("apfs"));
    }

    /// On a real share: `FINDER_NETWORK_PATH=T:\\partage cargo test -p finder-files netdrive -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn a_real_share_is_known() {
        let Some(path) = std::env::var_os("FINDER_NETWORK_PATH").map(PathBuf::from) else { return };
        let canonical = std::fs::canonicalize(&path).unwrap();
        println!("{} -> {}", path.display(), canonical.display());
        for p in [&path, &canonical] {
            let found = probe(p.clone()).recv().unwrap();
            println!("{}: {found:?}", p.display());
            assert_eq!(found, Found { exists: true, network: true });
        }
    }

    #[test]
    fn a_probe_answers() {
        let found = probe(std::env::temp_dir()).recv().unwrap();
        assert!(found.exists);
        let found = probe(std::env::temp_dir().join("finder-absent-1f3a9c")).recv().unwrap();
        assert!(!found.exists);
    }
}
