// First install: the short guide a new user sees the first time the
// overlay runs (2026-11-22).
//
// Naming law: "first install" (or onboarding), never "startup screen", so it
// can't be mixed up with "start with the desktop" (ruled NEVER).
//
// Seven steps in a window the size of Settings: Welcome, League, Your keys,
// Panel, Trade account, Notifications, Theme. Each step's choices are the
// same switches as Settings (saved at once, the same keys in config.toml).
// Beside them, a PREVIEW: a small, non-clickable copy of the overlay drawn
// by code from the current theme's colours (no screenshots, so it never goes
// out of date), animated on a loop to show what each choice does.
//
// Shown once (config `first_install_done`), and again from
// Settings → About → First install guide. Finish, Skip all and × all close
// it and mark it done; nothing else changes unless a switch was touched.

use gtk4::prelude::*;
use gtk4::{cairo, glib, Button, Label};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The guide window's size: the same as Settings.
const W: i32 = 800;
const H: i32 = 560;
const STEPS: usize = 7;

/// What the guide needs from the panel (set at startup by `init`).
pub struct Hooks {
    /// The league list and the current league.
    pub leagues: Rc<dyn Fn() -> (Vec<String>, String)>,
    /// Switch league (the panel's own league switch does the work).
    pub pick_league: Rc<dyn Fn(usize)>,
}

thread_local! {
    static HOOKS: RefCell<Option<Hooks>> = const { RefCell::new(None) };
    static OPEN: RefCell<Option<gtk4::Window>> = const { RefCell::new(None) };
    /// "Change keys…" was pressed: open Settings → Key binds once the guide closes.
    static WANT_KEYBINDS: Cell<bool> = const { Cell::new(false) };
    /// Finish was pressed: open the panel (2026-11-22: the one
    /// time the overlay opens by itself).
    static WANT_PANEL: Cell<bool> = const { Cell::new(false) };
    /// The step the guide opens on (0, or "Your keys" on a new desktop).
    static START_STEP: Cell<usize> = const { Cell::new(0) };
}

/// The step "Your keys".
const KEYS_STEP: usize = 2;

/// The keys aren't set up on this desktop (and no change is waiting):
/// a guide finished on Niri leaves none on KDE Plasma (2026-12-27).
pub fn keys_missing() -> bool {
    use crate::keybinds;
    if keybinds::pending().is_some() {
        return false;
    }
    let paths = keybinds::Paths::detect();
    keybinds::scan(&paths).is_ok_and(|s| !keybinds::is_set_up(&s))
}

/// The guide, opened on its "Your keys" step: the same first-start
/// screen, for a desktop the keys were never set up on. Back still
/// reaches the earlier steps.
pub fn show_keys_step() {
    START_STEP.with(|s| s.set(KEYS_STEP));
    show();
    START_STEP.with(|s| s.set(0));
}

pub fn init(h: Hooks) {
    HOOKS.with(|x| *x.borrow_mut() = Some(h));
}

/// True once, after the guide was finished (not skipped or closed): open
/// the panel. Never at any other time.
pub fn take_open_panel() -> bool {
    if OPEN.with(|o| o.borrow().is_some()) {
        return false;
    }
    WANT_PANEL.with(|w| w.replace(false))
}

/// True once, after the guide closed, if "Change keys…" was pressed.
pub fn take_open_keybinds() -> bool {
    if OPEN.with(|o| o.borrow().is_some()) {
        return false;
    }
    WANT_KEYBINDS.with(|w| w.replace(false))
}

fn leagues() -> (Vec<String>, String) {
    HOOKS.with(|h| h.borrow().as_ref().map(|h| (h.leagues)())).unwrap_or_default()
}

fn pick_league(i: usize) {
    if let Some(f) = HOOKS.with(|h| h.borrow().as_ref().map(|h| h.pick_league.clone())) {
        f(i);
    }
}

/// The two keys as the user presses them ("Ctrl+Alt+D").
pub fn current_keys() -> (String, String) {
    let paths = crate::keybinds::Paths::detect();
    match crate::keybinds::scan(&paths) {
        Ok(scan) => {
            let k = crate::keybinds::current_keys(&paths, &scan);
            (k.price.display(), k.close.display())
        }
        Err(_) => (
            crate::keybinds::Chord::ctrl_alt(crate::keybinds::DEFAULT_PRICE).display(),
            crate::keybinds::Chord::ctrl_alt(crate::keybinds::DEFAULT_CLOSE).display(),
        ),
    }
}

/// (title, subtitle, main button) for each step.
const TEXT: [(&str, &str, &str); STEPS] = [
    ("Welcome to Exiled Overlay", "Price any item in the game with two keys.", "Start"),
    ("Which league are you playing?", "Leagues come from GGG, so the list stays current.", "Next"),
    ("Your keys", "These open and close the panel.", "Next"),
    ("What should the panel show?", "Hide what you don't need. Settings → Window changes it any time.", "Next"),
    ("Trade account (optional)", "The overlay searches anonymously. That works fine, and you can skip this.", "Next"),
    ("Notifications", "Desktop notices, only for what you want.", "Next"),
    ("Pick a look", "Any time in Settings → Appearance.", "Finish"),
];

/// What the preview is showing; changed by the step and the switches.
struct Preview {
    step: usize,
    /// Panel step: the switch touched last (0 Market, 1 History, 2 Reopen).
    touched: u8,
    show_market: bool,
    show_history: bool,
    reopen: bool,
    /// Notifications step: (key binds, trade account, market alerts).
    notices: (bool, bool, bool),
    keys: (String, String),
}

impl Preview {
    fn caption(&self) -> &'static str {
        match self.step {
            0 => "Hover an item, press the key, and the panel opens",
            1 => "The league name at the top of the panel",
            2 => "Your keys, as you'll press them",
            3 => match self.touched {
                0 | 1 if self.show_market && self.show_history => "The Market slides out of the left edge, History out of the right",
                0 | 1 if self.show_market => "The Market slides out of the left edge",
                0 | 1 if self.show_history => "History slides out of the right edge",
                0 | 1 => "No side panels: a panel that only checks prices",
                2 if self.reopen => "Closed and opened again: the side panels come back",
                2 => "Closed and opened again: the side panels stay shut",
                _ => "",
            },
            4 => "Logged in, you're paused less often",
            5 => "A notice slides in at the corner of your desktop",
            _ => "The panel in the theme you pick",
        }
    }
}

