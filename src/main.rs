mod alerts;
mod app_update;
mod first_install;
mod theme;
mod config;
mod market;
mod watchlist;
mod ui_state;
mod daemon;
mod history;
mod sales;
mod icons;
mod storage;
mod notify;
mod tray;
mod ui_icons;
mod started_notice;
mod keybinds;
mod keybinds_ui;
// Developer commands (--test, --search, --dump-stats, --probe-session,
// --fetch-icons) are built only with the "dev-tools" feature: the program
// users install has none of them (security review item 9, 2026-12-26).
#[cfg(feature = "dev-tools")]
mod session_probe;
mod session;
mod private_files;
mod lists;
mod focus;
mod desktop;
mod kwin;
mod kde_keys;
mod inject;
mod item_text;
mod ninja;
mod panel;
mod panel_item;
mod pipeline;
mod item_parse;
mod monitorsel;
mod stat_map;
mod support_gems;
mod trade;

use anyhow::{Context, Result};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!("exiled-overlay v{VERSION} — Niri-native PoE2 price-check overlay");
    println!();
    println!("USAGE:");
    println!("  exiled-overlay                start the overlay (it can stay open between game sessions; it never starts with the desktop)");
    println!("  exiled-overlay --price-check  trigger a price check on the focused window");
    println!("  exiled-overlay --dismiss      hide the panel");
    println!("  exiled-overlay --refresh-static  refresh GGG's item and stat lists now (they also update by themselves)");
    println!("  exiled-overlay --help         this message");
    #[cfg(feature = "dev-tools")]
    {
        println!();
        println!("DEVELOPER (built with the dev-tools feature):");
        println!("  exiled-overlay --test         parse the clipboard + price a currency item");
        println!("  exiled-overlay --dump-stats   which trade stat each clipboard mod maps to");
        println!("  exiled-overlay --search       one live trade search from the clipboard (spends GGG requests)");
        println!("  exiled-overlay --probe-session  two searches, with and without the POESESSID");
        println!("  exiled-overlay --fetch-icons  fetch any missing currency icons");
    }
}

/// The code after "--confirm" (letters and digits only).
fn confirm_code(args: &[String]) -> Option<String> {
    let i = args.iter().position(|a| a == "--confirm")?;
    let c = args.get(i + 1)?;
    (!c.is_empty() && c.len() <= 32 && c.chars().all(|ch| ch.is_ascii_alphanumeric())).then(|| c.clone())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("--price-check") => {
            // "--confirm <code>": written into a new bind while it waits for
            // its confirm test (Settings → Key binds).
            let cmd = confirm_code(&args).map(|c| format!("check:{c}")).unwrap_or_else(|| "check".into());
            eprintln!("[client] sending '{cmd}' to daemon…");
            daemon::send_command(&cmd)?;
            eprintln!("[client] sent.");
            Ok(())
        }
        Some("--dismiss") => {
            let cmd = confirm_code(&args).map(|c| format!("dismiss:{c}")).unwrap_or_else(|| "dismiss".into());
            eprintln!("[client] sending '{cmd}' to daemon…");
            daemon::send_command(&cmd)?;
            eprintln!("[client] sent.");
            Ok(())
        }
        Some("--refresh-static") => pipeline::run_refresh_static(),
        #[cfg(feature = "dev-tools")]
        Some("--test") => pipeline::run_desktop_test(),
        #[cfg(feature = "dev-tools")]
        Some("--search") => pipeline::run_search(),
        #[cfg(feature = "dev-tools")]
        Some("--dump-stats") => pipeline::run_stats_dump(),
        // POESESSID check: two searches, with and without (see session_probe.rs).
        #[cfg(feature = "dev-tools")]
        Some("--probe-session") => session_probe::run(),
        // Currency icons only (no GGG list refresh): fetch any missing.
        #[cfg(feature = "dev-tools")]
        Some("--fetch-icons") => {
            let (ok, failed) = icons::fetch_missing();
            println!("OK: {ok} icons downloaded ({failed} failed) into {}", icons::dir().display());
            Ok(())
        }
        Some("--help") | Some("-h") => {
            print_help();
            Ok(())
        }
        Some(other) => {
            eprintln!("unknown flag: {other}");
            print_help();
            Ok(())
        }
        None => run_daemon(),
    }
}

