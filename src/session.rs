// The POESESSID (pathofexile.com session cookie), 2026-11-19:
// optional. With it,
// GGG gives logged-in trade limits (about double).
//
// Privacy, all binding:
// - Kept in its own file, ~/.config/exiled-overlay/poesessid, readable
//   only by the user (permissions 600). A file anyone else can read is
//   refused, never used.
// - Never shown (Settings says "set" or "not set"), never logged, never
//   saved anywhere else. It goes only to www.pathofexile.com, as the
//   Cookie header on trade requests.
// - An older `poesessid = "…"` in config.toml (it was the first place) is
//   moved into the private file at start (`move_out_of_config`); until then
//   it still works, but the file wins, and saving from Settings uses the file.
//
// "Does GGG still accept it?" A logged-in search reply lists Account in its
// rate-limit rules. When a cookie is sent and the reply lists Ip only, GGG
// is treating us as anonymous: the cookie expired or was replaced. The
// overlay then says so once (a cookie must never stop working unnoticed).


/// Where to find the cookie, in the words both the first install guide and
/// Settings → Trade account show under the cookie box (one text, so the two
/// never drift apart).
pub const COOKIE_GUIDE: &str = "Where to find it: log in at pathofexile.com, then open your browser's cookies for that site (F12 → Storage → Cookies) and copy POESESSID.";

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};

pub fn file() -> PathBuf {
    crate::config::config_path().with_file_name("poesessid")
}

/// The cookie to send, if any: the private file, else the old config line.
pub fn cookie() -> Option<String> {
    read_private(&file()).or_else(|| crate::config::load().poesessid.filter(|v| !v.trim().is_empty()))
}

/// Read a file only when it is private (600) and not empty.
pub fn read_private(path: &std::path::Path) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).ok()?;
    if meta.permissions().mode() & 0o077 != 0 {
        eprintln!("[session] {} can be read by others, so it is not used (fix: chmod 600)", path.display());
        return None;
    }
    let v = std::fs::read_to_string(path).ok()?.trim().to_string();
    (!v.is_empty()).then_some(v)
}

/// What people may paste: the cookie alone, or "POESESSID=…". Only letters
/// and digits are kept as the value; anything else is refused.
pub fn clean(input: &str) -> Result<String, &'static str> {
    let t = input.trim();
    let t = t.strip_prefix("POESESSID=").unwrap_or(t).trim().trim_end_matches(';');
    if t.is_empty() {
        return Err("Nothing to save.");
    }
    if !t.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("That doesn't look like a POESESSID (letters and digits only).");
    }
    if t.len() < 16 || t.len() > 128 {
        return Err("That doesn't look like a POESESSID (wrong length).");
    }
    Ok(t.to_string())
}

/// Save from Settings: private file (600), written whole (never half a
/// cookie).
pub fn save(value: &str) -> Result<(), String> {
    crate::private_files::write(&file(), value.as_bytes()).map_err(|e| e.to_string())?;
    set_state(State::Unknown);
    Ok(())
}

// --------------------------------------- an old cookie line in config.toml --
// Security review item 5 (2026-12-26): config.toml was readable by other
// accounts, and the very first version kept the cookie there. At start, a
// `poesessid = "…"` line is moved into the private cookie file and taken
// out of config.toml. If the private file already holds a cookie, that one
// was the one in use (the file wins), so the old line is only removed.
// Never shown, never logged: the log says only what happened.

#[derive(Debug, PartialEq, Eq)]
pub enum Moved {
    /// No cookie line in config.toml (the usual case).
    Nothing,
    /// The line's cookie now lives in the private file; the line is gone.
    Moved,
    /// The private file already had one; the unused old line is gone.
    OldLineRemoved,
    /// Something couldn't be written: config.toml left exactly as it was.
    Failed,
}

pub fn move_out_of_config() -> Moved {
    move_out_of(&crate::config::config_path(), &file())
}