/// Show the guide (or bring the open one forward).
pub fn show() {
    if let Some(w) = OPEN.with(|o| o.borrow().clone()) {
        w.present();
        return;
    }
    let cfg = crate::config::load();
    let win = gtk4::Window::new();
    win.set_title(Some("Exiled Overlay: first install"));
    win.set_decorated(false);
    win.set_resizable(false);
    win.init_layer_shell();
    win.set_layer(Layer::Overlay);
    win.set_namespace(Some("exiled-overlay"));
    win.set_exclusive_zone(-1);
    // The keyboard only when clicked (the cookie box takes typing), as
    // Settings does; no anchors, so the compositor centres it.
    win.set_keyboard_mode(KeyboardMode::OnDemand);

    let preview = Rc::new(RefCell::new(Preview {
        step: 0,
        touched: 1,
        show_market: cfg.show_market,
        show_history: cfg.show_history,
        reopen: cfg.remember_side_panel,
        notices: (cfg.notify_keybinds, cfg.notify_trade_account, cfg.notify_market_alerts),
        keys: current_keys(),
    }));

    // --- frame: the same look as the panel (the theme styles #price-panel).
    let frame = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    frame.set_widget_name("price-panel");
    frame.set_size_request(W, H);

    let top = gtk4::CenterBox::new();
    top.set_margin_top(6);
    top.set_margin_end(8);
    let app = Label::new(Some("Exiled Overlay"));
    app.set_widget_name("app-name");
    top.set_center_widget(Some(&app));
    let close = Button::from_icon_name("window-close-symbolic");
    close.set_widget_name("close-btn");
    close.set_tooltip_text(Some("Close the guide (everything stays as it is)"));
    top.set_end_widget(Some(&close));
    top.set_cursor_from_name(Some("grab"));
    top.set_tooltip_text(Some("Drag to move"));
    frame.append(&top);
    // Drag the top strip to move the guide (2026-11-22), like the
    // panel's title bar. It opens centred (no anchors); on the first grab it
    // is pinned to its monitor's top-left corner at the same spot, then
    // follows the pointer one-to-one, never off screen.
    {
        let drag = gtk4::GestureDrag::new();
        let at = Rc::new(Cell::new((0, 0)));
        let screen = Rc::new(Cell::new((0, 0)));
        let (w, a, sc) = (win.clone(), at.clone(), screen.clone());
        drag.connect_drag_begin(move |_, _, _| {
            let Some(surface) = w.surface() else { return };
            let Some(mon) = WidgetExt::display(&w).monitor_at_surface(&surface) else { return };
            let g = mon.geometry();
            sc.set((g.width(), g.height()));
            if w.is_anchor(Edge::Left) {
                a.set((w.margin(Edge::Left), w.margin(Edge::Top)));
            } else {
                // Margins first, then anchors, so it never shows a frame at
                // the corner; and no set_monitor (it's already there, and
                // re-attaching made it flash — 2026-11-22).
                let start = (((g.width() - W) / 2).max(0), ((g.height() - H) / 2).max(0));
                w.set_margin(Edge::Left, start.0);
                w.set_margin(Edge::Top, start.1);
                w.set_anchor(Edge::Left, true);
                w.set_anchor(Edge::Top, true);
                a.set(start);
            }
        });
        // The newest pointer report, placed once per redraw (as the panel
        // does): on KDE Plasma each report is measured from where the guide
        // is now, so it must be the place last shown (`DragReports`).
        let pending: Rc<Cell<Option<(f64, f64)>>> = Rc::new(Cell::new(None));
        let tick: Rc<RefCell<Option<gtk4::TickCallbackId>>> = Rc::new(RefCell::new(None));
        let (pd, t, w) = (pending.clone(), tick.clone(), win.clone());
        let (a, sc) = (at.clone(), screen.clone());
        drag.connect_drag_begin(move |_, _, _| {
            pd.set(None);
            let reports = crate::panel::DragReports::for_desktop();
            let (pd, a, sc) = (pd.clone(), a.clone(), sc.clone());
            let id = w.add_tick_callback(move |w, _| {
                if let Some((dx, dy)) = pd.take() {
                    if w.is_anchor(Edge::Left) {
                        let now = (w.margin(Edge::Left), w.margin(Edge::Top));
                        let (x, y) = crate::panel::drag_step(reports, a.get(), now, (dx, dy));
                        let (sw, sh) = sc.get();
                        w.set_margin(Edge::Left, crate::panel::clamp_on_screen(x, sw, W));
                        w.set_margin(Edge::Top, crate::panel::clamp_on_screen(y, sh, H));
                    }
                }
                glib::ControlFlow::Continue
            });
            if let Some(old) = t.borrow_mut().replace(id) {
                old.remove();
            }
        });
        let pd = pending.clone();
        drag.connect_drag_update(move |_, dx, dy| pd.set(Some((dx, dy))));
        let (pd, t) = (pending.clone(), tick.clone());
        drag.connect_drag_end(move |_, _, _| {
            pd.set(None);
            if let Some(id) = t.borrow_mut().take() {
                id.remove();
            }
        });
        top.add_controller(drag);
    }

    let body = gtk4::Box::new(gtk4::Orientation::Horizontal, 20);
    body.set_margin_start(24);
    body.set_margin_end(24);
    body.set_vexpand(true);
    frame.append(&body);

    // Left: the step's words and choices.
    let left = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    left.set_size_request(356, -1);
    // A fixed-width column: a dropdown inside asks to stretch, and without
    // this the column took the room and squeezed the preview (2026-11-22: "preview is too small").
    left.set_hexpand(false);
    let counter = Label::new(None);
    counter.set_xalign(0.0);
    counter.add_css_class("dim");
    let title = Label::new(None);
    title.set_xalign(0.0);
    title.add_css_class("settings-page-head");
    let sub = Label::new(None);
    sub.set_xalign(0.0);
    sub.set_wrap(true);
    sub.set_max_width_chars(1);
    sub.add_css_class("dim");
    let stack = gtk4::Stack::new();
    stack.set_vexpand(true);
    stack.set_margin_top(10);
    left.append(&counter);
    left.append(&title);
    left.append(&sub);
    left.append(&stack);
    body.append(&left);

    // Right: the preview stage and its caption.
    let right = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    right.set_hexpand(true);
    right.set_size_request(376, -1);
    let area = gtk4::DrawingArea::new();
    area.set_vexpand(true);
    area.set_hexpand(true);
    area.set_content_width(376);
    let caption = Label::new(None);
    caption.add_css_class("dim");
    caption.set_wrap(true);
    caption.set_max_width_chars(1);
    caption.set_justify(gtk4::Justification::Center);
    right.append(&area);
    right.append(&caption);
    body.append(&right);
    {
        let p = preview.clone();
        let start = glib::monotonic_time();
        area.set_draw_func(move |_, cr, w, h| {
            let t = (glib::monotonic_time() - start) as f64 / 1_000_000.0;
            draw_preview(cr, w as f64, h as f64, &p.borrow(), t);
        });
        // Redraw every frame while it's on screen (the loops).
        area.add_tick_callback(|a, _| {
            a.queue_draw();
            glib::ControlFlow::Continue
        });
    }
    let recaption = {
        let (p, c) = (preview.clone(), caption.clone());
        Rc::new(move || c.set_text(p.borrow().caption()))
    };

    // Bottom: Back, Skip all, the step dots, the main button.
    let bottom = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bottom.set_margin_start(24);
    bottom.set_margin_end(24);
    bottom.set_margin_bottom(20);
    let back = Button::with_label("Back");
    let skip = Button::with_label("Skip all");
    skip.add_css_class("flat");
    skip.set_tooltip_text(Some("Close the guide and keep the settings as they are"));
    let dots = gtk4::DrawingArea::new();
    dots.set_content_width(STEPS as i32 * 18);
    dots.set_content_height(12);
    dots.set_hexpand(true);
    dots.set_halign(gtk4::Align::Center);
    dots.set_valign(gtk4::Align::Center);
    {
        let p = preview.clone();
        dots.set_draw_func(move |_, cr, _, _| {
            let on = p.borrow().step;
            for i in 0..STEPS {
                let c = if i == on { role("accent-bright") } else { role("track") };
                cr.set_source_rgb(c.0, c.1, c.2);
                cr.arc(5.0 + i as f64 * 18.0, 6.0, 4.5, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        });
    }
    let next = Button::with_label("Start");
    next.add_css_class("action");
    next.add_css_class("suggested-action");
    next.set_size_request(120, -1);
    bottom.append(&back);
    bottom.append(&skip);
    bottom.append(&dots);
    bottom.append(&next);
    frame.append(&bottom);

    // --- the steps' pages.
    let league_dd = gtk4::DropDown::from_strings(&["loading…"]);
    stack.add_named(&page_welcome(&preview.borrow().keys), Some("0"));
    stack.add_named(&page_league(&league_dd), Some("1"));
    let keys_page = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    keys_page.set_margin_end(12); // room for the scroll bar
    // Step 3 can say a lot (the line it adds, the test, the tray): it
    // scrolls rather than stretching the window.
    let keys_scroll = gtk4::ScrolledWindow::new();
    keys_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    keys_scroll.set_vexpand(true);
    keys_scroll.set_child(Some(&keys_page));
    stack.add_named(&keys_scroll, Some("2"));
    stack.add_named(&page_panel(&cfg, &preview, &recaption), Some("3"));
    stack.add_named(&page_trade(), Some("4"));
    stack.add_named(&page_notifications(&cfg, &preview), Some("5"));
    stack.add_named(&page_theme(&cfg), Some("6"));

    // Fill the league list when its step shows (leagues load at startup,
    // usually long before the user gets to step 2).
    // True while the list is being filled: a new list starts on its first
    // entry, which must not count as the user picking that league.
    let filling = Rc::new(Cell::new(false));
    let fill_leagues = {
        let (dd, filling) = (league_dd.clone(), filling.clone());
        move || {
            let (list, current) = leagues();
            if list.is_empty() {
                return;
            }
            let refs: Vec<&str> = list.iter().map(|s| s.as_str()).collect();
            filling.set(true);
            dd.set_model(Some(&gtk4::StringList::new(&refs)));
            dd.set_selected(list.iter().position(|l| *l == current).unwrap_or(0) as u32);
            filling.set(false);
        }
    };
    league_dd.connect_selected_notify(move |d| {
        if filling.get() {
            return;
        }
        let (list, current) = leagues();
        let i = d.selected() as usize;
        if list.get(i).is_some_and(|l| *l != current) {
            pick_league(i);
        }
    });

    let go: Rc<dyn Fn(usize)> = {
        let (p, stack, counter, title, sub, back, next, dots, recaption) =
            (preview.clone(), stack.clone(), counter.clone(), title.clone(), sub.clone(), back.clone(), next.clone(), dots.clone(), recaption.clone());
        Rc::new(move |i: usize| {
            // Next slides the new page in from the right, Back from the
            // left (controls restyle). GTK skips it when the desktop turns
            // animations off.
            let was = p.borrow().step;
            stack.set_transition_duration(crate::panel::MOTION_MS);
            stack.set_transition_type(if i >= was { gtk4::StackTransitionType::SlideLeft } else { gtk4::StackTransitionType::SlideRight });
            p.borrow_mut().step = i;
            stack.set_visible_child_name(&i.to_string());
            counter.set_text(&format!("Step {} of {STEPS}", i + 1));
            title.set_text(TEXT[i].0);
            sub.set_text(TEXT[i].1);
            next.set_label(TEXT[i].2);
            back.set_visible(i > 0);
            next.set_sensitive(true);
            next.set_tooltip_text(None);
            dots.queue_draw();
            recaption();
            if i == 1 {
                fill_leagues();
            }
        })
    };
    go(START_STEP.with(|s| s.get()));

    // Step 3 watches the key setup a few times a second: the test presses
    // arrive from Niri, the timer runs out, a write fails. The page is
    // redrawn when anything changes; Next waits until the keys work.
    {
        let (p, page, next, win_w) = (preview.clone(), keys_page.clone(), next.clone(), win.downgrade());
        let last: RefCell<Option<KState>> = RefCell::new(None);
        glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
            if win_w.upgrade().is_none() {
                return glib::ControlFlow::Break;
            }
            if p.borrow().step != 2 {
                *last.borrow_mut() = None; // redraw fresh on coming back
                return glib::ControlFlow::Continue;
            }
            let k = kstate();
            let said = KEYS_SAID.with(|s| s.borrow().clone());
            let prev = last.borrow().clone();
            // What just happened, in words.
            match (&prev, &k) {
                (Some(KState::Testing(..)), KState::Ready) => {
                    keys_say(format!("Both keys work. They're saved in {}.", crate::keybinds::where_keys_live()), false)
                }
                (Some(KState::Testing(..)), KState::NeedSetup(_)) if said.is_none() => {
                    keys_say("Not confirmed in time, so nothing was changed. Press the button to try again.", true)
                }
                _ => {}
            }
            let said_now = KEYS_SAID.with(|s| s.borrow().clone());
            if prev.as_ref() != Some(&k) || said_now != said {
                fill_keys(&page, &k);
                *last.borrow_mut() = Some(k.clone());
            }
            let done = keys_done(&k);
            next.set_sensitive(done);
            next.set_tooltip_text(if done { None } else { Some("Set up and test your keys first") });
            glib::ControlFlow::Continue
        });
    }

    let finish = {
        let win = win.clone();
        move || {
            crate::config::save_bool("first_install_done", true);
            win.close();
        }
    };
    {
        let (p, go, finish) = (preview.clone(), go.clone(), finish.clone());
        next.connect_clicked(move |_| {
            let i = p.borrow().step;
            if i + 1 < STEPS {
                go(i + 1);
            } else {
                WANT_PANEL.with(|w| w.set(true));
                finish();
            }
        });
    }
    {
        let (p, go) = (preview.clone(), go.clone());
        back.connect_clicked(move |_| {
            let i = p.borrow().step;
            if i > 0 {
                go(i - 1);
            }
        });
    }
    {
        let f = finish.clone();
        skip.connect_clicked(move |_| f());
    }
    close.connect_clicked(move |_| finish());
    win.connect_close_request(|_| {
        crate::config::save_bool("first_install_done", true);
        OPEN.with(|o| *o.borrow_mut() = None);
        glib::Propagation::Proceed
    });

    win.set_child(Some(&frame));
    OPEN.with(|o| *o.borrow_mut() = Some(win.clone()));
    win.present();
}

