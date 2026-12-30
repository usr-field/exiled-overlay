// Started notice: a small window at the top of the
// screen, for about three seconds, saying the overlay is running.
//
// Why a window and not a desktop notification: a fullscreen game silences
// notifications on its screen (and Do Not Disturb silences them
// everywhere), and the overlay is launched with the game already up. The
// overlay would otherwise launch silently, so a user can't tell the click
// worked and launches it again.
//
// It shows on the monitor the panel would use (Auto: the focused one),
// never takes the keyboard, and a click closes it early. Not shown when
// the first install guide opens instead (that window says it all), or when
// Settings → Startup → "Show a notice at start" is off.

use gtk4::prelude::*;
use gtk4::{glib, Label};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::time::Duration;

/// How long the notice stays before fading.
const STAY: Duration = Duration::from_millis(3000);
/// The fade at the end: steps × step time.
const FADE_STEPS: u32 = 10;
const FADE_STEP: Duration = Duration::from_millis(30);
/// Gap between the notice and the top of the screen (logical pixels).
const TOP_GAP: i32 = 48;

/// The notice's two lines: a headline and the key that prices an item.
pub fn text(price_key: &str) -> (String, String) {
    (
        "Exiled Overlay is running".to_string(),
        format!("Press {price_key} on an item to price it."),
    )
}

/// Show the notice now (GTK main thread).
pub fn show(cfg: &crate::config::Config, price_key: &str) {
    let (head, sub) = text(price_key);
    let win = gtk4::Window::new();
    win.set_title(Some("Exiled Overlay is running"));
    win.set_decorated(false);
    win.set_resizable(false);
    win.init_layer_shell();
    win.set_layer(Layer::Overlay);
    win.set_namespace(Some(crate::panel::layer_namespace()));
    win.set_exclusive_zone(-1);
    // Never takes the keyboard: the game keeps it.
    win.set_keyboard_mode(KeyboardMode::None);
    // Top edge only: centred across the top of the screen.
    win.set_anchor(Edge::Top, true);
    win.set_margin(Edge::Top, TOP_GAP);
    if let Some(mon) = crate::monitorsel::resolve(&cfg.monitor) {
        win.set_monitor(Some(&mon));
    }

    // The same look as the panel (the theme styles #price-panel).
    let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
    frame.set_widget_name("price-panel");
    let pad = 14;
    let h = Label::new(Some(&head));
    h.set_widget_name("app-name");
    h.set_margin_top(pad - 4);
    h.set_margin_start(pad + 8);
    h.set_margin_end(pad + 8);
    let s = Label::new(Some(&sub));
    s.add_css_class("dim");
    s.set_margin_bottom(pad - 2);
    s.set_margin_start(pad + 8);
    s.set_margin_end(pad + 8);
    frame.append(&h);
    frame.append(&s);
    frame.set_tooltip_text(Some("Click to close"));
    win.set_child(Some(&frame));

    // A click closes it early.
    let click = gtk4::GestureClick::new();
    let w = win.clone();
    click.connect_released(move |_, _, _, _| w.close());
    frame.add_controller(click);

    win.present();
    eprintln!("[started-notice] shown");

    // Stay, then fade out and close (if not already closed by a click).
    let w = win.clone();
    glib::timeout_add_local_once(STAY, move || {
        let step = std::cell::Cell::new(0u32);
        glib::timeout_add_local(FADE_STEP, move || {
            if !w.is_visible() {
                return glib::ControlFlow::Break;
            }
            let n = step.get() + 1;
            step.set(n);
            if n >= FADE_STEPS {
                w.close();
                return glib::ControlFlow::Break;
            }
            w.set_opacity(1.0 - n as f64 / FADE_STEPS as f64);
            glib::ControlFlow::Continue
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_names_the_app_and_the_users_own_price_key() {
        let (head, sub) = text("Ctrl+Alt+D");
        assert_eq!(head, "Exiled Overlay is running");
        assert_eq!(sub, "Press Ctrl+Alt+D on an item to price it.");
        // A rebound key shows as the user set it.
        assert_eq!(text("Ctrl+Alt+P").1, "Press Ctrl+Alt+P on an item to price it.");
    }

    #[test]
    fn notice_is_on_unless_switched_off() {
        assert!(crate::config::Config::default().show_started_notice);
        // An older config.toml without the line keeps it on.
        let c: crate::config::Config = toml::from_str(crate::config::DEFAULT_TOML).unwrap();
        assert!(c.show_started_notice);
    }
}
