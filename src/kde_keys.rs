//! The overlay's two keys on KDE Plasma (2026-12-27: "KDE should
//! behave exactly like Niri").
//!
//! On Niri the keys live in a small bind file of ours (`keybinds.rs`). On
//! Plasma they are registered with KDE's own shortcut service
//! (kglobalaccel), the way every KDE program registers its global keys:
//! they show up in System Settings → Keyboard → Shortcuts under "Exiled
//! Overlay", where they can also be changed, and KDE keeps them. No file
//! is written by the overlay. A press reaches the running overlay as a
//! D-Bus signal (no new program starts), and goes to the same place a
//! Niri key press goes.
//!
//! While the overlay isn't running its keys are marked inactive, so the
//! game gets Ctrl+Alt+D back.
//!
//! Probed on Plasma 6.8.4 (2026-12-27) with a throwaway
//! entry: set, report the owner of a key, change, and remove all work as
//! below; a removed entry leaves nothing in kglobalshortcutsrc.

use crate::keybinds::{Chord, Kind};
use gtk4::gio;
use gtk4::glib::{self, prelude::*};

/// Our entry in KDE's shortcut list.
pub const COMPONENT: &str = "exiled-overlay";
const FRIENDLY: &str = "Exiled Overlay";

/// kglobalaccel's flags: keys given are the defaults / the program is
/// running / use exactly these keys (not the ones KDE saved).
const IS_DEFAULT: u32 = 1;
const SET_PRESENT: u32 = 2;
const NO_AUTOLOADING: u32 = 4;

/// Our entry's name; tests use a throwaway one so they never touch the
/// real keys.
fn component() -> &'static str {
    if cfg!(test) {
        "zz-overlay-live-test"
    } else {
        COMPONENT
    }
}

fn action_id(kind: Kind) -> Vec<String> {
    let (unique, friendly) = match kind {
        Kind::Price => ("price-check", "Price check"),
        Kind::Close => ("close", "Close the overlay"),
    };
    vec![component().into(), unique.into(), FRIENDLY.into(), friendly.into()]
}

fn kind_of(action: &str) -> Option<Kind> {
    match action {
        "price-check" => Some(Kind::Price),
        "close" => Some(Kind::Close),
        _ => None,
    }
}

fn call(method: &str, args: glib::Variant, reply: Option<&str>) -> Result<glib::Variant, String> {
    let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).map_err(|e| e.to_string())?;
    conn.call_sync(
        Some("org.kde.kglobalaccel"),
        "/kglobalaccel",
        "org.kde.KGlobalAccel",
        method,
        Some(&args),
        reply.map(|r| glib::VariantTy::new(r).unwrap()),
        gio::DBusCallFlags::NONE,
        2000,
        None::<&gio::Cancellable>,
    )
    .map_err(|e| format!("KDE's shortcut service didn't answer ({e})"))
}

/// The key KDE has saved for one of our keys (None: not set).
pub fn saved(kind: Kind) -> Result<Option<Chord>, String> {
    let v = call("shortcutKeys", (action_id(kind),).to_variant(), Some("(a(ai))"))?;
    let (seqs,) = v.get::<(Vec<(Vec<i32>,)>,)>().ok_or("KDE's answer couldn't be read")?;
    Ok(seqs.first().and_then(|(s,)| s.first()).and_then(|k| chord_from_qt(*k)))
}

/// Register one key and make it live. Err when KDE gave it to someone else.
pub fn set(kind: Kind, chord: &Chord) -> Result<(), String> {
    let code = qt_key(chord).ok_or_else(|| format!("{} can't be used as a KDE shortcut. Pick another key.", chord.display()))?;
    let id = action_id(kind);
    call("doRegister", (id.clone(),).to_variant(), None)?;
    let default = Chord::ctrl_alt(match kind {
        Kind::Price => crate::keybinds::DEFAULT_PRICE,
        Kind::Close => crate::keybinds::DEFAULT_CLOSE,
    });
    if let Some(d) = qt_key(&default) {
        let _ = call("setShortcutKeys", (id.clone(), vec![(vec![d],)], IS_DEFAULT).to_variant(), Some("(a(ai))"));
    }
    let v = call("setShortcutKeys", (id, vec![(vec![code],)], SET_PRESENT | NO_AUTOLOADING).to_variant(), Some("(a(ai))"))?;
    let (got,) = v.get::<(Vec<(Vec<i32>,)>,)>().ok_or("KDE's answer couldn't be read")?;
    if got.first().and_then(|(s,)| s.first()) == Some(&code) {
        Ok(())
    } else {
        Err(match owner(chord) {
            Some(who) => format!("{} is already used in KDE ({who}). Pick another key.", chord.display()),
            None => format!("KDE didn't accept {}. Pick another key.", chord.display()),
        })
    }
}

/// Take one of our keys out of KDE's list altogether.
pub fn remove(kind: Kind) {
    let _ = call("unregister", (component(), action_id(kind)[1].as_str()).to_variant(), Some("(b)"));
}