// ------------------------------------------------------------- pages --

fn note(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_wrap(true);
    l.set_max_width_chars(1);
    l.add_css_class("dim");
    l
}

/// A card like Settings': name and control on top, a quiet note under.
fn card(name: &str, note_text: Option<&str>, control: Option<&gtk4::Widget>) -> gtk4::Box {
    let c = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    c.add_css_class("setting-card");
    let top = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let n = Label::new(Some(name));
    n.set_xalign(0.0);
    n.add_css_class("setting-name");
    n.set_hexpand(true);
    top.append(&n);
    if let Some(w) = control {
        w.set_halign(gtk4::Align::End);
        w.set_valign(gtk4::Align::Center);
        top.append(w);
    }
    c.append(&top);
    if let Some(t) = note_text {
        c.append(&note(t));
    }
    c
}

/// A key cap ("Ctrl+Alt+D") in the Key binds page's style.
fn keycap(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.add_css_class("bind-lines");
    l
}

fn switch_card(name: &str, note_text: &str, on: bool, key: &'static str, after: impl Fn(bool) + 'static) -> gtk4::Box {
    let sw = gtk4::Switch::new();
    sw.set_active(on);
    sw.connect_active_notify(move |s| {
        crate::config::save_bool(key, s.is_active());
        after(s.is_active());
    });
    card(name, Some(note_text), Some(sw.upcast_ref()))
}

