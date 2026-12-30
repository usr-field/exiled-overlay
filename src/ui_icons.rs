//! The overlay's own small icon set: the cog, folders, arrows, the bin,
//! the refresh and close buttons, and the little pictures GTK's own boxes
//! draw (dropdown arrow and tick, number-box + and −, the search box's
//! magnifier and clear button). They ship inside the program, so they look
//! the same on every desktop.
//!
//! Before this, each icon was asked for by name from the desktop's icon
//! theme. On a desktop without the theme the overlay was drawn with (a KDE
//! Plasma test, 2026-12-27) some came out broken or odd. Now the overlay
//! uses its own icon theme, holding only these files, for its own windows;
//! the desktop's theme is never touched and other programs never see it.
//!
//! The pictures are copies of what the overlay showed on Niri with the
//! Adwaita icons (and GTK's own built-in ones where Adwaita has none);
//! their origins and licences are in `assets/icons/ui/README.md`.

use std::path::Path;

/// The name of the overlay's own icon theme. Unique, so no desktop theme
/// can stand in for it.
pub const THEME: &str = "exiled-overlay-ui";

/// Each bundled picture, by the name the overlay (or GTK) asks for.
pub const FILES: &[(&str, &[u8])] = &[
    // Asked for by the overlay itself.
    ("emblem-system-symbolic", include_bytes!("../assets/icons/ui/emblem-system-symbolic.svg")),
    ("folder-open-symbolic", include_bytes!("../assets/icons/ui/folder-open-symbolic.svg")),
    ("folder-symbolic", include_bytes!("../assets/icons/ui/folder-symbolic.svg")),
    ("image-missing-symbolic", include_bytes!("../assets/icons/ui/image-missing-symbolic.svg")),
    ("pan-down-symbolic", include_bytes!("../assets/icons/ui/pan-down-symbolic.svg")),
    ("pan-up-symbolic", include_bytes!("../assets/icons/ui/pan-up-symbolic.svg")),
    ("sidebar-show-right-symbolic", include_bytes!("../assets/icons/ui/sidebar-show-right-symbolic.svg")),
    ("user-trash-symbolic", include_bytes!("../assets/icons/ui/user-trash-symbolic.svg")),
    ("view-refresh-symbolic", include_bytes!("../assets/icons/ui/view-refresh-symbolic.svg")),
    ("window-close-symbolic", include_bytes!("../assets/icons/ui/window-close-symbolic.svg")),
    // Asked for by GTK's own boxes (found by logging every lookup, 2026-12-27):
    // password box (caps lock), search box, dropdown list tick, number box,
    // switch (hidden by our sheet, shipped so nothing falls through).
    ("caps-lock-symbolic", include_bytes!("../assets/icons/ui/caps-lock-symbolic.svg")),
    ("edit-clear-symbolic", include_bytes!("../assets/icons/ui/edit-clear-symbolic.svg")),
    ("system-search-symbolic", include_bytes!("../assets/icons/ui/system-search-symbolic.svg")),
    ("object-select-symbolic", include_bytes!("../assets/icons/ui/object-select-symbolic.svg")),
    ("value-increase-symbolic", include_bytes!("../assets/icons/ui/value-increase-symbolic.svg")),
    ("value-decrease-symbolic", include_bytes!("../assets/icons/ui/value-decrease-symbolic.svg")),
    ("switch-on-symbolic", include_bytes!("../assets/icons/ui/switch-on-symbolic.svg")),
    ("switch-off-symbolic", include_bytes!("../assets/icons/ui/switch-off-symbolic.svg")),
    // The filter tick on dark themes (see `TICK_CSS`).
    ("check-symbolic", include_bytes!("../assets/icons/ui/check-symbolic.svg")),
];

/// The theme's index file: one folder of drawings that scale to any size.
/// Anything not in it (the app's own icon) is looked up in "hicolor",
/// which is where the overlay puts that.
const INDEX: &str = "[Icon Theme]
Name=Exiled Overlay UI
Comment=The overlay's own icons
Inherits=hicolor
Directories=scalable/ui

