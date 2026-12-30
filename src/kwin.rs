//! Asking KDE Plasma's window manager (KWin) which window is in front and
//! which screen it's on. (2026-12-27, Plasma 6.)
//!
//! Plasma has no command-line tool for this, unlike `niri msg`. What it
//! has is scripting: the overlay hands KWin a three-line script over
//! D-Bus, the script reads the active window and calls the overlay back
//! over D-Bus with what it found, and the overlay unloads it again. Nothing
//! stays installed in KWin, and nothing in the user's settings changes.
//!
//! Probed on Plasma 6.8.4 (2026-12-27): `workspace.activeWindow`
//! gives `resourceClass` (the app id: "kitty"), `resourceName`, `pid`, and
//! `output.name` (the monitor's connector, "DP-2", the same name GTK uses).

use gtk4::gio;
use gtk4::glib::{self, prelude::*};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What KWin said is in front.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Active {
    /// No window has focus.
    pub none: bool,
    /// The app id (Wayland) or the window class (X11 / XWayland).
    pub class: String,
    /// The X11 instance name, the second half of an X11 window's class.
    pub name: String,
    pub pid: Option<u64>,
    /// The connector name of the window's monitor, or the active screen's
    /// when no window has focus.
    pub output: String,
}

/// How long to wait for KWin's answer. It comes back in a few
/// milliseconds; a busy desktop gets some room, and a stuck one can't hold
/// the press up for long.
const WAIT: Duration = Duration::from_millis(500);

const IFACE: &str = "local.overlay.WindowProbe";
const PROBE_XML: &str = r#"<node><interface name="local.overlay.WindowProbe">
<method name="Report"><arg name="json" type="s" direction="in"/></method>
</interface></node>"#;

/// Does KWin answer on D-Bus? (Is this Plasma, for real?)
pub fn present() -> bool {
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else { return false };
    conn.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&("org.kde.KWin",).to_variant()),
        Some(glib::VariantTy::new("(b)").unwrap()),
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    )
    .ok()
    .and_then(|v| v.get::<(bool,)>())
    .is_some_and(|(b,)| b)
}

/// Ask KWin now. Safe from any thread: the answer is waited for in a
/// private loop, never the main one.
pub fn active() -> Result<Active, String> {
    let a = read(&ask(ACTIVE_JS)?)?;
    remember_if_game(&a);
    Ok(a)
}

/// What the script reads: the active window, or the active screen.
const ACTIVE_JS: &str = r#"var w = workspace.activeWindow;
var s = workspace.activeScreen;
var r = w ? { "class": String(w.resourceClass), "name": String(w.resourceName), "pid": w.pid, "output": w.output ? String(w.output.name) : "" }
          : { "none": true, "output": s ? String(s.name) : "" };"#;

/// The game's window, as last seen in front at a key press: (pid, class).
static GAME: Mutex<Option<(u64, String)>> = Mutex::new(None);

fn remember_if_game(a: &Active) {
    let game = crate::focus::is_game_app_id(&a.class) || crate::focus::is_game_app_id(&a.name);
    if let (true, Some(pid)) = (game, a.pid) {
        *GAME.lock().unwrap() = Some((pid, a.class.clone()));
    }
}

/// The panel has let go of the keyboard (Settings or the Market closed,
/// or the panel hid). On Plasma a click into the panel makes it the active
/// window and the game drops behind the taskbar (2026-12-27); this hands the game its place back. Only when nothing
/// else took over meanwhile: no window is active, or the overlay is, or
/// Plasma's own desktop or taskbar (where focus lands when the panel
/// hides).
pub fn return_focus() {
    let game = GAME.lock().unwrap().clone();
    let js = give_back_js(std::process::id(), game.as_ref());
    match ask(&js) {
        Ok(r) if r.contains("\"done\":true") => eprintln!("[kwin] the game is the active window again"),
        Ok(_) => {}
        Err(e) => eprintln!("[kwin] couldn't hand focus back: {e}"),
    }
}

