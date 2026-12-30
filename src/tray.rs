// Tray icon (brief item 6, 2026-11-18): off by default, switched on
// in Settings → Startup. Right-click menu: Open / Settings / Quit; a plain
// click opens the panel. A tray face is NOT autostart: the overlay still
// never launches itself.
//
// How: the StatusNotifierItem tray standard (what DMS, KDE and Waybar host)
// over D-Bus, through GTK's own gio, so nothing new is added to the program.
// Probe on a test machine (2026-11-18): org.kde.StatusNotifierWatcher
// is owned by DMS's quickshell, a host is registered, and Steam and other apps
// already show there.
//
// Two D-Bus objects: the item (/StatusNotifierItem: name, icon, clicks) and
// its menu (/MenuBar, the com.canonical.dbusmenu layout the tray draws).
// Everything runs on the GTK main thread; clicks are passed to the main
// loop as TrayAction messages.

use gtk4::gio;
use gtk4::glib::{self, prelude::ToVariant, Variant};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::Sender;

/// What a tray click asks the main loop to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrayAction {
    Open,
    Settings,
    Quit,
}

/// Our own icon (2026-11-22): a magnifier with a
/// rising price line ending in a coin. The tray shows the one-colour
/// version; `APP_ICON` (app launchers) is the same light grey. Drawn for this project
/// (assets/icons), no game art.
pub const ICON: &str = "exiled-overlay-symbolic";
pub const APP_ICON: &str = "exiled-overlay";

/// The icon files, carried inside the program and put in the overlay's
/// cache folder at start (about 50 KB), laid out as an icon theme.
const ICON_FILES: &[(&str, &[u8])] = &[
    ("128x128/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/128x128/apps/exiled-overlay.png")),
    ("16x16/apps/exiled-overlay-symbolic.png", include_bytes!("../assets/icons/hicolor/16x16/apps/exiled-overlay-symbolic.png")),
    ("16x16/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/16x16/apps/exiled-overlay.png")),
    ("22x22/apps/exiled-overlay-symbolic.png", include_bytes!("../assets/icons/hicolor/22x22/apps/exiled-overlay-symbolic.png")),
    ("22x22/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/22x22/apps/exiled-overlay.png")),
    ("24x24/apps/exiled-overlay-symbolic.png", include_bytes!("../assets/icons/hicolor/24x24/apps/exiled-overlay-symbolic.png")),
    ("24x24/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/24x24/apps/exiled-overlay.png")),
    ("256x256/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/256x256/apps/exiled-overlay.png")),
    ("32x32/apps/exiled-overlay-symbolic.png", include_bytes!("../assets/icons/hicolor/32x32/apps/exiled-overlay-symbolic.png")),
    ("32x32/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/32x32/apps/exiled-overlay.png")),
    ("48x48/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/48x48/apps/exiled-overlay.png")),
    ("48x48/apps/exiled-overlay-symbolic.png", include_bytes!("../assets/icons/hicolor/48x48/apps/exiled-overlay-symbolic.png")),
    ("64x64/apps/exiled-overlay.png", include_bytes!("../assets/icons/hicolor/64x64/apps/exiled-overlay.png")),
    ("scalable/apps/exiled-overlay-symbolic.svg", include_bytes!("../assets/icons/hicolor/scalable/apps/exiled-overlay-symbolic.svg")),
    ("scalable/apps/exiled-overlay.svg", include_bytes!("../assets/icons/hicolor/scalable/apps/exiled-overlay.svg")),
];

/// Where the icon files go: ~/.cache/exiled-overlay/app-icon (an icon
/// theme folder holding "hicolor/…").
pub fn icon_dir() -> Option<std::path::PathBuf> {
    // Its own folder: "icons" already holds the item pictures.
    Some(dirs::cache_dir()?.join("exiled-overlay").join("app-icon"))
}