[scalable/ui]
Size=16
MinSize=8
MaxSize=512
Type=Scalable
Context=Actions
";

/// The filter tick on dark themes. Its picture used to come from the
/// desktop's GTK style; this pins the one Niri showed (adw-gtk3's). Light
/// themes already use GTK's own built-in style, the same on every desktop.
pub const TICK_CSS: &str = r#"checkbutton > check:checked { -gtk-icon-source: -gtk-icontheme("check-symbolic"); }"#;

/// Write the theme folder (only files missing or changed) under `dir`.
pub fn write_theme(dir: &Path) -> std::io::Result<()> {
    let root = dir.join(THEME);
    let icons = root.join("scalable").join("ui");
    std::fs::create_dir_all(&icons)?;
    let put = |path: std::path::PathBuf, bytes: &[u8]| -> std::io::Result<()> {
        if std::fs::read(&path).map(|b| b == bytes).unwrap_or(false) {
            return Ok(());
        }
        std::fs::write(&path, bytes)
    };
    put(root.join("index.theme"), INDEX.as_bytes())?;
    for (name, bytes) in FILES {
        put(icons.join(format!("{name}.svg")), bytes)?;
    }
    Ok(())
}

/// Startup, before any window: put the icons in place and tell GTK to use
/// the overlay's own theme for this program's windows.
pub fn install() {
    let Some(dir) = crate::tray::icon_dir() else { return };
    if let Err(e) = write_theme(&dir) {
        eprintln!("[icons] couldn't write the overlay's icons: {e}");
        return;
    }
    let Some(display) = gtk4::gdk::Display::default() else { return };
    gtk4::IconTheme::for_display(&display).add_search_path(&dir);
    // This program's own GTK setting, never the desktop's. A value the
    // program sets outranks the desktop's, so it stays put if the desktop
    // changes its icon theme while the overlay runs.
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_icon_theme_name(Some(THEME));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_icon_is_a_drawing_and_every_name_is_unique() {
        let mut seen = std::collections::HashSet::new();
        for (name, bytes) in FILES {
            assert!(seen.insert(*name), "{name} listed twice");
            assert!(name.ends_with("-symbolic"), "{name}: symbolic, so it takes the theme's colour");
            let text = std::str::from_utf8(bytes).expect("svg is text");
            assert!(text.contains("<svg"), "{name} is not an svg");
        }
    }

    /// Every icon name the source asks for in quotes must be bundled, so a
    /// new button can't quietly fall back to the desktop's theme.
    #[test]
    fn every_icon_name_in_the_source_is_bundled() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let app_icon = crate::tray::ICON;
        let mut missing = vec![];
        for entry in std::fs::read_dir(&src).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            for piece in text.split('"').skip(1).step_by(2) {
                let is_name = piece.ends_with("-symbolic")
                    && !piece.starts_with('-')
                    && piece.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
                if is_name && piece != app_icon && !FILES.iter().any(|(n, _)| *n == piece) {
                    missing.push(piece.to_string());
                }
            }
        }
        assert!(missing.is_empty(), "icons asked for but not bundled: {missing:?}");
    }

    #[test]
    fn the_theme_folder_is_written_and_left_alone_when_unchanged() {
        let dir = std::env::temp_dir().join(format!("ui-icons-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_theme(&dir).unwrap();
        let index = std::fs::read_to_string(dir.join(THEME).join("index.theme")).unwrap();
        assert!(index.contains("Inherits=hicolor") && index.contains("Directories=scalable/ui"));
        let pan = dir.join(THEME).join("scalable/ui/pan-down-symbolic.svg");
        assert!(pan.is_file());
        let before = std::fs::metadata(&pan).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_theme(&dir).unwrap();
        assert_eq!(std::fs::metadata(&pan).unwrap().modified().unwrap(), before, "unchanged file not rewritten");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