fn page(children: &[&gtk4::Widget]) -> gtk4::Box {
    let b = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    for c in children {
        b.append(*c);
    }
    b
}

fn page_welcome(keys: &(String, String)) -> gtk4::Box {
    let price = card("Price check", Some("Hover an item in the game, then press."), Some(keycap(&keys.0).upcast_ref()));
    let close = card("Close", Some("Closes the panel."), Some(keycap(&keys.1).upcast_ref()));
    page(&[
        price.upcast_ref(),
        close.upcast_ref(),
        note("Price checks work with the game focused. The overlay can stay open between sessions: the Market and History work without the game.").upcast_ref(),
        note("Next: league, keys, panel, trade account, notifications and theme. About a minute, and all of it lives in Settings afterwards.").upcast_ref(),
    ])
}

fn page_league(dd: &gtk4::DropDown) -> gtk4::Box {
    let c = card("League", None, None);
    dd.set_hexpand(true);
    c.append(dd);
    page(&[
        c.upcast_ref(),
        note("Prices come from this league. Switch any time with the ▾ next to the league name on the panel, or in Settings → General.").upcast_ref(),
    ])
}

/// Where step 3 stands with the keys in Niri.
#[derive(Clone, PartialEq, Debug)]
enum KState {
    /// Both keys are bound in Niri.
    Ready,
    /// Not set up yet (`true`: the include line needs adding too).
    NeedSetup(bool),
    /// Written, waiting for the test: (seconds left, price pressed, close pressed).
    Testing(u64, bool, bool),
    /// Can't set them up from here (said in plain words); Next still goes on.
    Problem(String),
}

fn kstate() -> KState {
    use crate::keybinds;
    if let Some(p) = keybinds::pending() {
        return if p.both {
            KState::Testing(keybinds::seconds_left(&p), p.tested, p.close_tested)
        } else {
            KState::Problem("A key change from Settings is waiting for its test. Finish it there first.".into())
        };
    }
    let paths = keybinds::Paths::detect();
    match keybinds::scan(&paths) {
        Err(e) if keybinds::on_kde() => KState::Problem(format!("Couldn't read your keys from KDE ({e}).")),
        Err(e) => KState::Problem(format!("Couldn't fully read your Niri config ({e}).")),
        Ok(s) if keybinds::is_set_up(&s) => KState::Ready,
        Ok(s) => KState::NeedSetup(!s.has_include),
    }
}

/// Step 3 can be left: the keys work, or they can't be set up from here.
fn keys_done(k: &KState) -> bool {
    matches!(k, KState::Ready | KState::Problem(_))
}

thread_local! {
    /// Step 3's last word: (text, is it a problem?).
    static KEYS_SAID: RefCell<Option<(String, bool)>> = const { RefCell::new(None) };
}

fn keys_say(t: impl Into<String>, problem: bool) {
    KEYS_SAID.with(|k| *k.borrow_mut() = Some((t.into(), problem)));
}

fn problem_label(t: &str) -> Label {
    let l = note("");
    l.remove_css_class("dim");
    l.set_markup(&format!("<span foreground=\"{}\">{}</span>", crate::theme::hex("danger-soft"), glib::markup_escape_text(t)));
    l
}

/// A checklist line: ✓ once done, else the step's number.
fn check_line(n: usize, done: bool, key: &str, what: &str) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let mark = Label::new(None);
    mark.set_use_markup(true);
    mark.set_markup(&if done {
        format!("<span foreground=\"{}\"><b>✓</b></span>", crate::theme::hex("up"))
    } else {
        format!("<b>{n}.</b>")
    });
    mark.set_size_request(18, -1);
    row.append(&mark);
    let k = keycap(key);
    row.append(&k);
    let w = note(what);
    w.set_valign(gtk4::Align::Center);
    w.set_hexpand(true);
    row.append(&w);
    row
}

