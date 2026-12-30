//! Which desktop is the overlay running on? (2026-12-27: Niri and KDE
//! Plasma; anything else is "not supported".)
//!
//! Checked once, the first time it's needed: a desktop can't change under
//! a running overlay (a new login means a new start).
//!
//! Settings → General → Desktop (2026-12-27) can pin Niri or KDE
//! Plasma instead; Automatic (the default) uses what was detected. A pin
//! that doesn't match the session gets a warning card there, with a
//! button to switch back. Two signs must
//! agree: the session's own marker in the environment, and a live answer
//! from that desktop. The live answer catches a marker left over from
//! another session, such as a terminal opened under Niri and reused in
//! Plasma.

use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Desktop {
    Niri,
    Kde,
    /// Not supported; the desktop's name when it gave one.
    Other(String),
}

impl Desktop {
    /// The name shown to people.
    pub fn name(&self) -> &str {
        match self {
            Desktop::Niri => "Niri",
            Desktop::Kde => "KDE Plasma",
            Desktop::Other(n) if !n.is_empty() => n,
            Desktop::Other(_) => "this desktop",
        }
    }
}

/// What Settings → General → Desktop says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Auto,
    Niri,
    Kde,
}

impl Choice {
    /// From config.toml (`desktop = "kde"`); anything else is Automatic.
    pub fn from_config(word: Option<&str>) -> Choice {
        match word.map(|w| w.trim().to_ascii_lowercase()).as_deref() {
            Some("niri") => Choice::Niri,
            Some("kde") | Some("plasma") => Choice::Kde,
            _ => Choice::Auto,
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Choice::Auto => "auto",
            Choice::Niri => "niri",
            Choice::Kde => "kde",
        }
    }
    fn from_u8(n: u8) -> Choice {
        match n {
            1 => Choice::Niri,
            2 => Choice::Kde,
            _ => Choice::Auto,
        }
    }
    fn as_u8(self) -> u8 {
        match self {
            Choice::Auto => 0,
            Choice::Niri => 1,
            Choice::Kde => 2,
        }
    }
}

/// The choice in force (read from the settings at start, changed by the
/// Settings dropdown).
static CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static CHOICE_READ: std::sync::Once = std::sync::Once::new();

pub fn choice() -> Choice {
    CHOICE_READ.call_once(|| {
        let c = Choice::from_config(crate::config::load().desktop.as_deref());
        CHOICE.store(c.as_u8(), std::sync::atomic::Ordering::Relaxed);
    });
    Choice::from_u8(CHOICE.load(std::sync::atomic::Ordering::Relaxed))
}

/// The Settings dropdown: save the choice and use it from now on. The
/// overlay's KDE keys go live or quiet to match.
pub fn set_choice(c: Choice) {
    let before = current().clone();
    choice(); // the start-up read is done, so it can't overwrite this
    CHOICE.store(c.as_u8(), std::sync::atomic::Ordering::Relaxed);
    crate::config::save_word("desktop", c.word());
    let after = current();
    eprintln!("[desktop] Settings: {} ({})", c.word(), after.name());
    if before != *after {
        if *after == Desktop::Kde {
            crate::kde_keys::activate_saved();
        } else if before == Desktop::Kde {
            crate::kde_keys::deactivate();
        }
    }
}

/// The desktop the overlay works with: the pinned one, or the detected one.
pub fn current() -> &'static Desktop {
    static NIRI: Desktop = Desktop::Niri;
    static KDE: Desktop = Desktop::Kde;
    match choice() {
        Choice::Auto => detected(),
        Choice::Niri => &NIRI,
        Choice::Kde => &KDE,
    }
}

/// A pinned desktop that isn't the one this session runs (None: fine).
/// (pinned, detected)
pub fn mismatch() -> Option<(&'static Desktop, &'static Desktop)> {
    let (now, found) = (current(), detected());
    (choice() != Choice::Auto && now != found).then_some((now, found))
}

/// What the session itself is (checked once).
pub fn detected() -> &'static Desktop {
    static D: OnceLock<Desktop> = OnceLock::new();
    D.get_or_init(|| {
        let d = classify(&|k| std::env::var(k).ok(), &Live);
        eprintln!("[desktop] detected: {}", d.name());
        d
    })
}

/// The live answers `classify` asks for (tests give their own).
pub trait Ask {
    /// Is Niri's socket there?
    fn niri(&self, socket: &str) -> bool;
    /// Does KWin answer on D-Bus?
    fn kwin(&self) -> bool;
}

struct Live;

impl Ask for Live {
    fn niri(&self, socket: &str) -> bool {
        use std::os::unix::fs::FileTypeExt;
        std::fs::metadata(socket).is_ok_and(|m| m.file_type().is_socket())
    }
    fn kwin(&self) -> bool {
        crate::kwin::present()
    }
}

