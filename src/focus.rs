// Is Path of Exile 2 the window in front? (Security review, 2026-12-26.)
//
// The copy keys are real key presses: they go to whichever window has the
// keyboard. Pressed into a terminal, Ctrl+C stops whatever is running
// there; in an editor or a browser it copies over the clipboard. So right
// before any key is pressed, the overlay asks the desktop (Niri, or KDE
// Plasma's KWin since 2026-12-27) which window is in front, and presses
// nothing unless it is the game. If the desktop can't be asked, or isn't
// one the overlay knows, nothing is pressed either.
//
// How the game is recognised (any one is enough):
//   * Steam (Proton): the window's app id is steam_app_2694490, the game's
//     Steam id (Steam's own library lists 2694490 as Path of Exile 2).
//   * Wine, Lutris, Heroic: the app id is the program's name, such as
//     PathOfExile.exe or PathOfExileSteam.exe (any case).
//   * The same names as an X11 window's class or instance name (the game
//     under XWayland; KWin reports both).
//   * The window's own program is the game (its process name), the same
//     test Sales uses to see whether the game is running.
// Window titles are never trusted: any program can call its window
// "Path of Exile 2".

use anyhow::{bail, Result};

/// The game's window under Steam: "steam_app_" + its Steam id.
pub const STEAM_APP_ID: &str = "steam_app_2694490";

/// What the desktop says is in front.
#[derive(Debug, PartialEq)]
pub enum Front {
    Game,
    /// Another window; its app id.
    Other(String),
    /// No window has focus (an empty workspace).
    NoWindow,
    /// The desktop couldn't be asked, or its answer couldn't be read; why.
    Unknown(String),
    /// A desktop the overlay can't ask (its name).
    Unsupported(String),
}

/// Ask the desktop now.
pub fn front() -> Front {
    use crate::desktop::Desktop;
    match crate::desktop::current() {
        Desktop::Niri => niri_front(),
        Desktop::Kde => match crate::kwin::active() {
            Ok(a) => judge_kwin(&a, |pid| std::fs::read(format!("/proc/{pid}/cmdline")).ok()),
            Err(why) => Front::Unknown(why),
        },
        other => Front::Unsupported(other.name().to_string()),
    }
}

/// KWin's answer, judged by the same rules as Niri's.
fn judge_kwin(a: &crate::kwin::Active, cmdline_of: impl Fn(u64) -> Option<Vec<u8>>) -> Front {
    if a.none {
        return Front::NoWindow;
    }
    let by_program = a.pid.and_then(&cmdline_of).is_some_and(|c| crate::sales::is_game_program(&c));
    if is_game_app_id(&a.class) || is_game_app_id(&a.name) || by_program {
        Front::Game
    } else {
        Front::Other(a.class.clone())
    }
}

/// Ask Niri.
fn niri_front() -> Front {
    let out = match std::process::Command::new("niri").args(["msg", "-j", "focused-window"]).output() {
        Ok(o) if o.status.success() => o,
        Ok(o) => {
            let why = String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("").trim().to_string();
            return Front::Unknown(if why.is_empty() { "Niri gave no answer".into() } else { why });
        }
        Err(e) => return Front::Unknown(format!("couldn't run niri: {e}")),
    };
    read(&out.stdout, |pid| std::fs::read(format!("/proc/{pid}/cmdline")).ok())
}

/// Niri's answer: the focused window as JSON, or `null`. `cmdline_of`
/// reads a process's command line (tests pass their own).
fn read(json: &[u8], cmdline_of: impl Fn(u64) -> Option<Vec<u8>>) -> Front {
    let v: serde_json::Value = match serde_json::from_slice(json) {
        Ok(v) => v,
        Err(e) => return Front::Unknown(format!("Niri's answer couldn't be read ({e})")),
    };
    if v.is_null() {
        return Front::NoWindow;
    }
    let app_id = v["app_id"].as_str().unwrap_or("");
    let by_program = v["pid"].as_u64().and_then(&cmdline_of).is_some_and(|c| crate::sales::is_game_program(&c));
    if is_game_app_id(app_id) || by_program {
        Front::Game
    } else {
        Front::Other(app_id.to_string())
    }
}

/// The game's window, by its app id alone.
pub fn is_game_app_id(app_id: &str) -> bool {
    let a = app_id.trim().to_ascii_lowercase();
    a == STEAM_APP_ID || (a.starts_with("pathofexile") && a.ends_with(".exe"))
}

/// Ok only when the game is in front; otherwise why no keys are pressed,
/// in words for the panel.
pub fn require_game() -> Result<()> {
    match front() {
        Front::Game => Ok(()),
        Front::Other(app_id) => {
            eprintln!("[focus] the window in front is '{app_id}', not the game: no keys pressed");
            bail!(not_the_game(&app_id))
        }
        Front::NoWindow => {
            eprintln!("[focus] no window in front: no keys pressed");
            bail!(NO_WINDOW)
        }
        Front::Unknown(why) => {
            let desk = crate::desktop::current().name();
            eprintln!("[focus] couldn't ask {desk} ({why}): no keys pressed");
            bail!("Couldn't ask {desk} which window is in front,\nso no keys were pressed.\n({why})")
        }
        Front::Unsupported(desk) => {
            eprintln!("[focus] {desk} isn't supported: no keys pressed");
            bail!("The price-check key works on Niri and KDE Plasma.\nOn {desk} the overlay can't check that Path of Exile 2 is in front,\nso no keys were pressed. The Market and History still work.")
        }
    }
}