/// Draw step 3 for `k` (rebuilt whenever it changes).
fn fill_keys(page: &gtk4::Box, k: &KState) {
    use crate::keybinds;
    while let Some(c) = page.first_child() {
        page.remove(&c);
    }
    let (price, close) = current_keys();
    match k {
        KState::Ready => {
            let head = Label::new(Some(&format!("✓ Your keys are set up in {}", keybinds::desktop_name())));
            head.set_xalign(0.0);
            head.add_css_class("setting-name");
            page.append(&head);
            page.append(&card("Price check", None, Some(keycap(&price).upcast_ref())));
            page.append(&card("Close", None, Some(keycap(&close).upcast_ref())));
            let change = Button::with_label("Change keys…");
            change.set_halign(gtk4::Align::Start);
            let after = note("Settings → Key binds changes them any time.");
            {
                let after = after.clone();
                change.connect_clicked(move |b| {
                    WANT_KEYBINDS.with(|w| w.set(true));
                    b.set_sensitive(false);
                    after.set_text("Settings → Key binds will open when you finish the guide.");
                });
            }
            page.append(&change);
            page.append(&after);
        }
        KState::NeedSetup(needs_include) => {
            page.append(&note(&format!(
                "The overlay needs two key binds in {}: {price} to price check and {close} to close. Set them up now, then press each once to test them.",
                keybinds::desktop_name()
            )));
            if *needs_include {
                let paths = keybinds::Paths::detect();
                let cfg_path = match paths.niri_config.strip_prefix(&paths.home) {
                    Ok(r) => format!("~/{}", r.display()),
                    Err(_) => paths.niri_config.display().to_string(),
                };
                page.append(&note(&format!("This adds one line to the top of your Niri config ({cfg_path}):")));
                let line = Label::new(Some(&format!("include optional=true \"{}\"", paths.include_path())));
                line.add_css_class("bind-lines");
                line.set_wrap(true);
                line.set_max_width_chars(1);
                line.set_xalign(0.0);
                line.set_selectable(true);
                page.append(&line);
                page.append(&note("It pulls in a small file holding only the overlay's two keys. A backup of your config is kept, and if the test isn't finished within 20 seconds, everything goes back as it was."));
            } else {
                page.append(&note("If the test isn't finished within 20 seconds, everything goes back as it was."));
            }
            let go = Button::with_label(if *needs_include { "Allow and set up keys" } else { "Set up keys" });
            go.add_css_class("suggested-action");
            go.set_halign(gtk4::Align::Start);
            go.connect_clicked(|_| {
                let paths = keybinds::Paths::detect();
                match keybinds::plan_setup(&paths).and_then(|plan| keybinds::apply(&paths, &plan, &keybinds::niri_validate)) {
                    Ok(_) => KEYS_SAID.with(|k| *k.borrow_mut() = None),
                    Err(e) => keys_say(e, true),
                }
            });
            page.append(&go);
        }
        KState::Testing(left, p_ok, c_ok) => {
            let c = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
            c.add_css_class("setting-card");
            c.add_css_class("kb-waiting");
            let head = Label::new(Some("Test your keys now"));
            head.set_xalign(0.0);
            head.add_css_class("kb-headline");
            c.append(&head);
            c.append(&check_line(1, *p_ok, &price, "opens the panel"));
            c.append(&check_line(2, *c_ok, &close, "closes it"));
            let timer = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            let cd = Label::new(Some(&format!("{}:{:02}", left / 60, left % 60)));
            cd.add_css_class("kb-timer");
            let cap = note("until it changes back, unless both keys work");
            cap.add_css_class("kb-timer-caption");
            cap.set_valign(gtk4::Align::Center);
            timer.append(&cd);
            timer.append(&cap);
            c.append(&timer);
            let undo = Button::with_label("Undo now");
            undo.set_halign(gtk4::Align::End);
            undo.connect_clicked(|_| {
                keybinds::revert(&keybinds::Paths::detect());
                keys_say("Changed back. Nothing was set up.", false);
            });
            c.append(&undo);
            page.append(&c);
        }
        KState::Problem(why) => {
            page.append(&problem_label(why));
            page.append(&note("Next continues. You can set the keys up later in Settings → Key binds."));
        }
    }
    if let Some((t, bad)) = KEYS_SAID.with(|k| k.borrow().clone()) {
        page.append(&if bad { problem_label(&t) } else { note(&t) });
    }
    page.append(&tray_card());
}

/// The tray icon, as it looks in the tray, with its switch (2026-11-22): the other way into Settings → Key binds later.
fn tray_card() -> gtk4::Box {
    let sw = gtk4::Switch::new();
    sw.set_active(crate::config::load().tray_icon);
    sw.connect_active_notify(|s| {
        crate::config::save_bool("tray_icon", s.is_active());
        crate::tray::set_enabled(s.is_active());
    });
    let c = card("Show tray icon", Some("Right-click it for Open, Settings and Quit. Settings → Key binds changes your keys any time."), Some(sw.upcast_ref()));
    if let Some(top) = c.first_child().and_downcast::<gtk4::Box>() {
        let icon = gtk4::Image::from_icon_name(crate::tray::ICON);
        icon.set_pixel_size(20);
        top.prepend(&icon);
    }
    c.set_margin_top(6);
    c
}

fn page_panel(cfg: &crate::config::Config, p: &Rc<RefCell<Preview>>, recaption: &Rc<impl Fn() + 'static>) -> gtk4::Box {
    let mk = |name: &str, text: &str, on: bool, key: &'static str, which: u8| {
        let (p, rc) = (p.clone(), recaption.clone());
        switch_card(name, text, on, key, move |v| {
            {
                let mut pr = p.borrow_mut();
                pr.touched = which;
                match which {
                    0 => pr.show_market = v,
                    1 => pr.show_history = v,
                    _ => pr.reopen = v,
                }
            }
            crate::panel::apply_declutter();
            rc();
        })
    };
    let m = mk("Market", "poe.ninja movers, volumes and your watchlist.", cfg.show_market, "show_market", 0);
    let h = mk("History", "Your past searches, saved as snapshots.", cfg.show_history, "show_history", 1);
    let r = mk("Reopen side panels", "If they were open when you closed the panel, they open again with it.", cfg.remember_side_panel, "remember_side_panel", 2);
    page(&[m.upcast_ref(), h.upcast_ref(), r.upcast_ref()])
}

fn page_trade() -> gtk4::Box {
    let tag = Label::new(Some("Experimental"));
    tag.add_css_class("dim");
    let c = card("Session cookie (POESESSID)", None, Some(tag.upcast_ref()));
    // Masked box: what's typed or pasted is never shown (as in Settings).
    let entry = gtk4::PasswordEntry::new();
    entry.set_show_peek_icon(false);
    entry.set_placeholder_text(Some("Paste your POESESSID"));
    entry.set_hexpand(true);
    let save = Button::with_label("Save");
    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bar.append(&entry);
    bar.append(&save);
    c.append(&bar);
    let said = note(if crate::session::cookie().is_some() { "One is already saved." } else { "" });
    c.append(&said);
    {
        let said = said.clone();
        save.connect_clicked(move |_| {
            let typed = entry.text().to_string();
            entry.set_text(""); // never left sitting in the box
            match crate::session::clean(&typed).map_err(str::to_string).and_then(|v| crate::session::save(&v)) {
                Ok(()) => said.set_text("Saved. It's used from your next search. If you copied it, delete it from your clipboard history too."),
                Err(e) => said.set_text(&e),
            }
        });
    }
    page(&[
        c.upcast_ref(),
        note("With it, GGG gives logged-in trade limits, about double, so you're paced less often. It's kept in a private file only you can read, and never shown or logged. Treat it like a password: never share it. Logging out of pathofexile.com ends it.").upcast_ref(),
        note(crate::session::COOKIE_GUIDE).upcast_ref(),
    ])
}

fn page_notifications(cfg: &crate::config::Config, p: &Rc<RefCell<Preview>>) -> gtk4::Box {
    let mk = |name: &str, text: &str, on: bool, key: &'static str, which: u8| {
        let p = p.clone();
        switch_card(name, text, on, key, move |v| {
            let mut pr = p.borrow_mut();
            match which {
                0 => pr.notices.0 = v,
                1 => pr.notices.1 = v,
                _ => pr.notices.2 = v,
            }
        })
    };
    let k = mk("Key bind notices", "When a key change works, or clashes with another key.", cfg.notify_keybinds, "notify_keybinds", 0);
    let t = mk("Trade account notices", "If your POESESSID stops working.", cfg.notify_trade_account, "notify_trade_account", 1);
    let m = mk("Market alerts", "When an item you starred moves a lot.", cfg.notify_market_alerts, "notify_market_alerts", 2);
    page(&[
        k.upcast_ref(),
        t.upcast_ref(),
        m.upcast_ref(),
        note("Market alerts check poe.ninja slowly in the background, never GGG's trade site.").upcast_ref(),
    ])
}

