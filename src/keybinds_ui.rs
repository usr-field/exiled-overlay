// Settings → Key binds: record a new key, apply it, confirm it.
// The logic (reading the config, clashes, writing, undo) is keybinds.rs;
//
// The flow the user sees:
//   Change → press Ctrl+Alt+(a key) → Update → (first time only: one line
//   is added to the Niri config, after asking) → the new key is live.
//   Price-check key: close the panel, reopen it with the new key, press Keep.
//   Close key: press the new key; the panel closing confirms it.
//   Not confirmed within 20 seconds: everything changes back by itself.
//
// Everything here runs on the GTK main thread. The page is rebuilt each
// time Settings opens (and after every step), from the files on disk.

use crate::keybinds::{self, Chord, Kind, Paths, Plan};
use gtk4::prelude::*;
use gtk4::{gdk, glib, Button, Label};
use std::cell::RefCell;

/// What the main loop is asked to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Req {
    /// Show the panel with Settings → Key binds open.
    OpenKeybinds,
    /// Hide the panel (the new close key was pressed).
    Hide,
    /// First install's key test: the price key worked; show the panel
    /// saying so (it opens, as it will in the game).
    SetupOpened,
}

enum Rec {
    Idle,
    /// Waiting for a key press for this key.
    Listening(Kind),
    /// A key was pressed (its xkb name); Update applies it.
    Got(Kind, String),
    /// First time: asking before the one line is added.
    Ask(Plan),
}

struct St {
    rec: Rec,
    /// The last message: (text, is it a problem?).
    msg: Option<(String, bool)>,
    page: Option<glib::WeakRef<gtk4::Box>>,
    countdown: Option<glib::WeakRef<Label>>,
    /// A price-check press during the test that wasn't the new key.
    wrong_key: bool,
    reqs: Vec<Req>,
}

thread_local! {
    static ST: RefCell<St> = const {
        RefCell::new(St { rec: Rec::Idle, msg: None, page: None, countdown: None, wrong_key: false, reqs: Vec::new() })
    };
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

fn say(text: impl Into<String>, problem: bool) {
    with(|s| s.msg = Some((text.into(), problem)));
}

/// Requests for the main loop (polled every tick).
pub fn take_requests() -> Vec<Req> {
    with(|s| std::mem::take(&mut s.reqs))
}

fn request(r: Req) {
    with(|s| s.reqs.push(r));
}

/// The Key binds page (a fresh one each time Settings is filled).
pub fn page() -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    with(|s| s.page = Some(b.downgrade()));
    // Leaving the page (another section, Settings closed, panel hidden)
    // stops a recording, so the overlay's keys work normally again.
    b.connect_unmap(|_| {
        with(|s| {
            if matches!(s.rec, Rec::Listening(_) | Rec::Got(..)) {
                s.rec = Rec::Idle;
            }
        });
        keybinds::RECORDING.store(false, std::sync::atomic::Ordering::Relaxed);
    });
    render();
    b
}

fn card() -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    row.add_css_class("setting-card");
    row
}

fn text(t: &str, class: Option<&str>) -> Label {
    let l = Label::new(Some(t));
    l.set_xalign(0.0);
    l.set_wrap(true);
    if let Some(c) = class {
        l.add_css_class(c);
    }
    l
}

fn problem(t: &str) -> Label {
    let l = Label::new(None);
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_markup(&format!("<span foreground=\"{fg}\">{}</span>", glib::markup_escape_text(t), fg = crate::theme::hex("danger-soft")));
    l.add_css_class("kb-body");
    l
}

fn button_row(buttons: &[&Button]) -> gtk4::Box {
    let r = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    r.set_halign(gtk4::Align::End);
    for b in buttons {
        r.append(*b);
    }
    r
}

fn home_short(paths: &Paths, p: &std::path::Path) -> String {
    match p.strip_prefix(&paths.home) {
        Ok(r) => format!("~/{}", r.display()),
        Err(_) => p.display().to_string(),
    }
}

