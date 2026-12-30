// The overlay's own settings folder (~/.config/exiled-overlay) holds the
// user's searches (history.json), own sales (sales.json), settings
// (config.toml), the remembered window state, the watchlist, the key binds
// file and, in its own file, the trade-site session cookie. None of it is
// anyone else's business, so (security review item 5, 2026-12-26):
//
// - the folder is open to its owner only (700);
// - every file saved there is readable by its owner only (600), from the
//   moment it is made (the temporary copy too, not just the final file);
// - at start, anything an older version left open (folder 755, files 644)
//   is closed. Links are left alone: they point somewhere the user chose.
//
// Other accounts on the same computer can then neither list the folder
// nor read a file in it.

use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// Make the folder (and any missing parents), then close the folder itself
/// to others. Parents that already existed are not touched.
pub fn make_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    close(dir, 0o700)
}

/// Save a whole file, owner-only: written to a temporary copy (600 from
/// the start), then swapped in, so a crash never leaves half a file and
/// nobody else can read either copy.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() && !dir.exists() {
            make_dir(dir)?;
        }
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        // A leftover temporary copy from an older version keeps its old
        // permissions when reopened, so set them every time.
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(bytes)?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// What `tighten` changed, for one log line.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tightened {
    pub folders: usize,
    pub files: usize,
}

/// At start: close the folder, its files and its subfolders (filters,
/// themes) to everyone but the owner. Only what is open gets changed;
/// links are skipped; a missing folder is fine (first run).
pub fn tighten(dir: &Path) -> Tightened {
    let mut done = Tightened::default();
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return done;
    }
    if is_open(dir) && close(dir, 0o700).is_ok() {
        done.folders += 1;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return done };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        let kind = meta.file_type();
        if kind.is_symlink() || meta.permissions().mode() & 0o077 == 0 {
            continue;
        }
        if kind.is_dir() {
            if close(&path, 0o700).is_ok() {
                done.folders += 1;
            }
        } else if kind.is_file() && close(&path, 0o600).is_ok() {
            done.files += 1;
        }
    }
    done
}

fn is_open(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
}

/// Keep the owner's own bits, add the ones the overlay needs, remove
/// everyone else's.
fn close(path: &Path, owner_needs: u32) -> std::io::Result<()> {
    let mode = std::fs::metadata(path)?.permissions().mode();
    let new = (mode & 0o700) | owner_needs;
    if mode & 0o7777 == new {
        return Ok(());
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(new))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("overlay-private-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn mode(p: &Path) -> u32 {
        std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_saved_file_is_the_owners_only() {
        let d = scratch("write");
        let f = d.join("sub").join("history.json");
        write(&f, b"one").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"one");
        assert_eq!(mode(&f), 0o600);
        assert_eq!(mode(&d.join("sub")), 0o700, "a folder it makes is closed too");
        // An existing open file, and an open leftover temporary copy, are
        // both replaced by an owner-only file.
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        let tmp = d.join("sub").join(".history.json.tmp");
        std::fs::write(&tmp, b"stale").unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
        write(&f, b"two").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"two");
        assert_eq!(mode(&f), 0o600);
        assert!(!tmp.exists(), "the temporary copy is swapped in, not left behind");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_an_older_version_left_open_is_closed_at_start() {
        let d = scratch("tighten");
        std::fs::create_dir_all(d.join("themes")).unwrap();
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(d.join("themes"), std::fs::Permissions::from_mode(0o755)).unwrap();
        for (name, m) in [("config.toml", 0o644), ("sales.json", 0o664), ("poesessid", 0o600)] {
            std::fs::write(d.join(name), b"x").unwrap();
            std::fs::set_permissions(d.join(name), std::fs::Permissions::from_mode(m)).unwrap();
        }
        // A link the user made points elsewhere: never followed or changed.
        let elsewhere = scratch("tighten-target");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let target = elsewhere.join("mine.filter");
        std::fs::write(&target, b"x").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&target, d.join("mine.filter")).unwrap();

        let done = tighten(&d);
        assert_eq!(done, Tightened { folders: 2, files: 2 }, "the cookie file was already closed");
        assert_eq!(mode(&d), 0o700);
        assert_eq!(mode(&d.join("themes")), 0o700);
        assert_eq!(mode(&d.join("config.toml")), 0o600);
        assert_eq!(mode(&d.join("sales.json")), 0o600);
        assert_eq!(mode(&d.join("poesessid")), 0o600);
        assert_eq!(mode(&target), 0o644, "the link's target is untouched");
        // A second start finds nothing to do.
        assert_eq!(tighten(&d), Tightened::default());
        // A missing folder (first run) is fine.
        assert_eq!(tighten(&d.join("not-there")), Tightened::default());
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }
}