fn move_out_of(config: &std::path::Path, cookie_file: &std::path::Path) -> Moved {
    let Ok(text) = std::fs::read_to_string(config) else { return Moved::Nothing };
    // A settings file with a problem is never written (it is already
    // owner-only); the move waits until the file reads cleanly.
    if !crate::config::read_settings(&text).problems.is_empty() {
        return Moved::Nothing;
    }
    // Read as plain TOML, not as the overlay's settings, so a file missing
    // other settings still counts. One that isn't TOML at all is left
    // alone (the overlay already warns about it and uses its defaults).
    let Ok(table) = text.parse::<toml::Table>() else { return Moved::Nothing };
    let Some(value) = table.get("poesessid").and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()) else {
        return Moved::Nothing;
    };
    let already = read_private(cookie_file).is_some();
    if !already && crate::private_files::write(cookie_file, value.as_bytes()).is_err() {
        return Moved::Failed;
    }
    let out = without_cookie_line(&text);
    // Only write a result that still reads and no longer holds a cookie.
    match out.parse::<toml::Table>() {
        Ok(t) if !t.contains_key("poesessid") => {}
        _ => return Moved::Failed,
    }
    if crate::private_files::write(config, out.as_bytes()).is_err() {
        return Moved::Failed;
    }
    if already {
        Moved::OldLineRemoved
    } else {
        Moved::Moved
    }
}

/// config.toml without its `poesessid = …` line(s). Comments and
/// look-alike keys stay. Pure, for testing.
fn without_cookie_line(text: &str) -> String {
    text.lines()
        .filter(|line| {
            let t = line.trim_start();
            !t.strip_prefix("poesessid").is_some_and(|rest| rest.trim_start().starts_with('='))
        })
        .map(|line| format!("{line}\n"))
        .collect()
}

/// Remove from Settings.
pub fn remove() {
    let _ = std::fs::remove_file(file());
    set_state(State::Unknown);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No search sent with it yet this run.
    Unknown,
    /// The last search with it came back logged in (Account rules).
    Accepted,
    /// The last search with it came back anonymous (Ip rules only).
    NotAccepted,
}

static STATE: AtomicU8 = AtomicU8::new(0);
static TOLD: AtomicU8 = AtomicU8::new(0);

fn set_state(s: State) {
    STATE.store(
        match s {
            State::Unknown => 0,
            State::Accepted => 1,
            State::NotAccepted => 2,
        },
        Ordering::Relaxed,
    );
    if s != State::NotAccepted {
        TOLD.store(0, Ordering::Relaxed);
    }
}

pub fn state() -> State {
    match STATE.load(Ordering::Relaxed) {
        1 => State::Accepted,
        2 => State::NotAccepted,
        _ => State::Unknown,
    }
}

/// After every search sent WITH the cookie: read GGG's rules header.
pub fn note_reply(rules_header: Option<&str>) {
    let Some(rules) = rules_header else { return };
    let logged_in = rules.split(',').any(|r| r.trim().eq_ignore_ascii_case("account"));
    let s = if logged_in { State::Accepted } else { State::NotAccepted };
    if state() != s {
        eprintln!("[session] GGG {} the session cookie (rules: {rules})", if logged_in { "accepts" } else { "no longer accepts" });
    }
    set_state(s);
}

/// True once, the first time the cookie is found not accepted (the main
/// loop sends one notification).
pub fn take_not_accepted_news() -> bool {
    state() == State::NotAccepted && TOLD.swap(1, Ordering::Relaxed) == 0
}

/// Is a cookie set? (Tests look at config.toml only, never this
/// machine's real cookie file.)
pub fn present(cfg: &crate::config::Config) -> bool {
    let in_config = cfg.poesessid.as_deref().is_some_and(|v| !v.trim().is_empty());
    in_config || (!cfg!(test) && read_private(&file()).is_some())
}