/// The tray icon as pixels (ARGB, one entry per size), sent to the tray
/// directly. one tray showed "?" when given only the icon's
/// name and folder (2026-11-22): not every tray looks in an app's own
/// folder, but every tray draws pixels.
pub fn icon_pixmaps() -> Vec<(i32, i32, Vec<u8>)> {
    let mut out = Vec::new();
    for n in [16, 22, 24, 32, 48] {
        let rel = format!("{n}x{n}/apps/{ICON}.png");
        let Some((_, png)) = ICON_FILES.iter().find(|(r, _)| *r == rel) else { continue };
        let Ok(tex) = gtk4::gdk::Texture::from_bytes(&glib::Bytes::from_static(png)) else { continue };
        let mut dl = gtk4::gdk::TextureDownloader::new(&tex);
        // A, R, G, B bytes in that order: the tray's own pixel format.
        dl.set_format(gtk4::gdk::MemoryFormat::A8r8g8b8);
        let (bytes, stride) = dl.download_bytes();
        let row = n as usize * 4;
        let mut px = Vec::with_capacity(row * n as usize);
        for y in 0..n as usize {
            px.extend_from_slice(&bytes[y * stride..y * stride + row]);
        }
        out.push((n, n, px));
    }
    out
}

/// Put the icon files in place (only those missing or changed), and let
/// the overlay's own windows find them (the guide's tray card).
pub fn install_icons() {
    let Some(dir) = icon_dir() else { return };
    for (rel, bytes) in ICON_FILES {
        let path = dir.join("hicolor").join(rel);
        if std::fs::read(&path).map(|b| b == *bytes).unwrap_or(false) {
            continue;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&path, bytes) {
            eprintln!("[tray] couldn't write icon {}: {e}", path.display());
        }
    }
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::IconTheme::for_display(&display).add_search_path(&dir);
    }
}
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";

const ITEM_XML: &str = r#"<node><interface name="org.kde.StatusNotifierItem">
<property name="Category" type="s" access="read"/>
<property name="Id" type="s" access="read"/>
<property name="Title" type="s" access="read"/>
<property name="Status" type="s" access="read"/>
<property name="IconName" type="s" access="read"/>
<property name="IconThemePath" type="s" access="read"/>
<property name="IconPixmap" type="a(iiay)" access="read"/>
<property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
<property name="ItemIsMenu" type="b" access="read"/>
<property name="Menu" type="o" access="read"/>
<method name="Activate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="SecondaryActivate"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="ContextMenu"><arg name="x" type="i" direction="in"/><arg name="y" type="i" direction="in"/></method>
<method name="Scroll"><arg name="delta" type="i" direction="in"/><arg name="orientation" type="s" direction="in"/></method>
</interface></node>"#;

const MENU_XML: &str = r#"<node><interface name="com.canonical.dbusmenu">
<property name="Version" type="u" access="read"/>
<property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/>
<property name="IconThemePath" type="as" access="read"/>
<method name="GetLayout"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/><arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg type="ai" direction="in"/><arg type="as" direction="in"/><arg type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<method name="Event"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/><arg type="u" direction="in"/></method>
<method name="EventGroup"><arg type="a(isvu)" direction="in"/><arg type="ai" direction="out"/></method>
<method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg type="ai" direction="in"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/></method>
<signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
</interface></node>"#;

/// The menu: (id, label); label None = a separator line.
pub const MENU: [(i32, Option<&str>); 4] = [(1, Some("Open")), (2, Some("Settings")), (3, None), (4, Some("Quit"))];

/// What a menu entry id does.
pub fn action_for(id: i32) -> Option<TrayAction> {
    match id {
        1 => Some(TrayAction::Open),
        2 => Some(TrayAction::Settings),
        4 => Some(TrayAction::Quit),
        _ => None,
    }
}

fn props(label: Option<&str>) -> HashMap<String, Variant> {
    let mut p = HashMap::new();
    match label {
        Some(l) => {
            p.insert("label".to_string(), l.to_variant());
        }
        None => {
            p.insert("type".to_string(), "separator".to_variant());
        }
    }
    p
}

/// The whole menu as dbusmenu's (ia{sv}av) tree: a root (id 0) holding the
/// entries.
pub fn layout() -> Variant {
    let children: Vec<Variant> = MENU
        .iter()
        // Each entry goes straight into the list: a Vec<Variant> becomes
        // "av" by boxing every element itself. Boxing it here as well put
        // a box in a box, and the tray drew empty nested entries (first test, 2026-11-18).
        .map(|(id, label)| (*id, props(*label), Vec::<Variant>::new()).to_variant())
        .collect();
    let mut root = HashMap::new();
    root.insert("children-display".to_string(), "submenu".to_variant());
    (0i32, root, children).to_variant()
}