fn page_theme(cfg: &crate::config::Config) -> gtk4::Box {
    let labels: Vec<&str> = crate::theme::CHOICES.iter().map(|c| c.1).collect();
    let dd = gtk4::DropDown::from_strings(&labels);
    let now = cfg.theme.clone().unwrap_or_else(|| "system".into());
    dd.set_selected(crate::theme::CHOICES.iter().position(|c| c.0 == now).unwrap_or(0) as u32);
    dd.set_hexpand(true);
    dd.connect_selected_notify(|d| {
        if let Some((word, _)) = crate::theme::CHOICES.get(d.selected() as usize) {
            crate::config::save_word("theme", word);
            crate::theme::refresh();
        }
    });
    let c = card("Theme", None, None);
    c.append(&dd);
    let done = Label::new(Some("You're set. Hover an item in the game and press your price-check key."));
    done.set_xalign(0.0);
    done.set_wrap(true);
    done.set_max_width_chars(1);
    done.add_css_class("setting-name");
    done.set_margin_top(14);
    page(&[
        c.upcast_ref(),
        note("Loot filter and theme file themes are set up in Settings → Appearance.").upcast_ref(),
        done.upcast_ref(),
    ])
}

// ----------------------------------------------------------- preview --

type Rgb = (f64, f64, f64);

fn role(r: &str) -> Rgb {
    crate::theme::rgb_f(r)
}

fn set(cr: &cairo::Context, c: Rgb, a: f64) {
    cr.set_source_rgba(c.0, c.1, c.2, a);
}

fn rrect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn fill_rr(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64, c: Rgb, a: f64) {
    rrect(cr, x, y, w, h, r);
    set(cr, c, a);
    let _ = cr.fill();
}

fn text(cr: &cairo::Context, x: f64, y: f64, size: f64, bold: bool, c: Rgb, a: f64, s: &str) {
    cr.select_font_face("Sans", cairo::FontSlant::Normal, if bold { cairo::FontWeight::Bold } else { cairo::FontWeight::Normal });
    cr.set_font_size(size);
    set(cr, c, a);
    cr.move_to(x, y);
    let _ = cr.show_text(s);
}

fn text_w(cr: &cairo::Context, size: f64, bold: bool, s: &str) -> f64 {
    cr.select_font_face("Sans", cairo::FontSlant::Normal, if bold { cairo::FontWeight::Bold } else { cairo::FontWeight::Normal });
    cr.set_font_size(size);
    cr.text_extents(s).map(|e| e.x_advance()).unwrap_or(0.0)
}

/// 0→1→0 over a loop: rises during the first `edge`, holds, falls in the last `edge`.
fn swell(p: f64, edge: f64) -> f64 {
    let e = |x: f64| 1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3);
    if p < edge {
        e(p / edge)
    } else if p > 1.0 - edge {
        e((1.0 - p) / edge)
    } else {
        1.0
    }
}

struct Mini<'a> {
    market: bool,
    history: bool,
    mopen: f64,
    hopen: f64,
    /// Gold border on the Market / History button.
    glow_m: bool,
    glow_h: bool,
    league: &'a str,
    league_glow: f64,
}

const MW: f64 = 170.0;
const MH: f64 = 220.0;
const DRAWER: f64 = 110.0;

/// The miniature panel, its top-left at (x, y), in the current theme.
fn mini(cr: &cairo::Context, x: f64, y: f64, m: &Mini) {
    let (bg, deep, raised, accent, txt, gold) = (role("surface"), role("surface-deep"), role("surface-raised"), role("accent"), role("text"), role("gold"));
    let dim = role("text-dim");
    // Drawers first, so the panel sits over their inner edge.
    if m.market && m.mopen > 0.0 {
        let w = DRAWER * m.mopen;
        fill_rr(cr, x - w, y + 10.0, w + 8.0, MH - 20.0, 6.0, deep, 1.0);
        for i in 0..4 {
            fill_rr(cr, x - w + 8.0, y + 24.0 + i as f64 * 34.0, (w - 14.0).max(0.0), 26.0, 4.0, raised, 1.0);
        }
    }
    if m.history && m.hopen > 0.0 {
        let w = DRAWER * m.hopen;
        fill_rr(cr, x + MW - 8.0, y + 10.0, w + 8.0, MH - 20.0, 6.0, deep, 1.0);
        for i in 0..4 {
            fill_rr(cr, x + MW + 6.0, y + 24.0 + i as f64 * 34.0, (w - 14.0).max(0.0), 26.0, 4.0, raised, 1.0);
        }
    }
    fill_rr(cr, x, y, MW, MH, 9.0, bg, 1.0);
    rrect(cr, x + 1.0, y + 1.0, MW - 2.0, MH - 2.0, 9.0);
    set(cr, accent, 1.0);
    cr.set_line_width(2.0);
    let _ = cr.stroke();
    // Top row: Market button, league name, History button.
    let button = |bx: f64, on: bool, glow: bool| {
        if !on {
            return;
        }
        fill_rr(cr, bx, y + 8.0, 16.0, 14.0, 3.0, role("track-on"), 1.0);
        if glow {
            rrect(cr, bx - 2.5, y + 5.5, 21.0, 19.0, 4.5);
            set(cr, gold, 1.0);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        }
    };
    button(x + 8.0, m.market, m.glow_m);
    button(x + MW - 24.0, m.history, m.glow_h);
    let lw = text_w(cr, 10.0, true, m.league).min(110.0);
    if m.league_glow > 0.0 {
        rrect(cr, x + (MW - lw) / 2.0 - 5.0, y + 6.0, lw + 10.0, 18.0, 4.0);
        set(cr, gold, m.league_glow);
        cr.set_line_width(1.5);
        let _ = cr.stroke();
    }
    cr.save().ok();
    cr.rectangle(x + 30.0, y, MW - 60.0, 30.0);
    cr.clip();
    text(cr, x + (MW - lw) / 2.0, y + 19.0, 10.0, true, txt, 1.0, m.league);
    cr.restore().ok();
    // Item picture, name, mod lines.
    fill_rr(cr, x + 10.0, y + 34.0, 22.0, 22.0, 3.0, raised, 1.0);
    fill_rr(cr, x + 38.0, y + 40.0, 84.0, 8.0, 2.0, role("rarity-rare"), 1.0);
    // The filter lines, drawn like the panel's (controls restyle, option
    // A): the first two ticked in the tick colour, the rest dark squares.
    for i in 0..5 {
        let ly = y + 68.0 + i as f64 * 15.0;
        if i < 2 {
            fill_rr(cr, x + 12.0, ly, 8.0, 8.0, 2.0, role("accent-bright"), 1.0);
        } else {
            fill_rr(cr, x + 12.0, ly, 8.0, 8.0, 2.0, role("surface-sunken"), 1.0);
            rrect(cr, x + 12.5, ly + 0.5, 7.0, 7.0, 2.0);
            set(cr, accent, 0.35);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
        }
        fill_rr(cr, x + 26.0, ly + 2.0, 70.0 + ((i * 17) % 30) as f64, 4.0, 2.0, dim, if i < 2 { 0.8 } else { 0.5 });
    }
    // Price card and the two buttons: small cards with an outline, the
    // brighter one on Search (left of Open on Trade).
    fill_rr(cr, x + 8.0, y + 150.0, MW - 16.0, 38.0, 5.0, raised, 1.0);
    fill_rr(cr, x + 16.0, y + 159.0, 54.0, 7.0, 2.0, gold, 1.0);
    fill_rr(cr, x + 16.0, y + 172.0, 90.0, 4.0, 2.0, dim, 0.6);
    for (bx, edge) in [(x + MW - 92.0, 0.75), (x + MW - 48.0, 0.35)] {
        fill_rr(cr, bx, y + 196.0, 40.0, 15.0, 4.0, raised, 1.0);
        rrect(cr, bx + 0.5, y + 196.5, 39.0, 14.0, 4.0);
        set(cr, accent, edge);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
    }
}