fn mmss(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn countdown_text(p: &keybinds::Pending) -> String {
    mmss(keybinds::seconds_left(p))
}

/// Draw the page again from the current state.
fn render() {
    let listening = with(|s| matches!(s.rec, Rec::Listening(_) | Rec::Got(..)));
    keybinds::RECORDING.store(listening, std::sync::atomic::Ordering::Relaxed);
    let Some(page) = with(|s| s.page.as_ref().and_then(|w| w.upgrade())) else { return };
    while let Some(c) = page.first_child() {
        page.remove(&c);
    }
    let paths = Paths::detect();
    let scan = keybinds::scan(&paths);
    let pending = keybinds::pending();
    let keys = scan.as_ref().map(|s| keybinds::current_keys(&paths, s)).unwrap_or(keybinds::Keys {
        price: Chord::ctrl_alt(keybinds::DEFAULT_PRICE),
        close: Chord::ctrl_alt(keybinds::DEFAULT_CLOSE),
    });

    // A change waiting for its confirm test.
    if let Some(p) = &pending {
        let c = card();
        c.add_css_class("kb-waiting");
        let new = Chord::parse(&p.new_key).display();
        let wrong = with(|s| s.wrong_key);
        let keep = Button::with_label("Keep");
        let undo = Button::with_label("Undo now");
        undo.connect_clicked(|_| {
            keybinds::revert(&Paths::detect());
            say("Changed back. Your keys are as they were.", false);
            render();
        });
        match p.kind {
            // Both keys at once (KDE's "Set up keys" below, like the guide).
            _ if p.both => {
                c.append(&text("Test your keys now", Some("kb-headline")));
                let mark = |done: bool| if done { "✓" } else { "…" };
                c.append(&text(&format!("{} {} opens the panel", mark(p.tested), keys.price.display()), Some("kb-body")));
                c.append(&text(&format!("{} {} closes it", mark(p.close_tested), keys.close.display()), Some("kb-body")));
            }
            Kind::Price if p.tested => {
                c.append(&text(&format!("{new} works. Press Keep to save it."), Some("kb-headline")));
                keep.add_css_class("suggested-action");
                keep.connect_clicked(move |_| {
                    let paths = Paths::detect();
                    match keybinds::keep(&paths) {
                        Ok(()) => say(format!("Saved. {new} now opens the overlay."), false),
                        Err(e) => say(format!("Couldn't save: {e}"), true),
                    }
                    render();
                });
            }
            Kind::Price => {
                c.append(&text(&format!("New price-check key: {new}"), Some("kb-headline")));
                c.append(&text(
                    &format!("Now close the overlay (✕ or {}) and reopen it with {new}. That confirms the new key works.", keys.close.display()),
                    Some("kb-body"),
                ));
                if wrong {
                    c.append(&problem(&format!("That was a different key. Reopen the overlay with {new}.")));
                }
            }
            Kind::Close => {
                c.append(&text(&format!("Press your new close key now: {new}"), Some("kb-headline")));
                c.append(&text("The panel closing confirms it works.", Some("kb-body")));
            }
        }
        // The countdown: big, in gold, with what it means beside it.
        let timer_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let cd = Label::new(Some(&countdown_text(p)));
        cd.add_css_class("kb-timer");
        let caption = text("until it changes back, unless confirmed", Some("kb-timer-caption"));
        caption.set_valign(gtk4::Align::Center);
        timer_row.append(&cd);
        timer_row.append(&caption);
        with(|s| s.countdown = Some(cd.downgrade()));
        c.append(&timer_row);
        if p.kind == Kind::Price && p.tested && !p.both {
            c.append(&button_row(&[&undo, &keep]));
        } else {
            c.append(&button_row(&[&undo]));
        }
        page.append(&c);
    }

    // Couldn't read the config: say so; no changes until it reads cleanly.
    if let Err(e) = &scan {
        let c = card();
        c.append(&problem(&if keybinds::on_kde() {
            format!("Couldn't read your keys from KDE ({e}). Key changes are off until KDE answers.")
        } else {
            format!("Couldn't fully read your Niri config ({e}). Key changes are off until it reads cleanly.")
        }));
        page.append(&c);
    }

    // KDE Plasma with no keys yet: set both up at once, with the same
    // 20-second test as the guide.
    if let (None, Ok(s)) = (&pending, &scan) {
        if keybinds::on_kde() && !keybinds::is_set_up(s) {
            let c = card();
            c.add_css_class("kb-recording");
            c.append(&text("Your keys aren't set up in KDE Plasma yet", Some("kb-step")));
            c.append(&text(
                &format!(
                    "Set up {} to price check and {} to close, then press each once to test them. If the test isn't finished within 20 seconds, everything goes back as it was.",
                    keys.price.display(),
                    keys.close.display()
                ),
                Some("kb-body"),
            ));
            let go = Button::with_label("Set up keys");
            go.add_css_class("suggested-action");
            go.connect_clicked(|_| {
                let paths = Paths::detect();
                match keybinds::plan_setup(&paths).and_then(|plan| keybinds::apply(&paths, &plan, &keybinds::niri_validate)) {
                    Ok(_) => with(|s| s.msg = None),
                    Err(e) => say(e, true),
                }
                render();
            });
            c.append(&button_row(&[&go]));
            page.append(&c);
        }
    }

    let busy = pending.is_some() || scan.is_err();
    for kind in [Kind::Price, Kind::Close] {
        let c = card();
        let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let name = text(if kind == Kind::Price { "Price check key" } else { "Close key" }, Some("setting-name"));
        name.set_hexpand(false);
        top.append(&name);
        let value = Label::new(Some(&keys.get(kind).display()));
        value.add_css_class("setting-value");
        value.set_hexpand(true);
        value.set_xalign(1.0);
        top.append(&value);
        let state = with(|s| match &s.rec {
            Rec::Listening(k) if *k == kind => 1,
            Rec::Got(k, _) if *k == kind => 2,
            Rec::Idle => 0,
            _ => 3, // another step is under way
        });
        if state == 0 || state == 3 {
            let change = Button::with_label("Change");
            change.set_sensitive(!busy && state == 0);
            change.connect_clicked(move |b| {
                with(|s| {
                    s.rec = Rec::Listening(kind);
                    s.msg = None;
                });
                // The panel needs the keyboard to hear the keys.
                if let Some(w) = b.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
                    // KDE Plasma: the panel asks for the keyboard only now.
                    crate::panel::take_keys_for_typing(&w);
                    w.present();
                }
                render();
            });
            top.append(&change);
        }
        c.append(&top);
        if state == 1 || state == 2 {
            c.add_css_class("kb-recording");
        }
        match state {
            1 => {
                c.append(&text("Press Ctrl+Alt+(a key) now…", Some("kb-step")));
                c.append(&text("Esc or Cancel stops.", Some("dim")));
                let cancel = Button::with_label("Cancel");
                cancel.connect_clicked(|_| {
                    with(|s| s.rec = Rec::Idle);
                    render();
                });
                c.append(&button_row(&[&cancel]));
            }
            2 => {
                let key = with(|s| match &s.rec {
                    Rec::Got(_, k) => k.clone(),
                    _ => String::new(),
                });
                let new_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
                let lead = text("New key:", Some("kb-step"));
                lead.set_valign(gtk4::Align::Center);
                new_row.append(&lead);
                new_row.append(&text(&Chord::ctrl_alt(&key).display(), Some("kb-newkey")));
                c.append(&new_row);
                c.append(&text("Press Update to set it, or press another Ctrl+Alt key to change your pick.", Some("kb-body")));
                let cancel = Button::with_label("Cancel");
                cancel.connect_clicked(|_| {
                    with(|s| s.rec = Rec::Idle);
                    render();
                });
                let update = Button::with_label("Update");
                update.add_css_class("suggested-action");
                update.connect_clicked(move |_| on_update(kind, &key));
                c.append(&button_row(&[&cancel, &update]));
            }
            _ => {}
        }
        page.append(&c);
    }

    // First time: the permission ask (gate 1), with the detected path (gate 2).
    let asking = with(|s| matches!(s.rec, Rec::Ask(_)));
    if asking {
        let c = card();
        c.add_css_class("kb-recording");
        c.append(&text("Allow the overlay to set its keys?", Some("kb-step")));
        c.append(&text(
            &format!(
                "It adds one line to the top of your Niri config ({}):",
                home_short(&paths, &paths.niri_config)
            ),
            Some("kb-body"),
        ));
        let line = text(&format!("include optional=true \"{}\"", paths.include_path()), Some("bind-lines"));
        line.set_selectable(true);
        c.append(&line);
        c.append(&text(
            "That pulls in a small file holding only the overlay's two keys; from then on only that file changes, never your config. A backup of your config is kept, and if you don't confirm the new key within 20 seconds everything goes back as it was.",
            Some("dim"),
        ));
        let no = Button::with_label("Not now");
        no.connect_clicked(|_| {
            with(|s| s.rec = Rec::Idle);
            say("Nothing was changed.", false);
            render();
        });
        let yes = Button::with_label("Allow");
        yes.add_css_class("suggested-action");
        yes.connect_clicked(|_| {
            let plan = with(|s| match std::mem::replace(&mut s.rec, Rec::Idle) {
                Rec::Ask(p) => Some(p),
                _ => None,
            });
            if let Some(p) = plan {
                do_apply(&p);
            }
        });
        c.append(&button_row(&[&no, &yes]));
        page.append(&c);
    }

    if let Some((m, bad)) = with(|s| s.msg.clone()) {
        let c = card();
        c.append(&if bad { problem(&m) } else { text(&m, Some("kb-body")) });
        page.append(&c);
    }

    // Another bind has taken one of our keys (read-only).
    if let Ok(s) = &scan {
        for w in keybinds::clashes(&paths, s) {
            let c = card();
            c.append(&problem(&w));
            c.append(&text("Change the overlay's key here, or remove the other bind.", Some("dim")));
            page.append(&c);
        }
    }

    let foot = if keybinds::on_kde() {
        text("Your keys are kept by KDE: System Settings → Keyboard → Shortcuts → Exiled Overlay. They work while the overlay is running.", Some("dim"))
    } else {
        text(&format!("Niri config: {}", home_short(&paths, &paths.niri_config)), Some("dim"))
    };
    page.append(&foot);
}

