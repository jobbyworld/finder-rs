//! The guarded write of a file the person edits in the Finder (a note, a `.vues`, its Source or its configuration): the
//! file is read twice (a program writing it makes the two reads differ), and written through an atomic write (a
//! temporary file next to it) only if its mtime and size did not move since the read,
//! so that a write never loses what another program wrote meanwhile.

use std::path::Path;
use std::time::Duration;

/// The whole file as it is (line endings kept), read twice: None when the two reads differ (a program is
/// writing it)
pub fn read_twice(path: &Path) -> std::io::Result<Option<String>> {
    let first = std::fs::read_to_string(path)?;
    std::thread::sleep(Duration::from_millis(20));
    let second = std::fs::read_to_string(path)?;
    Ok((first == second).then_some(first))
}

/// Writes the text to the file (a link is followed: it stays a link) through a temporary file next to it, with the
/// rights of the file; the temporary file is removed when anything fails
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path)?;
    let mut name = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp-finder");
    let temp = target.with_file_name(name);
    let result = (|| {
        std::fs::write(&temp, text)?;
        std::fs::set_permissions(&temp, std::fs::metadata(&target)?.permissions())?;
        std::fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// What a write did
#[derive(Debug, PartialEq)]
pub enum Written {
    /// the file was written
    Yes,
    /// the disk already had the value
    Already,
}

fn stamp(path: &std::path::Path) -> Option<(Option<std::time::SystemTime>, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok(), m.len()))
}

/// Reads the file twice, lets `make` turn its text into the new one (None: nothing to write; an error that starts with
/// `!` is already the whole line), then writes it through a temporary file after checking that mtime and size did not
/// move since the read. The error is the line to show: « {name} » non modifiée : {reason}
pub fn write_guarded(path: &std::path::Path, make: impl FnOnce(&str) -> Result<Option<String>, String>) -> Result<Written, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let refused = |reason: &str| format!("« {name} » non modifiée : {reason}");
    let first = stamp(path);
    let disk = match read_twice(path) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(refused("le fichier change pendant la lecture")),
        Err(error) => return Err(refused(&error.to_string())),
    };
    let new = match make(&disk) {
        Ok(None) => return Ok(Written::Already),
        Ok(Some(new)) => new,
        Err(reason) => {
            return Err(match reason.strip_prefix('!') {
                Some(line) => line.to_owned(),
                None => refused(&reason),
            })
        }
    };
    // mtime and size did not move since the read: nobody wrote the file meanwhile
    if first.is_none() || stamp(path) != first {
        return Err(refused("le fichier a changé sur le disque, recommencez"));
    }
    write_atomic(path, &new).map_err(|e| refused(&e.to_string()))?;
    Ok(Written::Yes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("finder-basewrite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_file_changed_between_the_read_and_the_write_is_not_overwritten() {
        let dir = temp("race");
        let path = dir.join("a.vues");
        std::fs::write(&path, "views:\n  - type: table\n    name: T\n").unwrap();
        let other = "views:\n  - type: table\n    name: Other\n    limit: 1\n";
        // `make` runs after the read: another program writes the file then
        let result = write_guarded(&path, |disk| {
            std::fs::write(&path, other).unwrap();
            Ok(Some(disk.replace("name: T", "name: Mine")))
        });
        assert!(result.unwrap_err().contains("a changé sur le disque"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), other);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