/// The session's markers, confirmed by a live answer.
pub fn classify(env: &dyn Fn(&str) -> Option<String>, ask: &dyn Ask) -> Desktop {
    let current = env("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let listed = |name: &str| current.split(':').any(|d| d.eq_ignore_ascii_case(name));
    if env("XDG_SESSION_TYPE").is_some_and(|t| t.eq_ignore_ascii_case("x11")) {
        // Layer-shell windows need Wayland.
        return Desktop::Other(match first_name(&current).as_str() {
            "this desktop" => "X11".into(),
            n => format!("{n} (X11)"),
        });
    }
    if let Some(socket) = env("NIRI_SOCKET").filter(|s| !s.is_empty()) {
        if ask.niri(&socket) {
            return Desktop::Niri;
        }
    }
    let kde_marker = env("KDE_FULL_SESSION").is_some_and(|v| v == "true") || listed("KDE");
    if kde_marker && ask.kwin() {
        return Desktop::Kde;
    }
    // A marker without a live answer (or none at all): name what we can.
    if listed("niri") && ask.niri(&env("NIRI_SOCKET").unwrap_or_default()) {
        return Desktop::Niri;
    }
    Desktop::Other(first_name(&current))
}

fn first_name(current: &str) -> String {
    match current.split(':').next().unwrap_or("").trim() {
        "" => "this desktop".into(),
        "KDE" => "KDE Plasma".into(),
        n => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Answers {
        niri: bool,
        kwin: bool,
    }
    impl Ask for Answers {
        fn niri(&self, _: &str) -> bool {
            self.niri
        }
        fn kwin(&self) -> bool {
            self.kwin
        }
    }
    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn niri_and_plasma_are_recognised() {
        let niri = env(&[("XDG_CURRENT_DESKTOP", "niri"), ("NIRI_SOCKET", "/run/user/1000/niri.sock"), ("XDG_SESSION_TYPE", "wayland")]);
        assert_eq!(classify(&niri, &Answers { niri: true, kwin: false }), Desktop::Niri);
        // a Plasma 6.8 session (2026-12-27).
        let kde = env(&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_FULL_SESSION", "true"), ("KDE_SESSION_VERSION", "6"), ("XDG_SESSION_TYPE", "wayland")]);
        assert_eq!(classify(&kde, &Answers { niri: false, kwin: true }), Desktop::Kde);
    }

    #[test]
    fn a_left_over_marker_needs_a_live_answer() {
        // A terminal opened under Niri, reused in Plasma: Niri's socket
        // name is still set, but Niri isn't there.
        let e = env(&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_FULL_SESSION", "true"), ("NIRI_SOCKET", "/run/user/1000/niri.sock")]);
        assert_eq!(classify(&e, &Answers { niri: false, kwin: true }), Desktop::Kde);
        // KDE's marker, but KWin doesn't answer.
        let e = env(&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_FULL_SESSION", "true")]);
        assert_eq!(classify(&e, &Answers { niri: false, kwin: false }), Desktop::Other("KDE Plasma".into()));
    }

    #[test]
    fn the_settings_word_picks_the_choice() {
        assert_eq!(Choice::from_config(None), Choice::Auto);
        assert_eq!(Choice::from_config(Some("auto")), Choice::Auto);
        assert_eq!(Choice::from_config(Some("Niri")), Choice::Niri);
        assert_eq!(Choice::from_config(Some("kde")), Choice::Kde);
        assert_eq!(Choice::from_config(Some("hyprland")), Choice::Auto, "not supported: back to Automatic");
        for c in [Choice::Auto, Choice::Niri, Choice::Kde] {
            assert_eq!(Choice::from_config(Some(c.word())), c);
            assert_eq!(Choice::from_u8(c.as_u8()), c);
        }
    }

    #[test]
    fn others_are_named_and_not_supported() {
        let gnome = env(&[("XDG_CURRENT_DESKTOP", "ubuntu:GNOME"), ("XDG_SESSION_TYPE", "wayland")]);
        assert_eq!(classify(&gnome, &Answers { niri: false, kwin: false }), Desktop::Other("ubuntu".into()));
        let sway = env(&[("XDG_CURRENT_DESKTOP", "sway")]);
        assert_eq!(classify(&sway, &Answers { niri: false, kwin: false }).name(), "sway");
        assert_eq!(classify(&env(&[]), &Answers { niri: false, kwin: false }).name(), "this desktop");
        let x11 = env(&[("XDG_CURRENT_DESKTOP", "KDE"), ("KDE_FULL_SESSION", "true"), ("XDG_SESSION_TYPE", "x11")]);
        assert_eq!(classify(&x11, &Answers { niri: false, kwin: true }), Desktop::Other("KDE Plasma (X11)".into()));
    }
}