/// On the way out: on KDE the overlay's keys stop catching presses, so the
/// game gets Ctrl+Alt+D back while the overlay isn't running.
fn quit_keys() {
    if *desktop::current() == desktop::Desktop::Kde {
        kde_keys::deactivate();
    }
}

/// Marks the running price check finished when dropped (see `checking`).
struct CheckDone(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for CheckDone {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

fn run_daemon() -> Result<()> {
    // The command socket needs the session's private folder: without it,
    // stop here with the reason, before anything else starts.
    let socket = daemon::socket_path()?;
    // Already running (the launcher clicked again): that overlay opens its
    // panel, and this one ends. Never two overlays at once.
    if daemon::already_running() {
        eprintln!("[daemon] already running: asked it to open its panel");
        return Ok(());
    }
    // The settings folder is the user's own (searches, sales, settings,
    // cookie): close what an older version left open to other accounts,
    // and move an old cookie line out of config.toml into its own file.
    if let Some(dir) = config::config_path().parent() {
        let done = private_files::tighten(dir);
        if done != private_files::Tightened::default() {
            eprintln!("[daemon] settings folder closed to other accounts ({} folder(s), {} file(s))", done.folders, done.files);
        }
    }
    match session::move_out_of_config() {
        session::Moved::Nothing => {}
        session::Moved::Moved => eprintln!("[daemon] the session cookie in config.toml moved into its own private file"),
        session::Moved::OldLineRemoved => eprintln!("[daemon] an unused session cookie line removed from config.toml"),
        session::Moved::Failed => eprintln!("[daemon] WARNING: couldn't move the session cookie out of config.toml (left as it was)"),
    }
    let cfg = config::load();
    eprintln!(
        "[daemon] config loaded: league={}, monitor={}",
        cfg.league, cfg.monitor
    );
    gtk4::init().context("GTK init failed — are you running inside a graphical session?")?;
    eprintln!("[daemon] GTK initialized");
    // The overlay's own icons, before any window asks for one.
    ui_icons::install();
    // The System theme follows light/dark switches as they happen.
    theme::follow_desktop_setting();

    // League-survival hardening: schema/staleness drift check at startup.
    // NEVER fatal — gear mapping degrades gracefully with a loud warning,
    // exactly per design rule (warning label, never silence or garbage).
    match crate::stat_map::Catalog::load_default() {
        Ok(cat) => {
            eprintln!("[daemon] stats catalog OK: {} entries", cat.entries.len());
            // T3 shape-drift pass (league-survival): loud warning, never fatal.
            for warn in crate::stat_map::catalog_shape_warnings(&cat) {
                eprintln!("[daemon] WARNING: {warn}");
            }            if let Some(age) = crate::stat_map::Catalog::cache_age_secs() {
                if age > 30 * 24 * 3600 {
                    eprintln!(
                        "[daemon] WARNING: stats catalog is {} days old — run 'exiled-overlay --refresh-static'",
                        age / 86_400
                    );
                }
            }
        }
        Err(e) => eprintln!(
            "[daemon] WARNING: stats catalog unusable ({e:#}) — gear stat mapping degraded. Fix: exiled-overlay --refresh-static"
        ),
    }

    // Currency icons: fetch any missing ones quietly in the background
    // (only the missing ones; nothing at all once they're all cached).
    std::thread::spawn(|| {
        // GGG's mod and name lists: re-checked if over a day old (an
        // unchanged list is ignored). Then any missing currency icons.
        icons::remove_old_half_size_folder();
        lists::refresh_if_stale();
        let (ok, failed) = icons::fetch_missing();
        if ok + failed > 0 {
            eprintln!("[icons] {ok} currency icons downloaded, {failed} failed");
        }
    });

    let panel = panel::Panel::new();
    panel.apply_saved_size(cfg.panel_width, cfg.panel_height);
    panel.apply_saved_results_height(cfg.results_height);
    eprintln!("[daemon] panel constructed");
    // Tray icon (off unless switched on in Settings): its clicks arrive in
    // the main loop below.
    let (tray_tx, tray_rx) = std::sync::mpsc::channel::<tray::TrayAction>();
    tray::init(tray_tx, cfg.tray_icon);
    // Key binds: finish a change left waiting; warn about clashes.
    keybinds_ui::startup();
    // First install guide: shown once (Settings → About shows it again).
    first_install::init(panel.first_install_hooks());
    if !cfg.first_install_done {
        first_install::show();
    } else if keybinds::on_kde() && first_install::keys_missing() {
        // A desktop the keys were never set up on (the guide was finished
        // on Niri, now it's KDE Plasma): the guide's "Your keys" step.
        eprintln!("[keybinds] no keys on {} yet: opening the guide's keys step", keybinds::desktop_name());
        first_install::show_keys_step();
    } else if cfg.show_started_notice {
        // A small "running" window for ~3 s, so a launch is never silent.
        // The guide says it all on a first run.
        started_notice::show(&cfg, &first_install::current_keys().0);
    }
    // The settings file has a problem (its contents are never replaced):
    // say which line, once, at start. Settings → General repeats it.
    if let Some(problem) = config::problem() {
        if cfg.notify_all {
            notify::send("Your settings file has a problem", &problem, Some(notify::SETTINGS_PROBLEM_LINK));
        }
    }
    // Settings → General → Desktop pins a desktop this session isn't:
    // say so once at start (the card there offers the switch back).
    if let Some((picked, found)) = desktop::mismatch() {
        eprintln!("[desktop] pinned to {}, but this session is {}", picked.name(), found.name());
        if cfg.notify_all {
            notify::send(
                &format!("Desktop set to {}", picked.name()),
                &format!("This session looks like {}, so the price-check key may not work. Click to open Settings → General.", found.name()),
                Some(notify::SETTINGS_PROBLEM_LINK),
            );
        }
    }
    let mut last_second = std::time::Instant::now();

    let cache = std::sync::Arc::new(std::sync::Mutex::new(ninja::NinjaCache::new(
        &cfg.league,
        &cfg.category,
    )));

    // Two channels close the loop:
    //   UI → worker  (PanelRequest: Search with current checkbox/bounds state)
    //   worker → UI  (Event: ItemReady / TradeReady / Result / …)
    let (req_tx, req_rx) = std::sync::mpsc::channel::<panel::PanelRequest>();
    let (tx, rx) = std::sync::mpsc::channel::<pipeline::Event>();
    let league_tx = req_tx.clone();
    panel.attach_request_channel(req_tx);
    eprintln!("[daemon] panel request channel attached");

    // E0382 fix: each closure owns its dedicated cfg clone.
    let cfg_disp = cfg.clone();
    let cfg_serve = cfg.clone();

    // Dispatcher: panel Search requests → worker threads → TradeReady events.
    // (The league in the request is echoed state; cfg.league is the authority.)
    {
        let tx_ev = tx.clone();
        let mut cfg_w = cfg_disp;
        let cache_w = cache.clone();
        // One search at a time, enforced HERE as well as on the button: the
        // 2026-11-16 test queued ~9 presses behind a busy search and
        // they all fired once it finished, spending the whole budget.
        let busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        std::thread::spawn(move || {
            while let Ok(req) = req_rx.recv() {
            // League switcher: SetLeague handled BEFORE the
            // per-request clones — cfg_w here is the OUTER authoritative copy.
            // Cache is rebuilt empty-fresh; next lookup refetches the new league.
            if let panel::PanelRequest::SetLeague { league } = &req {
                cfg_w.league = league.clone();
                crate::config::save_league(league);
                {
                    let mut c = cache_w.lock().unwrap();
                    *c = ninja::NinjaCache::new(league, &cfg_w.category);
                }
                eprintln!("[dispatcher] league switched to '{league}' — ninja cache rebuilt");
                let _ = tx_ev.send(pipeline::Event::LeagueSwitched(league.clone()));
                continue;
            }
                let panel::PanelRequest::Search { ui, league } = req else { return; };
                if busy.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    eprintln!("[dispatcher] a search is already running — press ignored");
                    let _ = tx_ev.send(pipeline::Event::Cooldown(2));
                    continue;
                }
                let busy_w = busy.clone();
                let tx_ev = tx_ev.clone();
                let cfg_w = cfg_w.clone();
                let cache_w = cache_w.clone();
                std::thread::spawn(move || {
                    eprintln!(
                        "[search-worker] search: {} ('{}', league {league})",
                        ui.base_type, ui.name
                    );
                    let tx_pace = tx_ev.clone();
                    let on_pace = move |secs: u64| {
                        let _ = tx_pace.send(pipeline::Event::Pacing(secs));
                    };
                    let event = pipeline::run_panel_search(&cfg_w, &cache_w, &ui, &on_pace).map_or_else(
                        |e| {
                            eprintln!("[search-worker] FAILED: {e:#}");
                            if let Some(rl) = e.downcast_ref::<trade::RateLimited>() {
                                pipeline::Event::RateLimited(rl.retry_after_secs)
                            } else if let Some(cd) = e.downcast_ref::<trade::Cooldown>() {
                                pipeline::Event::Cooldown(cd.secs)
                            } else {
                                pipeline::Event::TradeReady(Err(format!("{e:#}")))
                            }
                        },
                        |done| pipeline::Event::TradeReady(Ok(done)),
                    );
                    // Free the slot BEFORE telling the panel, so the very
                    // next press is never mistaken for a duplicate.
                    busy_w.store(false, std::sync::atomic::Ordering::SeqCst);
                    let held = matches!(event, pipeline::Event::Cooldown(_) | pipeline::Event::RateLimited(_));
                    let _ = tx_ev.send(event);
                    // Live countdown until the next press fits — shown
                    // without the user having to press first.
                    if !held {
                        let wait = trade::press_wait(3, 1);
                        if wait > 0 {
                            let _ = tx_ev.send(pipeline::Event::NextSearchIn(wait));
                        }
                    }
                });
            }
        });
    }

    // Middle click on the panel: the same Dismiss as Ctrl+Alt+x.
    {
        let t = tx.clone();
        panel.on_middle_click(move || {
            let _ = t.send(pipeline::Event::Dismiss);
        });
    }
    let tx_listen = tx.clone();
    // League switcher: startup leagues fetch on its own
    // thread — blocking reqwest client, so NEVER on the GTK main loop.
    // Fallback design rule: any failure degrades to the config-pinned league
    // only; the dropdown stays functional, never empty, never broken.
    {
        let tx_lg = tx.clone();
        let cfg_lg = cfg.clone();
        std::thread::spawn(move || match crate::trade::fetch_leagues() {
            Ok(list) => {
                if list.is_empty() {
                    eprintln!(
                        "[leagues] endpoint returned zero poe2 leagues — falling back to config league"
                    );
                    let _ =
                        tx_lg.send(pipeline::Event::LeaguesLoaded(vec![cfg_lg.league.clone()]));
                } else {
                    let _ = tx_lg.send(pipeline::Event::LeaguesLoaded(list));
                }
            }
            Err(e) => {
                eprintln!(
                    "[leagues] fetch failed ({e:#}) — falling back to config league '{}'",
                    cfg_lg.league
                );
                let _ =
                    tx_lg.send(pipeline::Event::LeaguesLoaded(vec![cfg_lg.league.clone()]));
            }
        });
    }

    // One price check at a time (security review 2026-12-26): a held or
    // repeated key must never start copy runs that press keys over each
    // other. A press while one runs is ignored, never queued.
    let checking = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // One handler for the overlay's keys, wherever they come from: the
    // socket (Niri runs `--price-check`) or KDE's shortcut service.
    let handle: std::sync::Arc<dyn Fn(&str) + Send + Sync> = std::sync::Arc::new(move |cmd: &str| {
        // A key change waiting for its confirm test: the price-check key
        // never prices, and a close press carrying the code
        // confirms. A plain close press still just closes.
        let (word, code) = match cmd.split_once(':') {
            Some((w, c)) => (w, Some(c.to_string())),
            None => (cmd, None),
        };
        let waiting = crate::keybinds::pending().is_some() && (word == "check" || (word == "dismiss" && code.is_some()));
        if waiting || (crate::keybinds::recording() && (word == "check" || word == "dismiss")) {
            let _ = tx_listen.send(pipeline::Event::KeybindPress { close: word == "dismiss", code });
            return;
        }
        match word {
            "check" => {
                if checking.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    eprintln!("[daemon] a price check is already running — press ignored");
                    return;
                }
                let done = CheckDone(checking.clone());
                let tx = tx_listen.clone();
                let cache = cache.clone();
                let mut cfg = cfg_serve.clone();
                std::thread::spawn(move || {
                    let _done = done; // frees the slot when this ends, even on a panic
                    // The league can change while the overlay runs: without
                    // this, Open on Trade kept linking to the old one.
                    cfg.league = config::load().league;
                    eprintln!("[worker] price check starting");
                    let _ = tx.send(pipeline::Event::Checking);
                    // The panel holds the keyboard (Settings or the Market
                    // was clicked): hand it back to the game first.
                    if panel::panel_may_have_keys() && focus::front() != focus::Front::Game {
                        eprintln!("[worker] the panel has the keyboard: handing it back to the game");
                        let _ = tx.send(pipeline::Event::ReleaseKeys);
                        focus::wait_for_game(std::time::Duration::from_millis(600));
                    }
                    let event = pipeline::run_price_check(&cfg, cache).unwrap_or_else(|e| {
                        eprintln!("[worker] FAILED: {e:#}");
                        pipeline::Event::Result(Err(format!("{e:#}")))
                    });
                    let _ = tx.send(event);
                });
            }
            "dismiss" => {
                let _ = tx_listen.send(pipeline::Event::Dismiss);
            }
            "open" => {
                let _ = tx_listen.send(pipeline::Event::Open);
            }
            _ => eprintln!("[daemon] unknown command ignored"),
        }
    });
    {
        let h = handle.clone();
        daemon::serve(move |cmd| {
            eprintln!("[daemon] command received over socket: '{cmd}'");
            h(cmd)
        })?;
    }
    eprintln!("[daemon] socket listener bound");
    // KDE Plasma (2026-12-27): the keys are KDE shortcuts. Saved ones go
    // live, and their presses take the same road as Niri's: a key under
    // its confirm test carries the test's code, like Niri's test bind.
    // Listened for on KDE Plasma, detected or pinned (only the overlay's
    // own KDE entry is heard): Settings → General → Desktop can switch
    // to KDE Plasma later in the session.
    if *desktop::current() == desktop::Desktop::Kde {
        kde_keys::activate_saved();
    }
    if desktop::detected() == &desktop::Desktop::Kde || *desktop::current() == desktop::Desktop::Kde {
        let h = handle.clone();
        kde_keys::listen(move |kind| {
            let word = if kind == keybinds::Kind::Close { "dismiss" } else { "check" };
            let cmd = match keybinds::pending() {
                Some(p) if p.both || p.kind == kind => format!("{word}:{}", p.code),
                _ => word.to_string(),
            };
            eprintln!("[keys] KDE: {} pressed", kind.words());
            h(&cmd);
        });
    }

    let mut cfg_ui = cfg.clone();
    // A price check started at this moment and nothing is on screen for it
    // yet. "checking…" shows only if the answer takes longer than
    // CHECKING_DELAY: a quick answer opens the panel once, at its real
    // size, instead of a small "checking…" box that then jerks down to
    // the item's size (2026-11-20).
    let mut checking_since: Option<std::time::Instant> = None;
    // Market alerts' background checker (`alerts.rs`): looked at every few
    // seconds; it only fetches when alerts are on, something is starred,
    // and the slow pace allows. The fetch runs off the main thread.
    let mut alert_checker = alerts::Checker::default();
    let mut alert_looked = std::time::Instant::now();
    // Sales notices' background (`sales::Watcher`, 2026-12-21):
    // looked at every 20 seconds; asks GGG only with the switch on, a
    // POESESSID, and the game closed. The check runs off the main thread.
    let mut sales_watch = sales::Watcher::default();
    let mut sales_looked: Option<std::time::Instant> = None;
    let (sales_tx, sales_rx) = std::sync::mpsc::channel::<(sales::Due, String, Result<sales::Checked, trade::SalesFail>)>();
    let (alert_tx, alert_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    // A newer Exiled Overlay? Asked at start and once a day, off the main
    // thread (`app_update.rs`).
    let (update_tx, update_rx) = std::sync::mpsc::channel::<()>();
    let ask_update = move || {
        let tx = update_tx.clone();
        std::thread::spawn(move || {
            app_update::check();
            let _ = tx.send(());
        });
    };
    ask_update();
    let mut update_asked = std::time::Instant::now();
    const CHECKING_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        panel.tick_rate_limited();
        // "Change keys…" in the guide: Key binds opens once it's closed.
        // Finished (2026-11-22): the panel opens by itself, the
        // only time it ever does. With "Change keys…" it opens on Key binds.
        let open_panel = first_install::take_open_panel();
        if first_install::take_open_keybinds() {
            panel.open_settings_at("Key binds");
        } else if open_panel {
            panel.open_from_tray(false);
        }
        if checking_since.is_some_and(|t| t.elapsed() >= CHECKING_DELAY) {
            checking_since = None;
            panel.show_message("checking…");
        }
        // Key binds: the page's requests, notification clicks, countdown.
        for r in keybinds_ui::take_requests() {
            match r {
                keybinds_ui::Req::OpenKeybinds => panel.open_settings_at("Key binds"),
                keybinds_ui::Req::Hide => panel.hide(),
                keybinds_ui::Req::SetupOpened => {
                    panel.show_message("✓ Your price-check key works. Now press your close key.");
                }
            }
        }
        if alert_looked.elapsed() >= std::time::Duration::from_secs(5) {
            alert_looked = std::time::Instant::now();
            let cfg = config::load();
            let allowed = notify::allowed(&cfg, notify::Kind::MarketAlerts);
            if !allowed {
                alert_checker.reset();
            }
            if alert_checker.due(allowed, !market::load_watch().is_empty(), alerts::every(&cfg)) {
                alert_checker.started();
                let tx = alert_tx.clone();
                std::thread::spawn(move || {
                    // Reuse the Market's numbers when they're fresh enough.
                    let r = if market::is_stale() { market::refresh_now().map_err(|e| format!("{e:#}")) } else { Ok(()) };
                    let _ = tx.send(r);
                });
            }
        }
        while let Ok(r) = alert_rx.try_recv() {
            alert_checker.finished();
            let cfg = config::load();
            match (r, ninja::market_snapshot()) {
                (Err(e), _) => eprintln!("[alerts] poe.ninja check failed: {e}"),
                (Ok(()), Some(snap)) if snap.league == cfg.league => {
                    let mut seen = ui_state::load().market_alerted;
                    let pct = cfg.market_alert_pct.unwrap_or(25) as f64;
                    let list = alerts::due(&snap.rows, &market::load_watch(), pct, market::PriceUnit::from_config(&cfg), &mut seen);
                    eprintln!("[alerts] checked poe.ninja: {} alert(s)", list.len());
                    for a in &list {
                        // The item's own picture (2026-12-27: the orb).
                        let picture = icons::currency_icon(&a.id).map(|(p, _)| p);
                        notify::send_as_pictured(notify::Kind::MarketAlerts, &a.summary, &a.body, Some(&notify::market_link(&a.name)), picture.as_deref());
                    }
                    ui_state::update(|st| st.market_alerted = seen);
                }
                _ => eprintln!("[alerts] no market numbers for this league yet"),
            }
        }
        if sales_looked.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(20)) {
            sales_looked = Some(std::time::Instant::now());
            let cfg = config::load();
            let on = notify::allowed(&cfg, notify::Kind::Sales) && session::present(&cfg);
            // Only look for the game when it matters (a /proc walk).
            let game = on && sales::game_running();
            let age = sales::Store::load().checked.get(&cfg.league).map(|t| history::now_utc() - t);
            let b = trade::sales_budget();
            let can_send = b.wait_s == 0 && b.left.is_none_or(|l| l > 0);
            if let Some(due) = sales_watch.look(on, game, age, can_send) {
                let (tx, league) = (sales_tx.clone(), cfg.league.clone());
                std::thread::spawn(move || {
                    let r = sales::check(&league);
                    let _ = tx.send((due, league, r));
                });
            }
        }
        while let Ok((due, league, r)) = sales_rx.try_recv() {
            sales_watch.finished();
            match r {
                Err(e) => eprintln!("[sales] background check failed: {e:?}"),
                Ok(c) => {
                    eprintln!("[sales] background check ({due:?}): {} new", c.new.len());
                    // Quiet after playing (seen in game); silent the first
                    // time a league is checked (old news); one notice for
                    // many sales.
                    if due == sales::Due::Tell && !c.first && !c.new.is_empty() && config::load().league == league {
                        let name = |id: &str| icons::currency_icon(id).map(|(_, n)| n).unwrap_or_else(|| id.to_string());
                        let (summary, body) = sales::notice(&c.new, name);
                        notify::send_as(notify::Kind::Sales, &summary, &body, Some(notify::SALES_LINK));
                    }
                    panel.refresh_sales();
                }
            }
        }
        if update_asked.elapsed() >= app_update::EVERY {
            update_asked = std::time::Instant::now();
            ask_update();
        }
        if update_rx.try_recv().is_ok() {
            app_update::notify_once();
            panel.mark_update();
        }
        for link in notify::take_clicked() {
            if let Some(name) = notify::market_item(&link) {
                // A Market alert: the panel opens (even when closed) with
                // the Market showing that item (2026-11-22).
                panel.open_market_item(name);
            } else if link == notify::SALES_LINK {
                panel.open_sales();
            } else if link == notify::MARKET_LINK {
                panel.open_market();
            } else if link == app_update::LINK {
                panel.open_settings_at("Updates");
            } else if link == "overlay:keybinds" {
                panel.open_settings_at("Key binds");
            } else if link == "overlay:trade-account" {
                panel.open_settings_at("Trade account");
            } else if link == notify::SETTINGS_PROBLEM_LINK {
                panel.open_settings_at("General");
            }
        }
        // The session cookie stopped working: say so once.
        if session::take_not_accepted_news() {
            notify::send_as(
                notify::Kind::TradeAccount,
                "Your POESESSID stopped working",
                "GGG now treats your searches as anonymous (normal limits). Paste a fresh cookie in Settings → Trade account.",
                Some("overlay:trade-account"),
            );
        }
        if last_second.elapsed() >= std::time::Duration::from_secs(1) {
            last_second = std::time::Instant::now();
            keybinds_ui::tick(panel.is_visible());
        }
        while let Ok(a) = tray_rx.try_recv() {
            match a {
                tray::TrayAction::Open => panel.open_from_tray(false),
                tray::TrayAction::Settings => panel.open_from_tray(true),
                tray::TrayAction::Quit => {
                    eprintln!("[daemon] quit from the tray");
                    quit_keys();
                    std::process::exit(0);
                }
            }
        }
        while let Ok(event) = rx.try_recv() {
            eprintln!("[main-loop] event: {}", event_name(&event));
            // Anything that answers the price check (or dismisses it)
            // replaces the pending "checking…".
            if matches!(
                event,
                pipeline::Event::Result(_)
                    | pipeline::Event::Priced { .. }
                    | pipeline::Event::NinjaMiss { .. }
                    | pipeline::Event::ItemReady(_)
                    | pipeline::Event::Dismiss
            ) {
                checking_since = None;
            }
            match event {
                pipeline::Event::LeagueSwitched(league) => {
                    cfg_ui.league = league.clone();
                    panel.apply_league(&league);
                }
                pipeline::Event::LeaguesLoaded(list) => {
                    // The saved league ended: move to the new one of the
                    // same kind, and say so on the panel.
                    // A brand-new user starts in "Standard" only because the
                    // starter settings say so: they begin in the new league,
                    // and the guide lets them pick another.
                    let new_user = !config::load().first_install_done;
                    let parked = new_user || ui_state::load().league_parked;
                    if let Some(to) = trade::next_league(&cfg_ui.league, parked, &list) {
                        let from = std::mem::replace(&mut cfg_ui.league, to.clone());
                        eprintln!("[leagues] '{from}' -> '{to}'");
                        ui_state::update(|st| st.league_parked = trade::is_permanent_league(&to));
                        let _ = league_tx.send(panel::PanelRequest::SetLeague { league: to.clone() });
                        // A new user never picked a league: no notice.
                        if !new_user {
                            panel.note_league_change(&from, &to);
                        }
                    }
                    panel.set_leagues(&list, &cfg_ui.league);
                }
                pipeline::Event::Dismiss => {
                    panel.hide();
                }
                pipeline::Event::Open => {
                    panel.open_from_tray(false);
                }
                pipeline::Event::KeybindPress { close, code } => {
                    keybinds_ui::on_press(close, code.as_deref());
                }
                pipeline::Event::RateLimited(secs) => {
                    panel.begin_rate_limited(secs);
                    panel.search_finished();
                }
                pipeline::Event::Pacing(secs) => {
                    panel.search_pacing(secs);
                }
                pipeline::Event::Cooldown(secs) => {
                    panel.begin_cooldown(secs, true);
                    panel.search_finished();
                }
                pipeline::Event::NextSearchIn(secs) => {
                    panel.begin_cooldown(secs, false);
                }
                pipeline::Event::ReleaseKeys => panel.release_keys_for_check(),
                pipeline::Event::Checking => {
                    // Read fresh each time: Settings → General can change it.
                    panel.check_started();
                    panel.reanchor(&crate::config::load().monitor);
                    checking_since = Some(std::time::Instant::now());
                }
                pipeline::Event::Result(res) => match res {
                    Ok(markup) => panel.show_message(&markup),
                    Err(msg) => panel.show_message(&panel::error_markup(&msg)),
                },
                pipeline::Event::Priced { lines, icon } => {
                    panel.show_info(&lines, icon.as_deref());
                }
                pipeline::Event::NinjaMiss { lines, url, icon } => {
                    panel.show_info(&lines, icon.as_deref());
                    panel.offer_trade(&url);
                }
                pipeline::Event::ItemReady(res) => match res {
                    Ok(ui) => panel.show_item(ui, &cfg_ui.league),
                    Err(msg) => panel.show_message(&panel::error_markup(&msg)),
                },
                pipeline::Event::TradeReady(res) => match { panel.search_finished(); res } {
                    Ok(done) => {
                        panel.set_trade_url(Some(done.url.clone()));
                        if let Some(p) = &done.icon {
                            panel.set_title_icon(Some(p));
                        }
                        panel.show_results(&done.comps, done.total, done.rung, done.instant);
                    }
                    Err(msg) => {
                        panel.set_trade_url(None);
                        panel.show_search_error(&msg);
                    }
                },
            }
        }
        gtk4::glib::ControlFlow::Continue
    });

    println!(
        "exiled-overlay v{VERSION} daemon running (socket: {})",
        socket.display()
    );
    gtk4::glib::MainLoop::new(None, false).run();
    Ok(())
}

fn event_name(e: &pipeline::Event) -> &'static str {
    match e {
        pipeline::Event::Checking => "Checking",
        pipeline::Event::ReleaseKeys => "ReleaseKeys",
        pipeline::Event::Result(_) => "Result",
        pipeline::Event::NinjaMiss { .. } => "NinjaMiss",
        pipeline::Event::Priced { .. } => "Priced",
        pipeline::Event::ItemReady(_) => "ItemReady",
        pipeline::Event::TradeReady(_) => "TradeReady",
        pipeline::Event::Dismiss => "Dismiss",
        pipeline::Event::Open => "Open",
        pipeline::Event::KeybindPress { .. } => "KeybindPress",
        pipeline::Event::Pacing(_) => "Pacing",
        pipeline::Event::LeagueSwitched(_) => "LeagueSwitched",
        pipeline::Event::LeaguesLoaded(_) => "LeaguesLoaded",
        pipeline::Event::RateLimited(_) => "RateLimited",
        pipeline::Event::Cooldown(_) => "Cooldown",
        pipeline::Event::NextSearchIn(_) => "NextSearchIn",
    }
}