/// `return_focus`, a moment from now (once KWin has seen the panel let
/// go), and only on Plasma. Main thread.
pub fn return_focus_soon() {
    if *crate::desktop::current() == crate::desktop::Desktop::Kde {
        glib::timeout_add_local_once(Duration::from_millis(120), return_focus);
    }
}

/// The give-back script: the remembered game window, else any window the
/// game rules recognise by name (titles never count).
fn give_back_js(our_pid: u32, game: Option<&(u64, String)>) -> String {
    let (pid, class) = game.map(|(p, c)| (*p, c.replace(['"', '\\'], ""))).unwrap_or((0, String::new()));
    format!(
        r#"var a = workspace.activeWindow;
var done = false;
function isGame(w) {{
    if ({pid} > 0 && w.pid == {pid} && String(w.resourceClass) == "{class}") return true;
    var c = String(w.resourceClass).toLowerCase(), n = String(w.resourceName).toLowerCase();
    var named = function (x) {{ return x == "steam_app_2694490" || (x.indexOf("pathofexile") == 0 && x.slice(-4) == ".exe"); }};
    return named(c) || named(n);
}}
if (!a || a.pid == {our_pid} || a.desktopWindow || a.dock) {{
    var list = workspace.stackingOrder;
    for (var i = list.length - 1; i >= 0; i--) {{
        if (isGame(list[i])) {{ workspace.activeWindow = list[i]; done = true; break; }}
    }}
}}
var r = {{ "done": done }};"#
    )
}

/// Run `js` in KWin; it must leave its answer in `r`, which comes back as
/// JSON.
fn ask(js: &str) -> Result<String, String> {
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).map_err(|e| e.to_string())?;
    let me = conn.unique_name().ok_or("no D-Bus name")?.to_string();
    let path = format!("/local/overlay/WindowProbe{n}");
    let plugin = format!("overlay-window-probe-{}-{n}", std::process::id());
    let dir = glib::user_runtime_dir().join("exiled-overlay");
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't make {}: {e}", dir.display()))?;
    let file = dir.join(format!("{plugin}.js"));
    std::fs::write(&file, script(js, &me, &path)).map_err(|e| format!("couldn't write the KWin script: {e}"))?;

    let ctx = glib::MainContext::new();
    let answer: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let result = ctx.with_thread_default(|| -> Result<String, String> {
        let info = gio::DBusNodeInfo::for_xml(PROBE_XML).map_err(|e| e.to_string())?;
        let iface = info.lookup_interface(IFACE).ok_or("probe interface")?;
        let got = answer.clone();
        let id = conn
            .register_object(&path, &iface)
            .method_call(move |_c, _sender, _path, _iface, _method, params, inv| {
                if let Some((json,)) = params.get::<(String,)>() {
                    *got.lock().unwrap() = Some(json);
                }
                inv.return_value(None);
            })
            .build()
            .map_err(|e| e.to_string())?;
        let ran = run_script(&conn, &file, &plugin);
        let deadline = Instant::now() + WAIT;
        while ran.is_ok() && answer.lock().unwrap().is_none() && Instant::now() < deadline {
            if !ctx.iteration(false) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let _ = conn.unregister_object(id);
        unload(&conn, &plugin);
        ran?;
        answer.lock().unwrap().take().ok_or_else(|| "KWin didn't answer in time".to_string())
    });
    let _ = std::fs::remove_file(&file);
    result.map_err(|e| e.to_string())?
}

/// The script KWin runs: `js`, then a call back to the overlay with `r`.
fn script(js: &str, me: &str, path: &str) -> String {
    format!("{js}\ncallDBus(\"{me}\", \"{path}\", \"{IFACE}\", \"Report\", JSON.stringify(r));\n")
}