fn on_update(kind: Kind, key: &str) {
    let paths = Paths::detect();
    match keybinds::plan(&paths, kind, key) {
        Ok(plan) if plan.needs_include => with(|s| s.rec = Rec::Ask(plan)),
        Ok(plan) => {
            with(|s| s.rec = Rec::Idle);
            do_apply(&plan);
            return;
        }
        Err(e) => {
            with(|s| s.rec = Rec::Idle);
            say(e, true);
        }
    }
    render();
}

fn do_apply(plan: &Plan) {
    let paths = Paths::detect();
    match keybinds::apply(&paths, plan, &keybinds::niri_validate) {
        Ok(_) => with(|s| {
            s.msg = None;
            s.wrong_key = false;
        }),
        Err(e) => say(e, true),
    }
    render();
}

/// Key presses while the panel has the keyboard. True = used here.
pub fn on_key(key: gdk::Key, mods: gdk::ModifierType) -> bool {
    // Still listening after a pick, so another press replaces it.
    let Some(kind) = with(|s| match s.rec {
        Rec::Listening(k) | Rec::Got(k, _) => Some(k),
        _ => None,
    }) else {
        return false;
    };
    let name = key.to_lower().name().map(|n| n.to_string()).unwrap_or_default();
    // Modifiers on their own: keep waiting for the key itself.
    let lone_mod = ["Control", "Alt", "Shift", "Super", "Meta", "Hyper", "ISO_Level", "Caps_Lock", "Num_Lock"]
        .iter()
        .any(|m| name.starts_with(m));
    if lone_mod || name.is_empty() {
        return true;
    }
    let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
    let alt = mods.contains(gdk::ModifierType::ALT_MASK);
    let others = mods.intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK | gdk::ModifierType::HYPER_MASK);
    if name == "Escape" && !ctrl && !alt {
        with(|s| s.rec = Rec::Idle);
        render();
        return true;
    }
    match keybinds::check_recorded(ctrl, alt, others, &name) {
        Ok(()) => with(|s| {
            s.rec = Rec::Got(kind, name.clone());
            s.msg = None;
        }),
        Err(e) => say(e, true), // keep listening
    }
    render();
    true
}