struct Running {
    conn: gio::DBusConnection,
    item: gio::RegistrationId,
    menu: gio::RegistrationId,
    name: gio::OwnerId,
}

thread_local! {
    static SENDER: RefCell<Option<Sender<TrayAction>>> = const { RefCell::new(None) };
    static RUNNING: RefCell<Option<Running>> = const { RefCell::new(None) };
}

/// Startup: where tray clicks go, then show the icon if the setting is on.
pub fn init(tx: Sender<TrayAction>, enabled: bool) {
    SENDER.with(|s| *s.borrow_mut() = Some(tx));
    install_icons();
    set_enabled(enabled);
}

fn send(a: TrayAction) {
    SENDER.with(|s| {
        if let Some(tx) = s.borrow().as_ref() {
            let _ = tx.send(a);
        }
    });
}

/// Show or remove the tray icon (Settings → Startup → Show tray icon).
pub fn set_enabled(on: bool) {
    let running = RUNNING.with(|r| r.borrow().is_some());
    if on && !running {
        match start() {
            Ok(r) => RUNNING.with(|cell| *cell.borrow_mut() = Some(r)),
            Err(e) => eprintln!("[tray] not shown: {e}"),
        }
    } else if !on && running {
        if let Some(r) = RUNNING.with(|cell| cell.borrow_mut().take()) {
            gio::bus_unown_name(r.name);
            let _ = r.conn.unregister_object(r.item);
            let _ = r.conn.unregister_object(r.menu);
        }
    }
}