/// Who else in KDE uses this key ("KWin: Show Desktop"), if anyone.
pub fn owner(chord: &Chord) -> Option<String> {
    let code = qt_key(chord)?;
    let v = call("globalShortcutsByKey", ((vec![code],), (0i32,)).to_variant(), Some("(a(ssssssaiai))")).ok()?;
    type Info = (String, String, String, String, String, String, Vec<i32>, Vec<i32>);
    let (list,) = v.get::<(Vec<Info>,)>()?;
    list.into_iter()
        .find(|i| i.2 != component())
        .map(|(_, action, _, component, ..)| format!("{component}: {action}"))
}

/// Overlay start: our saved keys go live again (KDE keeps them between
/// runs, but only a running program's keys are active).
pub fn activate_saved() {
    for kind in [Kind::Price, Kind::Close] {
        let id = action_id(kind);
        if let Ok(Some(chord)) = saved(kind) {
            if let Some(code) = qt_key(&chord) {
                let _ = call("doRegister", (id.clone(),).to_variant(), None);
                // Without "no autoloading": KDE keeps the key it saved,
                // including one changed in System Settings.
                let _ = call("setShortcutKeys", (id, vec![(vec![code],)], SET_PRESENT).to_variant(), Some("(a(ai))"));
            }
        }
    }
}

/// Overlay quit: our keys stop catching presses, so the game gets them.
pub fn deactivate() {
    for kind in [Kind::Price, Kind::Close] {
        let _ = call("setInactive", (action_id(kind),).to_variant(), None);
    }
}

/// Our keys' presses, as they happen (on the main thread).
pub fn listen(on_press: impl Fn(Kind) + 'static) {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else { return };
    #[allow(deprecated)]
    // Any sender: the signal comes from KDE's service under its private
    // bus name, so filtering by "org.kde.kglobalaccel" would miss it. Our
    // entry's name in the signal is the filter.
    conn.signal_subscribe(
        None,
        Some("org.kde.kglobalaccel.Component"),
        Some("globalShortcutPressed"),
        None,
        None,
        gio::DBusSignalFlags::NONE,
        move |_c, _sender, _path, _iface, _signal, params| {
            if let Some((component, action, _ts)) = params.get::<(String, String, i64)>() {
                if component == self::component() {
                    if let Some(k) = kind_of(&action) {
                        on_press(k);
                    }
                }
            }
        },
    );
}

// ------------------------------------------------------------ key codes --
// KDE names keys with Qt's numbers: modifier bits plus a key number.

const SHIFT: i32 = 0x0200_0000;
const CTRL: i32 = 0x0400_0000;
const ALT: i32 = 0x0800_0000;
const META: i32 = 0x1000_0000;
const KEYPAD: i32 = 0x2000_0000;

/// Keys with names (as GTK names them) and their Qt numbers.
const NAMED: &[(&str, i32)] = &[
    ("grave", 0x60),
    ("minus", 0x2d),
    ("equal", 0x3d),
    ("comma", 0x2c),
    ("period", 0x2e),
    ("slash", 0x2f),
    ("backslash", 0x5c),
    ("semicolon", 0x3b),
    ("apostrophe", 0x27),
    ("bracketleft", 0x5b),
    ("bracketright", 0x5d),
    ("space", 0x20),
    ("escape", 0x0100_0000),
    ("tab", 0x0100_0001),
    ("backspace", 0x0100_0003),
    ("return", 0x0100_0004),
    ("insert", 0x0100_0006),
    ("delete", 0x0100_0007),
    ("pause", 0x0100_0008),
    ("print", 0x0100_0009),
    ("home", 0x0100_0010),
    ("end", 0x0100_0011),
    ("left", 0x0100_0012),
    ("up", 0x0100_0013),
    ("right", 0x0100_0014),
    ("down", 0x0100_0015),
    ("page_up", 0x0100_0016),
    ("prior", 0x0100_0016),
    ("page_down", 0x0100_0017),
    ("next", 0x0100_0017),
];

const KEYPAD_NAMED: &[(&str, i32)] = &[("add", 0x2b), ("subtract", 0x2d), ("multiply", 0x2a), ("divide", 0x2f), ("decimal", 0x2e), ("enter", 0x0100_0005)];

/// A chord as KDE's number; None for a key KDE can't name.
pub fn qt_key(chord: &Chord) -> Option<i32> {
    let mut code = key_code(&chord.key.to_ascii_lowercase())?;
    for m in &chord.mods {
        code |= match m.as_str() {
            "ctrl" => CTRL,
            "alt" => ALT,
            "shift" => SHIFT,
            "super" | "mod" => META,
            _ => return None,
        };
    }
    Some(code)
}