/// A press of one of the overlay's keys while a change waits for its
/// test (the socket thread routes them here). `code` is the confirm code
/// the new bind carries; old binds carry none.
pub fn on_press(close: bool, code: Option<&str>) {
    let Some(p) = keybinds::pending() else {
        // Recording: Niri caught one of the overlay's own keys.
        if with(|s| matches!(s.rec, Rec::Listening(_) | Rec::Got(..))) {
            let which = if close { "close key" } else { "price-check key" };
            say(format!("That's your current {which}: {} catches it before the overlay can record it. Pick another key.", keybinds::desktop_name()), true);
            render();
        }
        return;
    };
    let matches = code == Some(p.code.as_str());
    let paths = Paths::detect();
    // First install's setup (both keys new): each press ticks its key;
    // kept once both worked. Never a price check, never Settings.
    if p.both {
        if matches {
            if close {
                keybinds::mark_close_tested(&paths);
            } else {
                keybinds::mark_tested(&paths);
            }
            if let Some(now) = keybinds::pending() {
                if now.tested && now.close_tested {
                    match keybinds::keep(&paths) {
                        Ok(()) => say(format!("Both keys work. They're saved in {}.", keybinds::where_keys_live()), false),
                        Err(e) => say(format!("Couldn't save: {e}"), true),
                    }
                }
            }
        }
        request(if close { Req::Hide } else { Req::SetupOpened });
        render();
        return;
    }
    if close {
        if p.kind == Kind::Close && matches {
            let new = Chord::parse(&p.new_key).display();
            match keybinds::keep(&paths) {
                Ok(()) => {
                    say(format!("Saved. {new} now closes the overlay."), false);
                    crate::notify::send_as(crate::notify::Kind::KeyBinds, "Close key saved", &format!("{new} now closes the overlay."), None);
                }
                Err(e) => say(format!("Couldn't save: {e}"), true),
            }
        }
        request(Req::Hide);
        render();
        return;
    }
    // The price-check key: never a price check while waiting.
    if p.kind == Kind::Price {
        if matches {
            keybinds::mark_tested(&paths);
            with(|s| s.wrong_key = false);
        } else {
            with(|s| s.wrong_key = true);
        }
    }
    request(Req::OpenKeybinds);
    render();
}