/// Draw `inner` at `alpha` (fades).
fn faded(cr: &cairo::Context, alpha: f64, inner: impl FnOnce()) {
    if alpha <= 0.0 {
        return;
    }
    cr.push_group();
    inner();
    let _ = cr.pop_group_to_source();
    let _ = cr.paint_with_alpha(alpha.min(1.0));
}

/// A key cap; returns its width.
fn draw_keycap(cr: &cairo::Context, x: f64, y: f64, s: &str, glow: f64) -> f64 {
    let gold = role("gold");
    let w = text_w(cr, 13.0, true, s) + 20.0;
    if glow > 0.0 {
        fill_rr(cr, x - 4.0, y - 4.0, w + 8.0, 36.0, 9.0, gold, 0.3 * glow);
    }
    fill_rr(cr, x, y, w, 28.0, 6.0, role("track"), 1.0);
    rrect(cr, x + 0.5, y + 0.5, w - 1.0, 27.0, 6.0);
    set(cr, if glow > 0.0 { gold } else { role("accent-bright") }, if glow > 0.0 { 0.5 + 0.5 * glow } else { 0.8 });
    cr.set_line_width(1.5);
    let _ = cr.stroke();
    text(cr, x + 10.0, y + 19.0, 13.0, true, gold, 1.0, s);
    w
}