fn key_code(k: &str) -> Option<i32> {
    let mut chars = k.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_lowercase() {
            return Some(c.to_ascii_uppercase() as i32);
        }
        if c.is_ascii_digit() {
            return Some(c as i32);
        }
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<i32>().ok()) {
        if (1..=35).contains(&n) {
            return Some(0x0100_0030 + n - 1);
        }
    }
    if let Some(rest) = k.strip_prefix("kp_") {
        if rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit()) {
            return Some(KEYPAD | rest.chars().next()? as i32);
        }
        return KEYPAD_NAMED.iter().find(|(n, _)| *n == rest).map(|(_, c)| KEYPAD | c);
    }
    NAMED.iter().find(|(n, _)| *n == k).map(|(_, c)| *c)
}

/// KDE's number as a chord (a key set in System Settings, for showing).
pub fn chord_from_qt(code: i32) -> Option<Chord> {
    if code == 0 {
        return None;
    }
    let mut mods = std::collections::BTreeSet::new();
    for (bit, name) in [(CTRL, "ctrl"), (ALT, "alt"), (SHIFT, "shift"), (META, "super")] {
        if code & bit != 0 {
            mods.insert(name.to_string());
        }
    }
    let keypad = code & KEYPAD != 0;
    let k = code & !(CTRL | ALT | SHIFT | META | KEYPAD);
    let key = if keypad {
        if (0x30..=0x39).contains(&k) {
            format!("kp_{}", (k as u8) as char)
        } else {
            format!("kp_{}", KEYPAD_NAMED.iter().find(|(_, c)| *c == k)?.0)
        }
    } else if (0x41..=0x5a).contains(&k) {
        ((k as u8) as char).to_ascii_lowercase().to_string()
    } else if (0x30..=0x39).contains(&k) {
        ((k as u8) as char).to_string()
    } else if (0x0100_0030..=0x0100_0052).contains(&k) {
        format!("f{}", k - 0x0100_0030 + 1)
    } else {
        NAMED.iter().find(|(_, c)| *c == k)?.0.to_string()
    };
    Some(Chord { mods, key })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_turn_into_kde_numbers_and_back() {
        // Probed: Ctrl+Alt+Shift+F20 = 251658307.
        assert_eq!(qt_key(&Chord::parse("Ctrl+Alt+Shift+F20")), Some(251_658_307));
        assert_eq!(qt_key(&Chord::ctrl_alt("d")), Some(0x0C00_0044));
        assert_eq!(qt_key(&Chord::ctrl_alt("x")), Some(0x0C00_0058));
        for k in ["d", "x", "7", "grave", "f5", "home", "page_down", "kp_3", "kp_add", "bracketleft", "space"] {
            let c = Chord::ctrl_alt(k);
            let back = chord_from_qt(qt_key(&c).unwrap()).unwrap();
            assert_eq!(qt_key(&back), qt_key(&c), "{k}");
        }
        assert_eq!(chord_from_qt(0x0C00_0044).unwrap().display(), "Ctrl+Alt+D");
        assert_eq!(chord_from_qt(META | 0x50).unwrap().display(), "Super+P");
        assert_eq!(qt_key(&Chord::ctrl_alt("dead_acute")), None, "a key KDE can't name is refused");
        assert_eq!(chord_from_qt(0), None);
    }

    #[test]
    fn our_entry_names() {
        assert_eq!(COMPONENT, "exiled-overlay");
        assert_eq!(action_id(Kind::Price), ["zz-overlay-live-test", "price-check", "Exiled Overlay", "Price check"]);
        assert_eq!(kind_of(&action_id(Kind::Close)[1]), Some(Kind::Close));
        assert_eq!(kind_of("something-else"), None);
    }

    /// By hand, on Plasma: set, read back, a press (KDE's own "invoke",
    /// no key is pressed), remove, under a throwaway entry and an unused
    /// key. Its own loop, as the overlay's main loop is in the app.
    /// `cargo test kde_keys_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn kde_keys_live() {
        let chord = Chord::parse("Ctrl+Alt+Shift+F20");
        set(Kind::Price, &chord).unwrap();
        assert_eq!(saved(Kind::Price).unwrap(), Some(chord.clone()));
        assert_eq!(owner(&chord), None, "ours doesn't count as someone else's");
        let got = std::rc::Rc::new(std::cell::Cell::new(None));
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let g = got.clone();
            listen(move |k| g.set(Some(k)));
            let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).unwrap();
            conn.call_sync(
                Some("org.kde.kglobalaccel"),
                "/component/zz_overlay_live_test",
                "org.kde.kglobalaccel.Component",
                "invokeShortcut",
                Some(&("price-check", "default").to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                2000,
                None::<&gio::Cancellable>,
            )
            .unwrap();
        })
        .unwrap();
        let t = std::time::Instant::now();
        while got.get().is_none() && t.elapsed() < std::time::Duration::from_secs(2) {
            ctx.iteration(false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        println!("press arrived: {:?} after {:?}", got.get(), t.elapsed());
        deactivate();
        remove(Kind::Price);
        remove(Kind::Close);
        assert_eq!(saved(Kind::Price).unwrap(), None);
        assert_eq!(got.get(), Some(Kind::Price));
    }
}