/// Once a second from the main loop: the countdown, and the undo when it
/// runs out. `visible`: the panel is showing.
pub fn tick(visible: bool) {
    let Some(p) = keybinds::pending() else { return };
    if keybinds::seconds_left(&p) == 0 {
        keybinds::revert(&Paths::detect());
        say("Not confirmed in time, so your old key is back.", false);
        if !visible {
            crate::notify::send_as(crate::notify::Kind::KeyBinds, 
                "Key change undone",
                "The new key wasn't confirmed within 20 seconds, so your old keys are back.",
                Some("overlay:keybinds"),
            );
        }
        render();
        return;
    }
    if let Some(l) = with(|s| s.countdown.as_ref().and_then(|w| w.upgrade())) {
        l.set_text(&countdown_text(&p));
    }
}

/// Overlay start-up: finish a change left waiting, and warn
/// when another bind has taken one of the overlay's keys.
pub fn startup() {
    let paths = Paths::detect();
    if let Some(p) = keybinds::load_pending(&paths) {
        if keybinds::seconds_left(&p) == 0 {
            keybinds::revert(&Paths::detect());
            crate::notify::send_as(crate::notify::Kind::KeyBinds, 
                "Key change undone",
                "A new key wasn't confirmed before the overlay stopped, so your old keys are back.",
                Some("overlay:keybinds"),
            );
        } else {
            eprintln!("[keybinds] a key change is waiting for its confirm test");
        }
    }
    // Binds written before repeat=false get it, once.
    keybinds::add_no_repeat(&paths);
    if let Ok(s) = keybinds::scan(&paths) {
        let c = keybinds::clashes(&paths, &s);
        if let Some(first) = c.first() {
            eprintln!("[keybinds] clash: {first}");
            crate::notify::send_as(crate::notify::Kind::KeyBinds, "A key bind clash", &format!("{first} Click to open Key binds."), Some("overlay:keybinds"));
        }
    }
}
