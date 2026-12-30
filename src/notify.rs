// Desktop notifications (brief item 1, 2026-11-18: built now, ahead
// of the build window's price-floor alerts, with a test button).
//
// How: the freedesktop notification service over D-Bus, through GTK's own
// gio, so nothing new is added to the program. Probe on a test machine
// (2026-11-18): DMS's quickshell service, capabilities include "actions",
// so a notification can carry an "Open on Trade" button. Not every desktop
// shows buttons, so clicking the notification itself ("default" action)
// opens the same link: the feature never depends on buttons existing.
//
// Must be called on the GTK main thread (the click answers arrive there).

use gtk4::gio;
use gtk4::glib::{self, prelude::ToVariant};
use std::cell::RefCell;
use std::collections::HashMap;

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";
/// How many recent notification links are remembered for clicks.
const KEEP_LINKS: usize = 50;

thread_local! {
    /// The session connection, and the links of notifications still open
    /// (by notification id), once we're listening for clicks.
    static STATE: RefCell<Option<(gio::DBusConnection, HashMap<u32, String>)>> = const { RefCell::new(None) };
}

/// Connect once and listen for clicks on our notifications.
fn connection() -> Option<gio::DBusConnection> {
    if let Some(c) = STATE.with(|s| s.borrow().as_ref().map(|(c, _)| c.clone())) {
        return Some(c);
    }
    let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).ok()?;
    #[allow(deprecated)]
    conn.signal_subscribe(
        Some(DEST),
        Some(IFACE),
        None,
        Some(PATH),
        None,
        gio::DBusSignalFlags::NONE,
        |_c, _sender, _path, _iface, signal, params| match signal {
            // A button or the notification itself was clicked.
            "ActionInvoked" => {
                if let Some((id, action)) = params.get::<(u32, String)>() {
                    if action == "default" || action == "open" {
                        let url = STATE.with(|s| s.borrow().as_ref().and_then(|(_, m)| m.get(&id).cloned()));
                        match url {
                            Some(u) if u.starts_with(INTERNAL) => CLICKED.with(|c| c.borrow_mut().push(u)),
                            Some(u) => {
                                let _ = std::process::Command::new("xdg-open").arg(&u).spawn();
                            }
                            None => {}
                        }
                    }
                }
            }
            // "Closed" is NOT the end: when the popup fades, DMS reports it
            // closed (reason 1, expired) yet keeps it in its notification
            // centre, where it can still be clicked (2026-11-18). So links are kept; the newest KEEP_LINKS stay.
            _ => {}
        },
    );
    STATE.with(|s| *s.borrow_mut() = Some((conn.clone(), HashMap::new())));
    Some(conn)
}

/// The action list sent with a notification: one action, "default",
/// labelled "Open on Trade". Probes on DMS (2026-11-18): the default action
/// is BOTH the click on the notification and a button with its label, so a
/// second "open" action only duplicated the button. DMS always adds its own
/// "Close" (an extra "Dismiss" action just sat beside it), so it stays.
/// No link, no actions.
/// A Market alert's link: this, then the item's name.
pub const MARKET_LINK: &str = "overlay:market";

/// The link a Market alert carries for one item.
pub fn market_link(name: &str) -> String {
    format!("{MARKET_LINK}:{name}")
}

/// The item a Market alert's link names (None: the Market itself).
pub fn market_item(link: &str) -> Option<&str> {
    link.strip_prefix(MARKET_LINK)?.strip_prefix(':').filter(|n| !n.is_empty())
}

pub fn actions_for(link: Option<&str>) -> Vec<String> {
    match link {
        Some("overlay:trade-account") | Some(SETTINGS_PROBLEM_LINK) => vec!["default".into(), "Open Settings".into()],
        Some(l) if l.starts_with(MARKET_LINK) => vec!["default".into(), "Open Market".into()],
        Some(SALES_LINK) => vec!["default".into(), "Open Sales".into()],
        Some(l) if l.starts_with(INTERNAL) => vec!["default".into(), "Open Key binds".into()],
        Some(_) => vec!["default".into(), "Open on Trade".into()],
        None => vec![],
    }
}

/// The settings-file problem notice's link: opens Settings → General,
/// where the problem is spelled out.
pub const SETTINGS_PROBLEM_LINK: &str = "overlay:settings-problem";

/// A sales notice's link: opens History → Sales.
pub const SALES_LINK: &str = "overlay:sales";

