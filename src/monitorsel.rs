//! Output selection at trigger time.
//!
//! "auto" asks the desktop which output currently holds focus — at keybind
//! time that is the game, so the panel hooks to whichever monitor the game
//! is playing on. Niri: `niri msg -j focused-output`; KDE Plasma: the
//! active window's monitor, from KWin (`kwin.rs`, 2026-12-27). An explicit connector pins directly. Every failure falls back down a
//! chain with an eprintln breadcrumb — never a silent wrong screen:
//!   connector match -> position match -> compositor default.

use gtk4::gdk;
use gtk4::prelude::*;
use crate::config::MonitorSel;

#[derive(serde::Deserialize)]
struct NiriOutput {
    name: String,
    #[allow(dead_code)]
    logical: Option<NiriLogical>,
}

#[derive(serde::Deserialize)]
struct NiriLogical {
    x: i32,
    y: i32,
}

/// Resolve which GDK monitor the panel should anchor to, given the config
/// knob. `None` means "let the compositor choose" (deliberate last resort).
pub fn resolve(sel: &MonitorSel) -> Option<gdk::Monitor> {
    match sel {
        MonitorSel::Connector(name) => match gdk_connector_match(&gdk_monitors(), name) {
            Some(m) => Some(m),
            None => {
                eprintln!("[monitorsel] connector '{name}' not found — falling back to auto");
                resolve_auto()
            }
        },
        MonitorSel::Auto => resolve_auto(),
        MonitorSel::Index(i) => {
            let mons = gdk_monitors();
            mons.get(*i).cloned().or_else(|| {
                eprintln!(
                    "[monitorsel] index {i} out of range ({}) — compositor default",
                    mons.len()
                );
                None
            })
        }
    }
}

fn resolve_auto() -> Option<gdk::Monitor> {
    use crate::desktop::Desktop;
    let desk = crate::desktop::current();
    let asked = match desk {
        Desktop::Niri => niri_focused_output(),
        Desktop::Kde => match crate::kwin::active() {
            Ok(a) if !a.output.is_empty() => Some((a.output, None)),
            Ok(_) => None,
            Err(e) => {
                eprintln!("[monitorsel] KWin: {e}");
                None
            }
        },
        Desktop::Other(_) => None,
    };
    let (name, pos) = match asked {
        Some(v) => v,
        None => {
            eprintln!("[monitorsel] {}: focused monitor unavailable — compositor default", desk.name());
            return None;
        }
    };

    let mons = gdk_monitors();

    // Match 1: GDK connector equals niri's output name (e.g. both "DP-3").
    if let Some(m) = gdk_connector_match(&mons, &name) {
        return Some(m);
    }

    // Match 2: logical position from niri against GDK monitor geometry.
    if let Some((x, y)) = pos {
        for m in &mons {
            let g = m.geometry();
            if g.x() == x && g.y() == y {
                eprintln!("[monitorsel] matched '{name}' by position {x},{y}");
                return Some(m.clone());
            }
        }
    }

    eprintln!("[monitorsel] no GDK monitor matches the desktop's output '{name}'");
    None
}

/// Ask niri for the focused output: connector name plus logical position.
/// One process spawn per trigger — cheap enough for a keybind path.
fn niri_focused_output() -> Option<(String, Option<(i32, i32)>)> {
    let out = std::process::Command::new("niri")
        .args(["msg", "-j", "focused-output"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let parsed: NiriOutput = match serde_json::from_str(&text) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("[monitorsel] couldn't parse focused-output JSON: {e}");
            return None;
        }
    };
    Some((parsed.name, parsed.logical.map(|l| (l.x, l.y))))
}

fn gdk_monitors() -> Vec<gdk::Monitor> {
    let mut out = Vec::new();
    if let Some(disp) = gdk::Display::default() {
        let mons = disp.monitors();
        for i in 0..mons.n_items() {
            if let Some(obj) = mons.item(i) {
                if let Ok(m) = obj.downcast::<gdk::Monitor>() {
                    out.push(m);
                }
            }
        }
    }
    out
}

fn gdk_connector_match(mons: &[gdk::Monitor], connector: &str) -> Option<gdk::Monitor> {
    for m in mons {
        // try_property: missing/odd property degrades to None, not a panic.
        if m.find_property("connector").is_none() {
            continue;
        }
        if let Some(c) = m.property::<Option<String>>("connector") {
            if c.eq_ignore_ascii_case(connector) {
                return Some(m.clone());
            }
        }
    }
    None
}