/// The Settings line: never the value.
pub fn status_word(has_cookie: bool) -> String {
    if !has_cookie {
        return "not set".into();
    }
    match state() {
        State::Unknown => "set".into(),
        State::Accepted => "set — GGG accepts it".into(),
        State::NotAccepted => "set — GGG no longer accepts it".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasting_is_forgiving_but_strict() {
        let real_looking = "0123456789abcdef0123456789abcdef";
        assert_eq!(clean(real_looking).unwrap(), real_looking);
        assert_eq!(clean(&format!("  POESESSID={real_looking}; ")).unwrap(), real_looking);
        assert!(clean("").is_err());
        assert!(clean("hello world with spaces in it").is_err());
        assert!(clean("short").is_err());
    }

    #[test]
    fn the_rules_header_says_logged_in_or_not() {
        set_state(State::Unknown);
        note_reply(Some("Ip,Account"));
        assert_eq!(state(), State::Accepted);
        assert!(!take_not_accepted_news());
        note_reply(Some("Ip"));
        assert_eq!(state(), State::NotAccepted);
        assert!(take_not_accepted_news(), "told once…");
        assert!(!take_not_accepted_news(), "…and only once");
        assert_eq!(status_word(true), "set — GGG no longer accepts it");
        note_reply(None); // no header: no change
        assert_eq!(state(), State::NotAccepted);
        set_state(State::Unknown);
        assert_eq!(status_word(false), "not set");
    }

    #[test]
    fn an_old_cookie_line_moves_into_the_private_file() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("overlay-cookie-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let config = d.join("config.toml");
        let cookie = d.join("poesessid");
        let value = "0123456789abcdef0123456789abcdef";
        let text = format!("league = \"Standard\"\n# poesessid = \"\"\npoesessid = \"{value}\"\ninject_delay_ms = 100\n");
        std::fs::write(&config, &text).unwrap();
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o644)).unwrap();

        assert_eq!(move_out_of(&config, &cookie), Moved::Moved);
        assert_eq!(read_private(&cookie).as_deref(), Some(value), "the cookie file holds it, owner-only");
        let after = std::fs::read_to_string(&config).unwrap();
        assert!(!after.contains(value), "config.toml no longer holds it");
        assert_eq!(after, "league = \"Standard\"\n# poesessid = \"\"\ninject_delay_ms = 100\n", "everything else kept");
        assert_eq!(std::fs::metadata(&config).unwrap().permissions().mode() & 0o777, 0o600);
        // A second start: nothing to do.
        assert_eq!(move_out_of(&config, &cookie), Moved::Nothing);

        // The private file already had a cookie (the one in use): it is
        // kept, and the old line is only removed.
        std::fs::write(&config, format!("poesessid = \"{}\"\n", "f".repeat(32))).unwrap();
        assert_eq!(move_out_of(&config, &cookie), Moved::OldLineRemoved);
        assert_eq!(read_private(&cookie).as_deref(), Some(value));
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "");

        // An empty line or no line: left alone.
        std::fs::write(&config, "poesessid = \"\"\n").unwrap();
        assert_eq!(move_out_of(&config, &cookie), Moved::Nothing);
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "poesessid = \"\"\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_the_cookie_line_is_taken_out() {
        let text = "poesessid = \"a\"\n  poesessid=\"b\"\n# poesessid = \"\"\npoesessid_note = 1\nleague = \"x\"\n";
        assert_eq!(without_cookie_line(text), "# poesessid = \"\"\npoesessid_note = 1\nleague = \"x\"\n");
    }

    #[test]
    fn an_open_file_is_never_used() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("poe2-session-test-{}", std::process::id()));
        std::fs::write(&p, "0123456789abcdef0123456789abcdef").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_private(&p).is_none());
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(read_private(&p).is_some());
        let _ = std::fs::remove_file(&p);
    }
}

#[cfg(test)]
mod cookie_guide_tests {
    /// 2026-12-30: the guide was only in the first install guide.
    /// Settings → Trade account shows the same words, from one place.
    #[test]
    fn both_windows_show_the_one_guide() {
        let g = super::COOKIE_GUIDE;
        assert!(g.contains("pathofexile.com") && g.contains("POESESSID"));
        assert!(include_str!("first_install.rs").contains("note(crate::session::COOKIE_GUIDE)"));
        assert!(include_str!("panel.rs").contains("Label::new(Some(crate::session::COOKIE_GUIDE))"));
        // Written once: nowhere else spells it out.
        assert!(!include_str!("first_install.rs").contains("F12 → Storage"));
        assert!(!include_str!("panel.rs").contains("F12 → Storage"));
    }
}