fn draw_preview(cr: &cairo::Context, w: f64, h: f64, p: &Preview, t: f64) {
    use std::f64::consts::TAU;
    fill_rr(cr, 0.0, 0.0, w, h, 10.0, role("surface-deep"), 1.0);
    text(cr, 14.0, 22.0, 10.0, true, role("text-dim"), 1.0, "PREVIEW");
    let (cx, cy) = ((w - MW) / 2.0, (h - MH) / 2.0 + 12.0);
    let league = leagues().1;
    let league = if league.is_empty() { "Your league".to_string() } else { league };
    let base = Mini { market: true, history: true, mopen: 0.0, hopen: 0.0, glow_m: false, glow_h: false, league: &league, league_glow: 0.0 };
    match p.step {
        // Welcome: the key pulses, then the panel pops up beside the item.
        0 => {
            let ph = (t % 5.0) / 5.0;
            let glow = if ph < 0.3 { 0.5 + 0.5 * (ph / 0.3 * TAU * 1.5).sin().abs() } else { 0.0 };
            draw_keycap(cr, 20.0, 40.0, &p.keys.0, glow);
            let (ix, iy) = (20.0, 100.0);
            fill_rr(cr, ix, iy, 76.0, 120.0, 5.0, (0.16, 0.12, 0.08), 1.0);
            rrect(cr, ix + 0.5, iy + 0.5, 75.0, 119.0, 5.0);
            set(cr, (0.62, 0.48, 0.25), 1.0);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
            text(cr, ix + 10.0, iy + 22.0, 11.0, true, (1.0, 1.0, 0.47), 1.0, "Rare");
            text(cr, ix + 10.0, iy + 38.0, 11.0, true, (1.0, 1.0, 0.47), 1.0, "Boots");
            for i in 0..4 {
                fill_rr(cr, ix + 10.0, iy + 54.0 + i as f64 * 14.0, 56.0 - (i * 9) as f64, 4.0, 2.0, (0.53, 0.53, 1.0), 0.8);
            }
            let a = if ph < 0.36 { 0.0 } else { swell((ph - 0.36) / 0.64, 0.2) };
            faded(cr, a, || mini(cr, (w - MW - 20.0).max(110.0), cy, &base));
        }
        // League: the name at the top of the panel, outlined.
        1 => {
            let g = 0.55 + 0.45 * (t * 2.2).sin();
            mini(cr, cx, cy, &Mini { league_glow: g, ..base });
        }
        // Your keys: price check opens the panel, close shuts it.
        2 => {
            let ph = (t % 4.0) / 4.0;
            let open = ph < 0.5;
            let wp = text_w(cr, 13.0, true, &p.keys.0) + 20.0;
            let wc = text_w(cr, 13.0, true, &p.keys.1) + 20.0;
            let kx = (w - wp - wc - 16.0) / 2.0;
            draw_keycap(cr, kx, 40.0, &p.keys.0, if open { 1.0 } else { 0.0 });
            draw_keycap(cr, kx + wp + 16.0, 40.0, &p.keys.1, if open { 0.0 } else { 1.0 });
            // Pops in as the price key glows; fades out as close glows.
            let a = if open { (ph / 0.08).min(1.0) } else { 1.0 - ((ph - 0.5) / 0.12).clamp(0.0, 1.0) };
            faded(cr, a, || mini(cr, cx, cy + 14.0, &base));
        }
        // Panel: the touched switch's drawer opens and closes on a loop.
        3 => {
            let ph = (t % 4.0) / 4.0;
            let o = swell(ph, 0.25);
            let m = Mini { market: p.show_market, history: p.show_history, ..base };
            // Panel and its drawer sit centred together (the panel shifts to
            // make room), so a drawer never runs off the stage.
            let side = (w - MW - DRAWER) / 2.0;
            // Both switched on: both drawers move together and both buttons
            // wear the gold border (2026-11-22). Drawn smaller to
            // fit the stage with a drawer on each side.
            let both_scaled = |alpha: f64, mo: f64, ho: f64, gm: bool, gh: bool| {
                let k = ((w - 24.0) / (MW + 2.0 * DRAWER)).min(1.0);
                faded(cr, alpha, || {
                    cr.save().ok();
                    cr.translate(w / 2.0, cy + MH / 2.0);
                    cr.scale(k, k);
                    mini(cr, -MW / 2.0, -MH / 2.0, &Mini { mopen: mo, hopen: ho, glow_m: gm, glow_h: gh, ..m });
                    cr.restore().ok();
                });
            };
            match p.touched {
                0 | 1 if p.show_market && p.show_history => both_scaled(1.0, o, o, true, true),
                0 | 1 if p.show_market => mini(cr, side + DRAWER, cy, &Mini { mopen: o, glow_m: true, ..m }),
                0 | 1 if p.show_history => mini(cr, side, cy, &Mini { hopen: o, glow_h: true, ..m }),
                0 | 1 => mini(cr, cx, cy, &m),
                _ => {
                    // Closed and opened again: drawers come back (or not).
                    // Both drawers out is wider than the stage: drawn smaller.
                    let fade = if ph < 0.4 { 1.0 } else if ph < 0.5 { 1.0 - (ph - 0.4) / 0.1 } else if ph < 0.6 { (ph - 0.5) / 0.1 } else { 1.0 };
                    let open = if ph < 0.5 || p.reopen { 1.0 } else { 0.0 };
                    both_scaled(fade, open, open, false, false);
                }
            }
        }
        // Trade account: search slots fill; anonymous runs out and waits.
        4 => {
            let s = t % 10.0;
            let filled = ((s / 0.6).floor() as usize + 1).min(10);
            let rows = [("Anonymous", 5usize, role("text-dim")), ("Logged in", 10, role("gold"))];
            let sx = (w - 290.0) / 2.0;
            for (k, (name, cap, col)) in rows.iter().enumerate() {
                let y = 70.0 + k as f64 * 130.0;
                text(cr, sx, y, 14.0, true, *col, 1.0, name);
                text(cr, sx, y + 18.0, 11.0, false, role("text-dim"), 1.0, "searches before a pause");
                let n = filled.min(*cap);
                for i in 0..10 {
                    let bx = sx + i as f64 * 29.0;
                    let on = i < n;
                    fill_rr(cr, bx, y + 30.0, 24.0, 24.0, 4.0, if on { *col } else { role("track") }, 1.0);
                    if i >= *cap {
                        // Slots anonymous never gets: crossed out faintly.
                        set(cr, role("text-dim"), 0.25);
                        cr.set_line_width(1.0);
                        cr.move_to(bx + 5.0, y + 49.0);
                        cr.line_to(bx + 19.0, y + 35.0);
                        let _ = cr.stroke();
                    }
                }
                if k == 0 {
                    let full_at = 0.6 * (*cap as f64 - 1.0);
                    let label = if s >= full_at {
                        let left = (6.0 - (s - full_at)).ceil().max(0.0);
                        if left > 0.0 { format!("Search   paused, {left:.0}s") } else { "Search   ready".to_string() }
                    } else {
                        "Search".to_string()
                    };
                    fill_rr(cr, sx, y + 64.0, 150.0, 24.0, 5.0, role("surface-raised"), 1.0);
                    text(cr, sx + 10.0, y + 81.0, 12.0, true, if s >= full_at { role("text-dim") } else { role("text") }, 1.0, &label);
                }
            }
        }
        // Notifications: the switched-on notices take turns at the corner.
        5 => {
            let (dx, dy, dw, dh) = (24.0, 44.0, w - 48.0, h - 70.0);
            fill_rr(cr, dx, dy, dw, dh, 8.0, (0.15, 0.15, 0.17), 1.0);
            text(cr, dx + 10.0, dy + 18.0, 10.0, false, (0.5, 0.5, 0.55), 1.0, "your desktop");
            let all = [
                (p.notices.0, "Key bind saved: Ctrl+Alt+D"),
                (p.notices.1, "Your POESESSID stopped working"),
                (p.notices.2, "Divine Orb up 31% this week"),
            ];
            let on: Vec<&str> = all.iter().filter(|a| a.0).map(|a| a.1).collect();
            if on.is_empty() {
                text(cr, dx + 10.0, dy + dh - 14.0, 11.0, false, (0.6, 0.6, 0.65), 1.0, "All off: no notices");
            } else {
                let which = ((t / 3.0) as usize) % on.len();
                let ph = (t % 3.0) / 3.0;
                let nw = 210.0;
                let slide = swell(ph, 0.15);
                let nx = dx + dw - 10.0 - nw * slide;
                cr.save().ok();
                rrect(cr, dx, dy, dw, dh, 8.0);
                cr.clip();
                fill_rr(cr, nx, dy + 14.0, nw, 54.0, 8.0, role("surface-raised"), 1.0);
                rrect(cr, nx + 0.5, dy + 14.5, nw - 1.0, 53.0, 8.0);
                set(cr, role("accent-bright"), 0.8);
                cr.set_line_width(1.0);
                let _ = cr.stroke();
                text(cr, nx + 12.0, dy + 34.0, 11.0, true, role("text"), 1.0, "Exiled Overlay");
                text(cr, nx + 12.0, dy + 54.0, 11.0, false, role("text-dim"), 1.0, on[which]);
                cr.restore().ok();
            }
        }
        // Theme: the panel wears the theme picked, live.
        _ => {
            let o = swell((t % 6.0) / 6.0, 0.2);
            mini(cr, (w - MW - DRAWER) / 2.0, cy, &Mini { hopen: o, ..base });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(step: usize) -> Preview {
        Preview {
            step,
            touched: 1,
            show_market: true,
            show_history: true,
            reopen: true,
            notices: (true, true, false),
            keys: ("Ctrl+Alt+D".into(), "Ctrl+Alt+X".into()),
        }
    }

    #[test]
    fn seven_steps_start_and_finish() {
        assert_eq!(TEXT.len(), 7);
        assert_eq!(TEXT[0].2, "Start");
        assert_eq!(TEXT[6].2, "Finish");
        assert!(TEXT[1..6].iter().all(|t| t.2 == "Next"));
        assert!(TEXT[4].0.contains("Trade account"));
    }

    #[test]
    fn panel_step_caption_follows_the_touched_switch() {
        let mut p = preview(3);
        assert!(p.caption().contains("left edge, History out of the right"), "both on: both sides");
        p.show_market = false;
        assert!(p.caption().contains("History slides out"));
        p.show_history = false;
        p.show_market = true;
        assert!(p.caption().contains("Market slides out"));
        p.show_market = false;
        assert!(p.caption().contains("only checks prices"));
        p.touched = 2;
        assert!(p.caption().contains("come back"));
        p.reopen = false;
        assert!(p.caption().contains("stay shut"));
        // Every step has a caption.
        for s in 0..STEPS {
            assert!(!preview(s).caption().is_empty());
        }
    }

    #[test]
    fn step_three_waits_until_the_keys_work() {
        assert!(keys_done(&KState::Ready));
        assert!(keys_done(&KState::Problem("can't".into())), "a config we can't edit never traps the user");
        assert!(!keys_done(&KState::NeedSetup(true)));
        assert!(!keys_done(&KState::Testing(12, true, false)));
    }

    #[test]
    fn swell_rises_holds_and_falls() {
        assert_eq!(swell(0.0, 0.25), 0.0);
        assert_eq!(swell(0.5, 0.25), 1.0);
        assert!(swell(0.1, 0.25) > 0.0 && swell(0.1, 0.25) < 1.0);
        assert!(swell(0.999, 0.25) < 0.05);
    }

    #[test]
    fn preview_draws_every_step_without_trouble() {
        // Draw each step into an off-screen picture at a few moments.
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 376, 420).unwrap();
        let cr = cairo::Context::new(&surf).unwrap();
        for s in 0..STEPS {
            for t in [0.0, 1.3, 2.9, 4.4, 7.7] {
                let mut p = preview(s);
                draw_preview(&cr, 376.0, 420.0, &p, t);
                p.touched = 2;
                p.notices = (false, false, false);
                draw_preview(&cr, 376.0, 420.0, &p, t);
            }
        }
    }
}