/// Links starting with this open a place in the overlay itself (for now:
/// "overlay:keybinds", the key-bind clash warning) instead of the browser.
pub const INTERNAL: &str = "overlay:";

thread_local! {
    /// Clicked overlay links, waiting for the main loop (`take_clicked`).
    static CLICKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Follow a link inside the overlay, as if its notification was clicked.
pub fn click(link: &str) {
    CLICKED.with(|c| c.borrow_mut().push(link.to_string()));
}

/// Overlay links clicked since last asked.
pub fn take_clicked() -> Vec<String> {
    CLICKED.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// The kinds of notice, each with its own switch in Settings →
/// Notifications (2026-11-21).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// Key saved, key change undone, a key bind clash.
    KeyBinds,
    /// The POESESSID stopped working.
    TradeAccount,
    /// A starred Market item moved (`crate::alerts`).
    MarketAlerts,
    /// Something you listed sold while the game was closed (`sales.rs`).
    Sales,
    /// A newer Exiled Overlay is out. No switch of its own: only
    /// the main one silences it.
    AppUpdate,
}

/// Whether a notice of `kind` may be shown: the main switch and its own.
pub fn allowed(cfg: &crate::config::Config, kind: Kind) -> bool {
    cfg.notify_all
        && match kind {
            Kind::KeyBinds => cfg.notify_keybinds,
            Kind::TradeAccount => cfg.notify_trade_account,
            Kind::MarketAlerts => cfg.notify_market_alerts,
            Kind::Sales => cfg.notify_sales,
            Kind::AppUpdate => true,
        }
}

/// A notice of `kind`: shown only if Settings → Notifications allows it
/// (otherwise silently skipped, returning false).
pub fn send_as(kind: Kind, summary: &str, body: &str, link: Option<&str>) -> bool {
    send_as_pictured(kind, summary, body, link, None)
}

/// `send_as` with a picture of the item it's about (a Market alert's orb).
pub fn send_as_pictured(kind: Kind, summary: &str, body: &str, link: Option<&str>, picture: Option<&std::path::Path>) -> bool {
    if !allowed(&crate::config::load(), kind) {
        eprintln!("[notify] {kind:?} notice skipped (turned off in Settings)");
        return false;
    }
    send_pictured(summary, body, link, picture)
}

/// The desktop's notification service by name ("Plasma", …), asked once.
fn server_name(conn: &gio::DBusConnection) -> String {
    thread_local! {
        static NAME: std::cell::OnceCell<String> = const { std::cell::OnceCell::new() };
    }
    NAME.with(|n| {
        n.get_or_init(|| {
            conn.call_sync(Some(DEST), PATH, IFACE, "GetServerInformation", None, None, gio::DBusCallFlags::NONE, 1000, None::<&gio::Cancellable>)
                .ok()
                .and_then(|r| r.child_value(0).str().map(String::from))
                .unwrap_or_default()
        })
        .clone()
    })
}

/// The actions for this desktop's notification service. KDE Plasma treats
/// "default" as a click on the bubble only and draws no button for it
/// (2026-12-27: no "Open Market" button; notify-send's
/// own buttons showed), so there the same label also comes as an "open"
/// action, which Plasma draws as a button. DMS draws "default" as a button
/// already; a second one there only doubled it (2026-11-18).
pub fn actions_for_server(link: Option<&str>, server: &str) -> Vec<String> {
    let mut a = actions_for(link);
    if server == "Plasma" && a.len() == 2 {
        let label = a[1].clone();
        a.extend(["open".to_string(), label]);
    }
    a
}

/// A file as a link the notification service can open ("file:///…").
fn file_uri(path: &std::path::Path) -> Option<String> {
    path.exists().then(|| glib::filename_to_uri(path, None).ok().map(|u| u.to_string())).flatten()
}

/// The overlay's own icon (the cache copy written at start).
fn app_icon() -> String {
    crate::tray::icon_dir()
        .map(|d| d.join("hicolor/128x128/apps").join(format!("{}.png", crate::tray::APP_ICON)))
        .and_then(|p| file_uri(&p))
        .unwrap_or_default()
}

/// One sentence per line (2026-11-21): desktops cut a long
/// notification line off, so each sentence after the first starts a new
/// line. Only a full stop, "!" or "?" followed by a space counts, so
/// prices like "1.2 div" stay whole.
pub fn sentence_lines(body: &str) -> String {
    body.replace(". ", ".\n").replace("! ", "!\n").replace("? ", "?\n")
}

/// Show a desktop notification. With a link, clicking it (or its "Open on
/// Trade" button, where the desktop shows buttons) opens the link in the
/// browser. Returns false if no notification service answered.
pub fn send(summary: &str, body: &str, link: Option<&str>) -> bool {
    send_pictured(summary, body, link, None)
}

/// `send` with a picture (shown large where the desktop shows pictures).
/// Every notice carries the overlay's icon; Plasma and DMS showed none
/// before (2026-12-27).
pub fn send_pictured(summary: &str, body: &str, link: Option<&str>, picture: Option<&std::path::Path>) -> bool {
    let Some(conn) = connection() else { return false };
    let body = &sentence_lines(body);
    let mut hints: HashMap<String, glib::Variant> = HashMap::new();
    hints.insert("desktop-entry".into(), crate::tray::APP_ICON.to_variant());
    if let Some(uri) = picture.and_then(file_uri) {
        hints.insert("image-path".into(), uri.to_variant());
    }
    let params = (
        "Exiled Overlay",
        0u32,
        app_icon(),
        summary,
        body,
        actions_for_server(link, &server_name(&conn)),
        hints,
        -1i32,
    )
        .to_variant();
    let reply = conn.call_sync(
        Some(DEST),
        PATH,
        IFACE,
        "Notify",
        Some(&params),
        Some(glib::VariantTy::new("(u)").unwrap()),
        gio::DBusCallFlags::NONE,
        3000,
        None::<&gio::Cancellable>,
    );
    match reply.ok().and_then(|r| r.get::<(u32,)>()) {
        Some((id,)) => {
            if let Some(u) = link {
                STATE.with(|s| {
                    if let Some((_, m)) = s.borrow_mut().as_mut() {
                        m.insert(id, u.to_string());
                        // Ids only grow, so the smallest are the oldest.
                        while m.len() > KEEP_LINKS {
                            let oldest = *m.keys().min().unwrap();
                            m.remove(&oldest);
                        }
                    }
                });
            }
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_brings_a_click_and_a_button_both_opening_it() {
        let a = actions_for(Some("https://www.pathofexile.com/trade2/search"));
        // Pairs of (key, label): "default" = clicking the bubble itself.
        assert_eq!(a, ["default", "Open on Trade"]);
        assert_eq!(actions_for(Some("overlay:keybinds")), ["default", "Open Key binds"]);
        // A Market alert: "Open Market" (it once said "Open Key binds").
        assert_eq!(actions_for(Some(&market_link("Divine Orb"))), ["default", "Open Market"]);
        assert_eq!(actions_for(Some("overlay:market")), ["default", "Open Market"]);
        assert_eq!(market_item(&market_link("Orb of Annulment")), Some("Orb of Annulment"));
        assert_eq!(market_item("overlay:market"), None);
        assert_eq!(market_item("overlay:keybinds"), None);
        assert!(actions_for(None).is_empty());
    }

    #[test]
    fn plasma_gets_a_button_dms_keeps_one() {
        let link = market_link("Divine Orb");
        assert_eq!(actions_for_server(Some(&link), "Plasma"), ["default", "Open Market", "open", "Open Market"]);
        assert_eq!(actions_for_server(Some(&link), "DankMaterialShell"), ["default", "Open Market"]);
        assert!(actions_for_server(None, "Plasma").is_empty(), "no link, no buttons");
    }
}

#[cfg(test)]
mod kind_tests {
    use super::{allowed, Kind};
    use crate::config::Config;

    // 2026-11-21: key bind and trade account notices on by
    // default, Market alerts off; the main switch silences everything.
    #[test]
    fn defaults_and_main_switch() {
        let mut c = Config::default();
        assert!(allowed(&c, Kind::KeyBinds));
        assert!(allowed(&c, Kind::TradeAccount));
        assert!(!allowed(&c, Kind::MarketAlerts));
        c.notify_market_alerts = true;
        assert!(allowed(&c, Kind::MarketAlerts));
        c.notify_all = false;
        assert!(!allowed(&c, Kind::KeyBinds));
        assert!(!allowed(&c, Kind::TradeAccount));
        assert!(!allowed(&c, Kind::MarketAlerts));
    }
}

#[cfg(test)]
mod sentence_tests {
    #[test]
    fn each_sentence_on_its_own_line_prices_stay_whole() {
        assert_eq!(
            super::sentence_lines("Now 1.2 div on poe.ninja. Starred in your Market. Click to open it."),
            "Now 1.2 div on poe.ninja.\nStarred in your Market.\nClick to open it."
        );
    }
}