fn run_script(conn: &gio::DBusConnection, file: &std::path::Path, plugin: &str) -> Result<(), String> {
    let call = |path: &str, iface: &str, method: &str, args: Option<&glib::Variant>| {
        conn.call_sync(Some("org.kde.KWin"), path, iface, method, args, None, gio::DBusCallFlags::NONE, 1000, None::<&gio::Cancellable>)
    };
    let id = call(
        "/Scripting",
        "org.kde.kwin.Scripting",
        "loadScript",
        Some(&(file.display().to_string(), plugin).to_variant()),
    )
    .map_err(|e| format!("KWin didn't take the script: {e}"))?
    .get::<(i32,)>()
    .map(|(i,)| i)
    .ok_or("KWin's answer to loadScript couldn't be read")?;
    if id < 0 {
        return Err("KWin refused the script".into());
    }
    call(&format!("/Scripting/Script{id}"), "org.kde.kwin.Script", "run", None)
        .map_err(|e| format!("KWin didn't run the script: {e}"))?;
    Ok(())
}

fn unload(conn: &gio::DBusConnection, plugin: &str) {
    let _ = conn.call_sync(
        Some("org.kde.KWin"),
        "/Scripting",
        "org.kde.kwin.Scripting",
        "unloadScript",
        Some(&(plugin,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        None::<&gio::Cancellable>,
    );
}

/// The script's answer.
fn read(json: &str) -> Result<Active, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("KWin's answer couldn't be read ({e})"))?;
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    Ok(Active {
        none: v["none"].as_bool().unwrap_or(false),
        class: s("class"),
        name: s("name"),
        pid: v["pid"].as_u64().filter(|p| *p > 0),
        output: s("output"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answers_are_read() {
        // Plasma 6.8.4, kitty in front (2026-12-27).
        let a = read(r#"{"class":"kitty","name":"kitty","pid":93352,"output":"DP-2"}"#).unwrap();
        assert_eq!(a, Active { none: false, class: "kitty".into(), name: "kitty".into(), pid: Some(93352), output: "DP-2".into() });
        let empty = read(r#"{"none":true,"output":"HDMI-A-1"}"#).unwrap();
        assert!(empty.none && empty.output == "HDMI-A-1" && empty.pid.is_none());
        assert!(read("nope").is_err());
    }

    #[test]
    fn the_script_calls_this_overlay_back() {
        let s = script(ACTIVE_JS, ":1.42", "/local/overlay/WindowProbe3");
        assert!(s.contains(r#"callDBus(":1.42", "/local/overlay/WindowProbe3", "local.overlay.WindowProbe", "Report""#));
        assert!(s.contains("workspace.activeWindow") && !s.contains("caption"), "titles are never read");
    }

    #[test]
    fn the_give_back_only_acts_when_nothing_else_took_over() {
        let js = give_back_js(4242, Some(&(777, "steam_app_2694490".into())));
        assert!(js.contains("if (!a || a.pid == 4242 || a.desktopWindow || a.dock)"));
        assert!(js.contains("w.pid == 777 && String(w.resourceClass) == \"steam_app_2694490\""));
        assert!(!js.contains("caption"), "titles are never read");
        let none = give_back_js(1, None);
        assert!(none.contains("if (0 > 0"), "no remembered window: the name rules only");
    }

    /// By hand, on Plasma: `cargo test kwin_now -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn kwin_now() {
        for _ in 0..3 {
            let t = Instant::now();
            let a = active();
            println!("{:?} in {:?}", a, t.elapsed());
        }
    }

    /// By hand, on Plasma: KWin runs the give-back script. It acts only when
    /// nothing is active or the overlay is; from a terminal it must answer
    /// "done": false and change nothing.
    #[test]
    #[ignore]
    fn kwin_give_back_runs() {
        let r = ask(&give_back_js(0, None)).unwrap();
        println!("{r}");
        assert_eq!(r, r#"{"done":false}"#);
    }
}