fn start() -> Result<Running, String> {
    let conn = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).map_err(|e| e.to_string())?;
    let item_info = gio::DBusNodeInfo::for_xml(ITEM_XML).map_err(|e| e.to_string())?;
    let menu_info = gio::DBusNodeInfo::for_xml(MENU_XML).map_err(|e| e.to_string())?;

    let item = conn
        .register_object(ITEM_PATH, &item_info.lookup_interface("org.kde.StatusNotifierItem").unwrap())
        .method_call(|_c, _sender, _path, _iface, method, _params, inv| {
            // A plain click opens the panel; the menu covers the rest.
            if method == "Activate" {
                send(TrayAction::Open);
            }
            inv.return_value(None);
        })
        .property(|_c, _sender, _path, _iface, prop| match prop {
            "Category" => "ApplicationStatus".to_variant(),
            "Id" => "exiled-overlay".to_variant(),
            "Title" => "Exiled Overlay".to_variant(),
            "Status" => "Active".to_variant(),
            // No name: a tray that can't find the name shows "?" rather
            // than falling back to the pixels, so only the pixels are sent.
            "IconName" => "".to_variant(),
            "IconPixmap" => icon_pixmaps().to_variant(),
            // Where the tray finds our icon (it isn't in the desktop's theme).
            "IconThemePath" => icon_dir().map(|d| d.display().to_string()).unwrap_or_default().to_variant(),
            "ToolTip" => ("", Vec::<(i32, i32, Vec<u8>)>::new(), "Exiled Overlay", "Price checks: Ctrl+Alt+D").to_variant(),
            "ItemIsMenu" => false.to_variant(),
            "Menu" => glib::variant::ObjectPath::try_from(MENU_PATH.to_string()).unwrap().to_variant(),
            _ => "".to_variant(),
        })
        .build()
        .map_err(|e| e.to_string())?;

    let menu = conn
        .register_object(MENU_PATH, &menu_info.lookup_interface("com.canonical.dbusmenu").unwrap())
        .method_call(|_c, _sender, _path, _iface, method, params, inv| match method {
            "GetLayout" => {
                let reply = Variant::tuple_from_iter([1u32.to_variant(), layout()]);
                inv.return_value(Some(&reply));
            }
            "GetGroupProperties" => {
                let entries: Vec<(i32, HashMap<String, Variant>)> =
                    MENU.iter().map(|(id, label)| (*id, props(*label))).collect();
                inv.return_value(Some(&(entries,).to_variant()));
            }
            "GetProperty" => inv.return_value(Some(&("".to_variant(),).to_variant())),
            "Event" => {
                if let Some((id, event, _data, _time)) = params.get::<(i32, String, Variant, u32)>() {
                    if event == "clicked" {
                        if let Some(a) = action_for(id) {
                            send(a);
                        }
                    }
                }
                inv.return_value(None);
            }
            "EventGroup" => inv.return_value(Some(&(Vec::<i32>::new(),).to_variant())),
            "AboutToShow" => inv.return_value(Some(&(false,).to_variant())),
            "AboutToShowGroup" => inv.return_value(Some(&(Vec::<i32>::new(), Vec::<i32>::new()).to_variant())),
            _ => inv.return_value(None),
        })
        .property(|_c, _sender, _path, _iface, prop| match prop {
            "Version" => 3u32.to_variant(),
            "TextDirection" => "ltr".to_variant(),
            "Status" => "normal".to_variant(),
            "IconThemePath" => Vec::<String>::new().to_variant(),
            _ => "".to_variant(),
        })
        .build()
        .map_err(|e| e.to_string())?;

    // A well-known name, then tell the tray host about it.
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    let register_name = name.clone();
    let owner = gio::bus_own_name_on_connection(
        &conn,
        &name,
        gio::BusNameOwnerFlags::NONE,
        move |c, _| {
            let r = c.call_sync(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                "org.kde.StatusNotifierWatcher",
                "RegisterStatusNotifierItem",
                Some(&(register_name.as_str(),).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                3000,
                None::<&gio::Cancellable>,
            );
            if let Err(e) = r {
                eprintln!("[tray] no tray host answered: {e}");
            }
        },
        |_, _| {},
    );
    Ok(Running { conn, item, menu, name: owner })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_icon_is_carried_in_every_form_the_tray_asks_for() {
        let has = |rel: &str| ICON_FILES.iter().any(|(r, b)| *r == rel && !b.is_empty());
        assert!(has(&format!("scalable/apps/{ICON}.svg")), "the tray's one-colour icon");
        assert!(has(&format!("scalable/apps/{APP_ICON}.svg")), "the full-colour icon");
        for n in [16, 22, 24, 32] {
            assert!(has(&format!("{n}x{n}/apps/{ICON}.png")), "one-colour {n}px");
            assert!(has(&format!("{n}x{n}/apps/{APP_ICON}.png")), "colour {n}px");
        }
        let total: usize = ICON_FILES.iter().map(|(_, b)| b.len()).sum();
        assert!(total < 100_000, "small: {total} bytes");
    }

    #[test]
    fn the_tray_gets_our_icon_as_pixels_at_every_size() {
        let maps = icon_pixmaps();
        let sizes: Vec<i32> = maps.iter().map(|m| m.0).collect();
        assert_eq!(sizes, [16, 22, 24, 32, 48]);
        for (w, h, px) in &maps {
            assert_eq!(px.len(), (*w * *h * 4) as usize, "{w}px: four bytes a pixel");
            assert!(px.chunks(4).any(|p| p[0] > 200), "{w}px: something is drawn");
            assert!(px.chunks(4).any(|p| p[0] == 0), "{w}px: the background is clear");
        }
    }

    #[test]
    fn menu_is_open_settings_line_quit() {
        let labels: Vec<Option<&str>> = MENU.iter().map(|m| m.1).collect();
        assert_eq!(labels, [Some("Open"), Some("Settings"), None, Some("Quit")]);
        assert_eq!(action_for(1), Some(TrayAction::Open));
        assert_eq!(action_for(2), Some(TrayAction::Settings));
        assert_eq!(action_for(3), None, "the separator does nothing");
        assert_eq!(action_for(4), Some(TrayAction::Quit));
        // The tree is dbusmenu's exact shape.
        let l = layout();
        assert_eq!(l.type_().as_str(), "(ia{sv}av)");
        // Each child is ONE box holding an entry: v -> (ia{sv}av) with
        // its label inside (not a box holding another box).
        let children = l.child_value(2);
        assert_eq!(children.n_children(), 4);
        let first = children.child_value(0).as_variant().unwrap();
        assert_eq!(first.type_().as_str(), "(ia{sv}av)");
        let (id, p, _kids) = first.get::<(i32, HashMap<String, Variant>, Vec<Variant>)>().unwrap();
        assert_eq!(id, 1);
        assert_eq!(p["label"].get::<String>().as_deref(), Some("Open"));
    }
}