/// The panel's words when the desktop says no window is in front (an
/// empty workspace, or a menu or panel has the keyboard): the same three
/// short lines as another window (2026-12-28: "No window is in
/// front" on one long line was confusing).
const NO_WINDOW: &str = "Path of Exile 2 isn't the window in front,\nso no keys were pressed.\nClick into the game, hover an item and press the key again.";

/// Wait (up to `most`) for the game to be in front again, after the panel
/// handed back the keyboard. Off the main thread.
pub fn wait_for_game(most: std::time::Duration) {
    let until = std::time::Instant::now() + most;
    while std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(40));
        if front() == Front::Game {
            return;
        }
    }
}

/// The panel's words when another window is in front: three short lines
/// (2026-12-26: one long line was hard to read).
fn not_the_game(app_id: &str) -> String {
    let shown = if app_id.is_empty() { "another window" } else { app_id };
    format!("Path of Exile 2 isn't the window in front ({shown} is),\nso no keys were pressed.\nClick into the game, hover an item and press the key again.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(app_id: &str, pid: u64) -> Vec<u8> {
        format!(r#"{{"id":7,"title":"x","app_id":"{app_id}","pid":{pid},"workspace_id":1,"is_focused":true,"is_floating":false,"is_urgent":false}}"#).into_bytes()
    }
    fn no_program(_: u64) -> Option<Vec<u8>> {
        None
    }

    #[test]
    fn the_game_under_steam_or_wine_is_recognised() {
        assert_eq!(read(&window("steam_app_2694490", 1), no_program), Front::Game);
        assert_eq!(read(&window("PathOfExileSteam.exe", 1), no_program), Front::Game);
        assert_eq!(read(&window("pathofexile.exe", 1), no_program), Front::Game);
    }

    #[test]
    fn other_windows_get_no_keys() {
        // A terminal: plain Ctrl+C would stop whatever runs there.
        assert_eq!(read(&window("kitty", 1), no_program), Front::Other("kitty".into()));
        assert_eq!(read(&window("brave-browser", 1), no_program), Front::Other("brave-browser".into()));
        // Another Steam game, and look-alike names.
        assert_eq!(read(&window("steam_app_238960", 1), no_program), Front::Other("steam_app_238960".into()));
        assert!(!is_game_app_id("pathofexile-trade-helper"));
        assert!(!is_game_app_id("steam_app_26944901"));
    }

    #[test]
    fn the_message_is_three_lines() {
        let m = not_the_game("kitty");
        assert_eq!(
            m.lines().collect::<Vec<_>>(),
            [
                "Path of Exile 2 isn't the window in front (kitty is),",
                "so no keys were pressed.",
                "Click into the game, hover an item and press the key again.",
            ]
        );
        assert!(not_the_game("").starts_with("Path of Exile 2 isn't the window in front (another window is),"));
        // The panel keeps the breaks (no " — " split, text escaped as is).
        assert_eq!(crate::panel::error_markup(&m).matches('\n').count(), 2);
    }

    #[test]
    fn no_window_reads_like_another_window_in_short_lines() {
        let lines: Vec<&str> = NO_WINDOW.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(lines.iter().all(|l| l.chars().count() <= 60), "{lines:?}");
        assert_eq!(lines[0], "Path of Exile 2 isn't the window in front,");
        assert_eq!(lines[2], not_the_game("x").lines().nth(2).unwrap(), "same advice as another window");
    }

    #[test]
    fn the_title_alone_never_counts() {
        let json = br#"{"id":1,"title":"Path of Exile 2","app_id":"kitty","pid":5}"#;
        assert_eq!(read(json, no_program), Front::Other("kitty".into()));
    }

    #[test]
    fn the_windows_own_program_counts() {
        let game = |_: u64| Some(b"Z:\\games\\Path of Exile 2\\PathOfExile.exe\0--flag\0".to_vec());
        assert_eq!(read(&window("", 42), game), Front::Game);
        let shell = |_: u64| Some(b"/usr/bin/fish\0".to_vec());
        assert_eq!(read(&window("", 42), shell), Front::Other(String::new()));
    }

    #[test]
    fn kwin_answers_are_judged_the_same_way() {
        use crate::kwin::Active;
        let w = |class: &str, name: &str| Active { class: class.into(), name: name.into(), pid: Some(1), output: "DP-2".into(), none: false };
        assert_eq!(judge_kwin(&w("steam_app_2694490", "steam_app_2694490"), no_program), Front::Game);
        assert_eq!(judge_kwin(&w("PathOfExile.exe", "pathofexile.exe"), no_program), Front::Game);
        // XWayland: the class may be generic, the instance name the game's.
        assert_eq!(judge_kwin(&w("Wine", "pathofexilesteam.exe"), no_program), Front::Game);
        assert_eq!(judge_kwin(&w("kitty", "kitty"), no_program), Front::Other("kitty".into()));
        assert_eq!(judge_kwin(&w("org.kde.plasmashell", "plasmashell"), no_program), Front::Other("org.kde.plasmashell".into()));
        let game = |_: u64| Some(b"C:\\PathOfExile.exe\0".to_vec());
        assert_eq!(judge_kwin(&w("", ""), game), Front::Game);
        assert_eq!(judge_kwin(&Active { none: true, ..Default::default() }, game), Front::NoWindow);
    }

    /// By hand, on the real desktop: what is in front right now?
    /// `cargo test window_in_front_now -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn window_in_front_now() {
        println!("in front: {:?}", front());
    }

    #[test]
    fn no_window_or_an_unreadable_answer_means_no_keys() {
        assert_eq!(read(b"null", no_program), Front::NoWindow);
        assert!(matches!(read(b"not json", no_program), Front::Unknown(_)));
    }
}
