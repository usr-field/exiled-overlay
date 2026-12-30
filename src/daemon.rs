// Single-instance coordination via a unix datagram socket in XDG_RUNTIME_DIR.
// Clients send "check" / "dismiss" datagrams; the daemon acts on them.
// A second start sends "open" and exits (see `already_running`).

use anyhow::{bail, Context, Result};
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};

/// Where the overlay listens: the session's private folder
/// ($XDG_RUNTIME_DIR, which only this user can open). Never the shared
/// temp folder (security review 2026-12-26, item 4): there another
/// account on the computer could take the name first. No private folder,
/// or one others can open: an error, and nothing is made.
pub fn socket_path() -> Result<PathBuf> {
    let dir = dirs::runtime_dir().context(
        "no private session folder (XDG_RUNTIME_DIR isn't set), so the overlay won't open its command socket — start it from your desktop session",
    )?;
    let meta = std::fs::metadata(&dir)
        .with_context(|| format!("the private session folder {} doesn't exist, so the overlay won't open its command socket", dir.display()))?;
    let me = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).context("couldn't tell which user this is")?;
    check_private(&dir, &meta, me)?;
    Ok(dir.join("exiled-overlay.sock"))
}

/// The folder is ours and closed to everyone else (as the session folder
/// always is: the XDG rule is "owned by the user, mode 700").
fn check_private(dir: &Path, meta: &std::fs::Metadata, me: u32) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if !meta.is_dir() || meta.uid() != me || meta.mode() & 0o077 != 0 {
        bail!(
            "the session folder {} isn't private to you, so the overlay won't open its command socket there",
            dir.display()
        );
    }
    Ok(())
}

/// Client side: fire-and-forget a command to the running daemon.
pub fn send_command(cmd: &str) -> Result<()> {
    send_to(&socket_path()?, cmd)
}

fn send_to(path: &std::path::Path, cmd: &str) -> Result<()> {
    let sock = UnixDatagram::unbound()?;
    sock.send_to(cmd.as_bytes(), path).with_context(|| {
        "could not reach the exiled-overlay daemon — is it running? (start it first: exiled-overlay)"
    })?;
    Ok(())
}

/// Starting while an overlay already runs (a launcher clicked twice): ask
/// it to show its panel. True = it answered, so this start just ends.
/// A leftover socket from a crashed session refuses the message, so a
/// fresh overlay starts as usual.
pub fn already_running() -> bool {
    send_command("open").is_ok()
}

/// Daemon side: bind the socket (removing any stale leftover) and invoke
/// `on_cmd` for every datagram received, forever.
pub fn serve(mut on_cmd: impl FnMut(&str) + Send + 'static) -> Result<()> {
    let path = socket_path()?;
    let _ = std::fs::remove_file(&path); // stale socket from a crashed session
    let socket =
        UnixDatagram::bind(&path).with_context(|| format!("binding {}", path.display()))?;

    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        loop {
            match socket.recv_from(&mut buf) {
                Ok((n, _)) => {
                    let cmd = String::from_utf8_lossy(&buf[..n]).trim().to_string();
                    if !cmd.is_empty() {
                        on_cmd(&cmd);
                    }
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_folder_closed_to_others_is_used() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = std::env::temp_dir().join(format!("poe2-overlay-private-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let me = std::fs::metadata("/proc/self").unwrap().uid();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(check_private(&dir, &std::fs::metadata(&dir).unwrap(), me).is_ok(), "private: used");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(check_private(&dir, &std::fs::metadata(&dir).unwrap(), me).is_err(), "others can look in: refused");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(check_private(&dir, &std::fs::metadata(&dir).unwrap(), me + 1).is_err(), "someone else's: refused");
        // The shared temp folder itself is never private.
        let tmp = std::path::Path::new("/tmp");
        assert!(check_private(tmp, &std::fs::metadata(tmp).unwrap(), me).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_socket_lives_in_the_session_folder() {
        // This machine's real session folder (always set in a desktop session).
        if let Ok(p) = socket_path() {
            assert_eq!(p.parent(), dirs::runtime_dir().as_deref());
        }
    }

    #[test]
    fn only_a_live_overlay_counts_as_already_running() {
        let dir = std::env::temp_dir().join(format!("poe2-overlay-sock-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.sock");
        let _ = std::fs::remove_file(&path);
        // Nothing there: start as usual.
        assert!(send_to(&path, "open").is_err());
        // A live overlay listening: it hears "open".
        let live = UnixDatagram::bind(&path).unwrap();
        assert!(send_to(&path, "open").is_ok());
        let mut buf = [0u8; 16];
        let n = live.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"open");
        // It crashed, leaving its socket file behind: refused, so a fresh
        // overlay starts.
        drop(live);
        assert!(path.exists());
        assert!(send_to(&path, "open").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
