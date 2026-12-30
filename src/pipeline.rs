use crate::item_parse;
use crate::stat_map;
// The heart: trigger → inject → clipboard → parse → route → panel/events.

use crate::panel_item::{self as pitem, ItemUi, Rates};
use crate::{config::Config, inject, item_text, ninja};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub enum Event {
    Checking,
    /// The price check needs the keyboard back from the panel (main
    /// thread: `Panel::release_keys_for_check`).
    ReleaseKeys,
    /// Currency-path result (classic one-line markup).
    Result(Result<String, String>),
    /// A message plus an Open-on-Trade link searching the exact name:
    /// currency poe.ninja has no price for, and cut support gems (shown
    /// with their uncut gem's price). Nothing is sent to GGG from the
    /// overlay (2026-11-16).
    NinjaMiss { lines: Vec<InfoLine>, url: String, icon: Option<std::path::PathBuf> },
    /// A poe.ninja price, with the item's icon when there is one
    /// (`icons::icon_for`; 2026-11-18).
    Priced { lines: Vec<InfoLine>, icon: Option<std::path::PathBuf> },
    /// Gear-path: parsed + stat-mapped item, ready for the interactive panel.
    ItemReady(Result<ItemUi, String>),
    /// Panel-initiated search finished: comp shelf + deep link.
    TradeReady(Result<TradeDone, String>),
    /// League switched via the panel dropdown.
    LeagueSwitched(String),
    /// Live league list arrived from the GGG endpoint.
    LeaguesLoaded(Vec<String>),
    /// Rate limit hit (429): seconds to wait, straight from the server
    /// (Retry-After / state-penalty corroboration). The panel grays
    /// Search and ticks down; the limiter enforces server truth.
    RateLimited(u64),
    /// The overlay itself held a Search back so no window loses its spare
    /// slot (nothing was sent). Seconds until a whole press fits.
    Cooldown(u64),
    /// The relax ladder is waiting out the logged-in search gap: seconds.
    Pacing(u64),
    /// Sent after every search: seconds until a whole next press fits
    /// (only when > 0). The button shows the live countdown straight away,
    /// so the user never has to press to find out (2026-11-16).
    NextSearchIn(u64),
    Dismiss,
    /// The overlay was started again (the app launcher, a second click)
    /// while already running: show the panel instead of a second overlay.
    Open,
    /// One of the overlay's keys was pressed while a key change waits for
    /// its confirm test (keybinds_ui::on_press). `code`: the confirm code
    /// the new bind carries (None from any other bind).
    KeybindPress { close: bool, code: Option<String> },
}

/// Fully processed search results for the panel.
pub struct TradeDone {
    /// The prices are instant-buyout listings only (white items).
    pub instant: bool,
    /// The item's gear icon, newly saved from these results (first search
    /// of this base or unique only).
    pub icon: Option<std::path::PathBuf>,
    pub comps: Vec<pitem::CompRow>,
    pub total: u64,
    pub rung: pitem::RelaxRung,
    pub url: String,
}

pub fn run_price_check(cfg: &Config, cache: Arc<Mutex<ninja::NinjaCache>>) -> Result<Event> {
    let before = item_text::read_clipboard().ok();
    // Security review 2026-12-26: keys go only to the game. Asked right
    // before each press (after the key-release wait), never assumed.
    crate::focus::require_game()?;
    let mut keys = inject::CopyKeys::new(crate::config::load().inject_delay_ms)
        .context("making the keyboard that presses the copy keys")?;
    crate::focus::require_game()?;
    keys.advanced_copy().context("injecting Ctrl+Alt+C (advanced copy) into the focused window")?;
    let text = match new_clipboard(before.as_deref()) {
        Some(text) => {
            eprintln!("[copy] advanced copy brought {}", item_name(&text));
            Some(text)
        }
        None => {
            eprintln!("[copy] advanced copy brought nothing new: trying plain Ctrl+C");
            // Nothing new: the game may have ignored Ctrl+Alt+C (some
            // currency in the inventory), or it copied the same item again.
            // Plain Ctrl+C settles it (see `inject::CopyKeys`).
            // Plain Ctrl+C stops programs in a terminal: the game again.
            crate::focus::require_game()?;
            keys.plain_copy().context("injecting Ctrl+C (plain copy) into the focused window")?;
            let plain = new_clipboard(None);
            match &plain {
                Some(t) => eprintln!("[copy] plain copy brought {}", item_name(t)),
                None => eprintln!("[copy] plain copy brought nothing either"),
            }
            let chosen = after_fallback(before, plain);
            if let Some(t) = &chosen {
                eprintln!("[copy] pricing {}", item_name(t));
            }
            chosen
        }
    };
    drop(keys);
    let text = match text {
        Some(t) => t,
        None => item_text::read_clipboard().context("reading clipboard")?,
    };
    check_event(cfg, cache, text)
}

/// The item's name for the log (the line after "Rarity:"; an item name,
/// never a player's).
fn item_name(text: &str) -> String {
    let mut lines = text.lines().map(str::trim);
    lines.by_ref().find(|l| l.starts_with("Rarity:"));
    lines.next().filter(|l| *l != "--------").unwrap_or("an unnamed item").to_string()
}

/// How long to wait for the game's copy to reach the clipboard. It lands
/// in well under 0.1 s (logged 2026-12-19); 0.4 s leaves room for a slow
/// frame.
const COPY_WAIT: std::time::Duration = std::time::Duration::from_millis(400);

/// Watch the clipboard for up to `COPY_WAIT` for text that differs from
/// `before` (None: any text counts).
fn new_clipboard(before: Option<&str>) -> Option<String> {
    let until = std::time::Instant::now() + COPY_WAIT;
    loop {
        if let Ok(now) = item_text::read_clipboard() {
            if item_text::is_item_text(&now) && Some(now.as_str()) != before {
                return Some(now);
            }
        }
        if std::time::Instant::now() >= until {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// After the plain-copy fallback: what to price. The same item as before
/// keeps the earlier copy (it may be the advanced one, with Prefix/Suffix
/// labels the plain copy lacks: pricing a gear item twice in a row).
fn after_fallback(before: Option<String>, plain: Option<String>) -> Option<String> {
    match (before, plain) {
        (Some(b), Some(p)) if item_text::same_item(&b, &p) => Some(b),
        (_, Some(p)) => Some(p),
        (b, None) => b,
    }
}

/// What the panel says when GGG's mod list can't be had (2026-12-26).
/// (" — " puts the advice on a second line: `panel::error_markup`.)
const NO_ITEM_DATA: &str = "No connection, can't fetch item data yet — check your internet, then press the key again.";
const ITEM_DATA_UNREADABLE: &str =
    "GGG's item data downloaded but couldn't be read, so gear can't be priced yet — try Settings → Updates → Update now later.";

/// GGG's mod list for a gear check. Missing or damaged (a first start with
/// no connection): fetch it now and try once more, instead of waiting for
/// a restart or Update now. If it still can't be had, a plain reason.
fn catalog_or_fetch<T>(load: impl Fn() -> Result<T>, fetch: impl FnOnce() -> Result<()>) -> Result<T> {
    let first = match load() {
        Ok(c) => return Ok(c),
        Err(e) => e,
    };
    eprintln!("[lists] mod list unusable ({first:#}): fetching it now");
    if let Err(e) = fetch() {
        eprintln!("[lists] mod list: couldn't fetch ({e:#})");
        anyhow::bail!(NO_ITEM_DATA);
    }
    load().map_err(|e| {
        eprintln!("[lists] mod list fetched but unreadable ({e:#})");
        anyhow::anyhow!(ITEM_DATA_UNREADABLE)
    })
}

/// Parse clipboard → route currency vs gear → build the UI event.
fn check_event(cfg: &Config, cache: Arc<Mutex<ninja::NinjaCache>>, text: String) -> Result<Event> {
    if !item_text::is_item_text(&text) {
        anyhow::bail!("clipboard does not contain item text — hover an item in the game first, then price-check");
    }

    // Freshness serves BOTH paths: currency prices now, conversion rates later.
    // A failure (poe.ninja down, no network, nothing cached yet) does not end
    // the check: poe.ninja items still get the Open-on-Trade fallback below.
    let ninja_down = {
        let mut c = cache.lock().unwrap();
        c.ensure_fresh(std::time::Duration::from_secs(crate::config::load().refresh_minutes.max(1) * 60))
            .context("fetching poe.ninja data")
            .err()
    };
    // The default fallback for anything poe.ninja should price but can't
    // (2026-11-16: "that should also be our default fall back"):
    // a plain note plus the Open on Trade button, exact-name link, no API.
    let miss = |name: &str| Event::NinjaMiss {
        lines: ninja_miss_markup(name, ninja_down.is_some()),
        url: pitem::type_only_url(&cfg.league, name),
        icon: crate::icons::icon_for(name),
    };
    let priced = |name: &str, info: &ninja::PriceInfo| Event::Priced {
        lines: format_price(name, info),
        icon: crate::icons::icon_for(name),
    };

    // Look a name up; if it's unknown, fetch the lists afresh once and try
    // again (cooldown inside refetch_on_miss).
    let find = |name: &str| {
        let mut c = cache.lock().unwrap();
        c.lookup(name).or_else(|| if c.refetch_on_miss(name) { c.lookup(name) } else { None })
    };

    // The currency router first: extract_currency_name recognizes currency clips.
    let known = cache.lock().unwrap().known_names();
    if let Some(name) = item_text::extract_currency_name(&text, &known) {
        let info = find(&name);
        return Ok(match info {
            Some(info) => priced(&name, &info),
            None => miss(&name),
        });
    }

    // White items poe.ninja prices (fragments, reliquary keys, splinters —
    // farmed to sell) go to poe.ninja, not the trade search. Fragment and
    // key classes are never gear: a miss there takes the fallback too.
    if let Some(name) = item_text::normal_item_name(&text) {
        if let Some(info) = cache.lock().unwrap().lookup(&name) {
            return Ok(priced(&name, &info));
        }
        if item_text::is_ninja_only_class(&text) || cache.lock().unwrap().is_exchange_name(&name) {
            // A fragment we don't know yet: re-fetch once, then fall back.
            return Ok(match find(&name) {
                Some(info) => priced(&name, &info),
                None => miss(&name),
            });
        }
    }

    // Support gems (real pastes 2026-11-16, "Item Class: Support Gems",
    // "Rarity: Gem"): lineage supports are on poe.ninja; ordinary ones are
    // not, so they open the panel to search their exact name on Search
    // press (no rows — a support gem has no level or quality to filter).
    if let Some(name) = item_text::support_gem_name(&text) {
        // Lineage supports drop as they are: poe.ninja prices them (with
        // the fetch-again step if unknown, then the usual fallback).
        if crate::support_gems::is_lineage(&text, &name) {
            return Ok(match find(&name) {
                Some(info) => priced(&name, &info),
                None => miss(&name),
            });
        }
        // Cut supports: show the uncut gem they're cut from, priced, plus
        // Open on Trade for the cut gem's own listings (2026-11-16). No verdict — players compare and learn.
        if let Some(level) = crate::support_gems::uncut_level(&name) {
            let uncut = crate::support_gems::uncut_name(level);
            let price = cache.lock().unwrap().lookup(&uncut);
            return Ok(Event::NinjaMiss {
                lines: cut_support_markup(&name, &uncut, price.as_ref(), ninja_down.is_some()),
                url: pitem::type_only_url(&cfg.league, &name),
                // The uncut gem it's cut from (the price shown is that gem's).
                icon: crate::icons::icon_for(&uncut),
            });
        }
        // Not in the table (new in a patch): exact-name trade panel.
        if ninja_down.is_none() {
            return Ok(Event::ItemReady(Ok(ItemUi::name_only(&name, "Gem", "Support Gems"))));
        }
    }

    // Gear needs poe.ninja's rates to convert prices: without them, stop
    // with the real reason.
    if let Some(e) = ninja_down {
        return Err(e);
    }

    // Gear path: full parse + stat mapping.
    let item = item_parse::parse_item_text(&text)
        .with_context(|| "clipboard is not parseable item text")?;
    let catalog = catalog_or_fetch(stat_map::Catalog::load_default, crate::lists::mods_now)?;
    let mut ui = ItemUi::build(&item, &catalog);
    // A line the mod list doesn't know: maybe GGG added it since the list
    // was saved. Fetch it again (at most hourly) and match once more if it
    // really changed (2026-11-18: no terminal needed).
    if ui.unmapped() > 0 && crate::lists::refresh_on_unknown_mod() {
        if let Ok(fresh) = stat_map::Catalog::load_default() {
            ui = ItemUi::build(&item, &fresh);
        }
    }
    // A class with no known category: maybe GGG added it since the list was
    // saved (at most hourly; the search reads the fresh list by itself).
    if crate::panel_item::class_is_unknown(&ui) {
        crate::lists::refresh_on_unknown_class();
    }
    Ok(Event::ItemReady(Ok(ui)))
}

/// Panel-initiated search with the ratified auto-relax ladder.
/// Runs on a worker thread; the UI receives the outcome as Event::TradeReady.
/// Ladder: your filters → bounds dropped → base type only → honest empty shelf.
pub fn run_panel_search(
    cfg: &Config,
    cache: &Arc<Mutex<ninja::NinjaCache>>,
    ui: &ItemUi,
    on_pace: &dyn Fn(u64),
) -> Result<TradeDone> {
    let rates = rates_from_cache(&cache.lock().unwrap());

    let unique = ui.rarity.eq_ignore_ascii_case("unique");
    // Zero mapped filters = base-type search; skip the redundant upper rungs.
    let mut rung = if ui.mapped_enabled() == 0 {
        pitem::RelaxRung::BaseTypeOnly
    } else {
        pitem::RelaxRung::UserFilters
    };

    // Budget first (2026-11-16: user experience first). Before
    // anything is sent, the WHOLE press must fit — worst case every relax
    // rung (3 searches) plus one fetch — with a spare slot left in every
    // window. If it doesn't, nothing goes out and the panel counts down.
    // White items: one more search if instant buyout has too few.
    let mut status = pitem::search_status(ui);
    let instant_first = status == crate::trade::INSTANT_STATUS;
    // Loosening turned off (Settings → Price check): one search per press.
    // Read fresh, so the switch works without a restart.
    let relax = crate::config::load().relax_search;
    let ladder = if rung == pitem::RelaxRung::BaseTypeOnly || !relax { 1 } else { 3 };
    let worst_searches = ladder + u32::from(instant_first);
    let wait = crate::trade::press_wait(worst_searches, 1);
    if wait > 0 {
        eprintln!("[search] held back {wait}s so no rate-limit window loses its spare slot");
        return Err(crate::trade::Cooldown { secs: wait }.into());
    }

    let mut client = crate::trade::TradeClient::new(crate::session::cookie().as_deref())
        .context("building trade client")?;
    // 2e: deep link ships the USER's chosen filters, always.
    // Built before the ladder runs so relaxation never bleaches the link.
    let mut url = pitem::site_url(&cfg.league, ui);

    loop {
        // Logged in: searches keep 3 s apart (trade::LOGGED_IN_GAP_S). A
        // relaxing step waits out the gap, and the panel shows the wait
        // (never a silent sleep). Anonymous: always zero.
        let gap = crate::trade::search_gap_remaining();
        if !gap.is_zero() {
            on_pace(gap.as_secs_f64().ceil() as u64);
            std::thread::sleep(gap);
        }
        let (item_type, category) = pitem::search_scope(ui, rung);
        let spec = crate::trade::SearchSpec {
            league: cfg.league.clone(),
            status,
            name: if unique { Some(ui.name.clone()) } else { None },
            item_type,
            category,
            rarity: pitem::rarity_filter(&ui.rarity),
            stats: pitem::stats_at_rung(ui, rung),
            props: pitem::props_at_rung(ui, rung),
        };
        eprintln!(
            "[search] rung {rung:?} with {} stat + {} property filters",
            spec.stats.len(),
            spec.props.len()
        );
        let outcome = client.search(&spec).context("trade search request failed")?;

        if status == crate::trade::INSTANT_STATUS && outcome.total < crate::trade::MIN_INSTANT {
            // Too few to go by: the same search over both kinds, once, and
            // both kinds from here on. The link follows.
            eprintln!("[search] only {} instant buyouts — searching both kinds", outcome.total);
            status = crate::trade::SEARCH_STATUS;
            url = pitem::site_url_for(&cfg.league, ui, status);
            continue;
        }
        let instant = status == crate::trade::INSTANT_STATUS;

        if !outcome.hashes.is_empty() {
            let take: Vec<String> = outcome.hashes.iter().take(10).cloned().collect();
            let listings = client.fetch(&take, &outcome.id).context("fetching listings")?;
            let comps = pitem::process_listings(&listings, &rates);
            // Gear icon (2026-11-18): saved from these results the
            // first time this base / unique is searched. No trade request —
            // one small picture from GGG's image server, shrunk to half.
            let mut icon = None;
            // Settings → Storage can switch picture downloads off entirely.
            let fetch_pictures = !crate::config::load().skip_item_pictures;
            if fetch_pictures && crate::icons::gear_icon(&ui.rarity, &ui.name, &ui.base_type).is_none() {
                let uname = ui.rarity.eq_ignore_ascii_case("unique").then_some(ui.name.as_str());
                if let Some(link) = listings.iter().find_map(|l| l.icon_link(&ui.base_type, uname)) {
                    match crate::icons::save_gear_icon(&ui.rarity, &ui.name, &ui.base_type, link) {
                        Ok(p) => icon = Some(p),
                        Err(e) => eprintln!("[icons] gear icon not saved: {e:#}"),
                    }
                }
            }
            // Every other listing's picture too, in the background (2026-11-18): a rare's category search shows other bases, and
            // each one learned now shows at once the next time. Only bases
            // not saved yet; never removed.
            let mut learn: Vec<(String, String, String, String)> = Vec::new();
            for (r, n, b, link) in listings.iter().filter_map(|l| l.icon_parts()) {
                let key = crate::icons::gear_key(r, n, b);
                if key.is_some()
                    && crate::icons::gear_icon(r, n, b).is_none()
                    && !learn.iter().any(|(r2, n2, b2, _)| crate::icons::gear_key(r2, n2, b2) == key)
                {
                    learn.push((r.to_string(), n.to_string(), b.to_string(), link.to_string()));
                }
            }
            if fetch_pictures && !learn.is_empty() {
                std::thread::spawn(move || {
                    for (r, n, b, link) in learn {
                        let _ = crate::icons::save_gear_icon(&r, &n, &b, &link);
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                });
            }
            return Ok(TradeDone { instant, icon, comps, total: outcome.total, rung, url });
        }

        match pitem::next_rung(ui, rung).filter(|_| relax) {
            Some(next) => {
                eprintln!("[search] zero results — relaxing to {next:?}");
                rung = next;
            }
            None => {
                eprintln!("[search] zero results at {rung:?} — honest empty shelf");
                return Ok(TradeDone { instant, icon: None, comps: Vec::new(), total: outcome.total, rung, url });
            }
        }
    }
}

/// Build the divine-conversion table from the ninja cache.
/// ninja stores primary_value = DIVINES PER UNIT of the currency
/// (verified against refresh: exalted worth 0.005 div shows 0.005),
/// so units-per-divine — what Rates expects — is the reciprocal 1/pv.
/// Keys are lowercase; short aliases added so trade's token style matches.
pub fn rates_from_cache(cache: &ninja::NinjaCache) -> Rates {
    let mut per_divine: HashMap<String, f64> = HashMap::new();
    per_divine.insert("divine".to_string(), 1.0);
    per_divine.insert("divine orb".to_string(), 1.0);
    for name in cache.known_names() {
        let Some(info) = cache.lookup(&name) else { continue };
        // Only prices in divines: a new league can be counted in exalted
        // with no divine rate yet (`NinjaCache::count_in_divines`).
        if info.primary_value <= 0.0 || info.primary != "divine" {
            continue; // free/unlisted currencies must not poison the table
        }
        let units_per_divine = 1.0 / info.primary_value;
        let key = name.trim().to_lowercase();
        per_divine.insert(key.clone(), units_per_divine);
        if let Some(short) = key.strip_suffix(" orb") {
            per_divine.insert(short.to_string(), units_per_divine);
        }
        if key == "mirror of kalandra" {
            per_divine.insert("mirror".to_string(), units_per_divine);
        }
    }
    // Listings name the currency by the trade site's short name, which is
    // poe.ninja's id ("chance", not "Orb of Chance"). Without these a belt
    // at 1 Orb of Chance had no value and sorted as if it cost 1 divine
    // (found 2026-12-21).
    for (id, info) in cache.prices_by_id() {
        if info.primary_value > 0.0 && info.primary == "divine" {
            per_divine.entry(id.to_lowercase()).or_insert(1.0 / info.primary_value);
        }
    }
    Rates { per_divine }
}

// ------------------------------------------------------ legacy CLI arms --
// Developer commands: built only with the "dev-tools" feature (see main.rs).

/// Desktop mode (`--test`): same pipeline minus the injection step.
#[cfg(feature = "dev-tools")]
pub fn run_desktop_test() -> Result<()> {
    if let Ok(text) = item_text::read_clipboard() {
        if let Some(item) = item_parse::parse_item_text(&text) {
            println!("=== PARSED ITEM ===");
            println!("{item:#?}");
        } else {
            println!("=== PARSE FAILED === clipboard text is not item-like");
        }
    } else {
        println!("=== CLIPBOARD UNREADABLE ===");
    }

    let cfg = crate::config::load();
    let cache = Arc::new(Mutex::new(ninja::NinjaCache::new(&cfg.league, &cfg.category)));
    {
        let mut c = cache.lock().unwrap();
        c.ensure_fresh(std::time::Duration::from_secs(crate::config::load().refresh_minutes.max(1) * 60))
            .context("fetching poe.ninja data")?;
    }
    let text = item_text::read_clipboard()?;
    if !item_text::is_item_text(&text) {
        anyhow::bail!("clipboard does not contain item text");
    }
    let known = cache.lock().unwrap().known_names();
    if let Some(name) = item_text::extract_currency_name(&text, &known) {
        if let Some(info) = cache.lock().unwrap().lookup(&name) {
            let markup = lines_text(&format_price(&name, &info));
            let plain = markup.replace("<b>", "").replace("</b>", "");
            println!("{plain}");
            return Ok(());
        }
        // Currency poe.ninja can't price (too few trades, or not listed):
        // the panel shows its note plus Open on Trade. Not a gear item.
        println!("=== {name}: poe.ninja has no price for this yet; the panel shows Open on Trade ===");
        return Ok(());
    }
    println!("=== gear item detected; currency lookup not applicable (use the panel) ===");
    Ok(())
}

/// One line of the currency panel: markup text, or a row of prices
/// (amount text + the GGG id it's quoted in — "divine", "exalted",
/// "chaos"), which the panel draws icon-then-amount (2026-11-18).
#[derive(Debug, Clone, PartialEq)]
pub enum InfoLine {
    Text(String),
    Prices(Vec<(String, String)>),
}

/// The lines as plain-ish text, for the terminal and for tests:
/// prices read "1.25 div  ·  690 ex  ·  12.8 chaos".
#[cfg(any(test, feature = "dev-tools"))]
pub fn lines_text(lines: &[InfoLine]) -> String {
    lines
        .iter()
        .map(|l| match l {
            InfoLine::Text(t) => t.clone(),
            InfoLine::Prices(p) => p
                .iter()
                .map(|(a, u)| format!("{a} {}", short_unit(u)))
                .collect::<Vec<_>>()
                .join("  ·  "),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_price(name: &str, info: &ninja::PriceInfo) -> Vec<InfoLine> {
    let mut lines = vec![InfoLine::Text(format!("<b>{}</b>", escape(name)))];
    lines.extend(price_lines(info));
    lines
}

/// A cut support gem: the uncut gem it's cut from, with that gem's price.
fn cut_support_markup(name: &str, uncut: &str, price: Option<&ninja::PriceInfo>, ninja_down: bool) -> Vec<InfoLine> {
    let mut lines = vec![
        InfoLine::Text(format!("<b>{}</b>", escape(name))),
        InfoLine::Text(format!(
            "<span size=\"smaller\" foreground=\"{fg}\">Cut from</span> {}",
            escape(uncut), fg = crate::theme::hex("text-dim")
        )),
    ];
    match price {
        Some(info) => lines.extend(price_lines(info)),
        None if ninja_down => lines.push(InfoLine::Text("Couldn't reach poe.ninja for a price right now.".into())),
        None => lines.push(InfoLine::Text("poe.ninja doesn't have enough trade data to price this yet.".into())),
    }
    lines
}

/// The price in div · ex · chaos, plus the 7-day change line.
fn price_lines(info: &ninja::PriceInfo) -> Vec<InfoLine> {
    // Price in all three trade currencies, divine first (2026-11-16).
    let mut parts = vec![(amount(info.primary_value), info.primary.clone())];
    if let Some(ex) = info.exalted_value {
        parts.push((amount(ex), "exalted".to_string()));
    }
    if let Some(c) = info.chaos_value {
        parts.push((amount(c), "chaos".to_string()));
    }
    let mut lines = vec![InfoLine::Prices(parts)];
    // 7-day change from poe.ninja (design: "±% delta, default one week").
    if let Some(c) = info.change_7d {
        lines.push(InfoLine::Text(format!(
            "<span size=\"smaller\" foreground=\"{fg}\">{c:+.0}% this week</span>", fg = crate::theme::hex("text-dim")
        )));
    }
    lines
}

/// The poe.ninja-miss message (real case: Ancient Liquid Envy, 2026-11-16 —
/// poe.ninja lists plain Liquid Envy but not the Ancient one).
fn ninja_miss_markup(name: &str, ninja_down: bool) -> Vec<InfoLine> {
    let why = if ninja_down {
        "Couldn't reach poe.ninja for a price right now."
    } else {
        "poe.ninja doesn't have enough trade data to price this yet."
    };
    vec![
        InfoLine::Text(format!("<b>{}</b>", escape(name))),
        InfoLine::Text(why.to_string()),
        InfoLine::Text(format!("<span size=\"smaller\" foreground=\"{fg}\">Open on Trade to see live listings.</span>", fg = crate::theme::hex("text-dim"))),
    ]
}

/// Readable amounts: big numbers whole, small ones with enough decimals
/// to not read as zero.
fn amount(v: f64) -> String {
    let a = v.abs();
    if a >= 100.0 {
        format!("{v:.0}")
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else if a >= 0.1 {
        format!("{v:.2}")
    } else {
        format!("{v:.4}")
    }
}

#[cfg(any(test, feature = "dev-tools"))]
fn short_unit(u: &str) -> &str {
    match u {
        "divine" => "div",
        "exalted" => "ex",
        other => other,
    }
}

#[cfg(test)]
mod price_format_tests {
    use super::*;

    #[test]
    fn shows_div_ex_and_chaos() {
        let info = ninja::PriceInfo {
            primary: "divine".into(),
            primary_value: 1.25,
            exalted_value: Some(689.5),
            chaos_value: Some(12.81),
            change_7d: Some(-4.2),
        };
        let s = lines_text(&format_price("Some Key", &info));
        assert!(s.contains("1.25 div  ·  690 ex  ·  12.8 chaos"), "{s}");
        assert!(s.contains("-4% this week"));
        assert_eq!(amount(0.0116), "0.0116");
    }

    #[test]
    fn cut_support_shows_its_uncut_gem() {
        let info = ninja::PriceInfo {
            primary: "divine".into(),
            primary_value: 0.02,
            exalted_value: Some(11.0),
            chaos_value: Some(0.2),
            change_7d: None,
        };
        let s = lines_text(&cut_support_markup("Rapid Attacks III", "Uncut Support Gem (Level 5)", Some(&info), false));
        assert!(s.contains("Rapid Attacks III"));
        assert!(s.contains("Cut from</span> Uncut Support Gem (Level 5)"));
        assert!(s.contains("11.0 ex"));
        // No verdict about the cut gem's worth.
        assert!(!s.to_lowercase().contains("worth"));
    }
}

fn escape(s: &str) -> String {
    gtk4::glib::markup_escape_text(s).to_string()
}

#[cfg(feature = "dev-tools")]
pub fn run_stats_dump() -> Result<()> {
    let text = item_text::read_clipboard()?;
    let item = item_parse::parse_item_text(&text)
        .with_context(|| "clipboard is not parseable item text")?;
    let catalog = stat_map::Catalog::load_default()?;
    println!("=== STAT MAP: {} catalog entries ===", catalog.entries.len());
    for m in item.mods.iter() {
        // Information lines (a base's own level-less granted skill) are
        // never filters, so they are neither a match nor "unmapped".
        if m.kind == item_parse::ModKind::Info {
            println!("INFO   [{}] {}", stat_map::family_for(m), m.text);
            continue;
        }
        match catalog.find_for_item(&item, m) {
            Some((e, true)) => println!("MATCH  [{}] {} -> {} (reduced: searched as negative)", stat_map::family_for(m), m.text, e.id),
            Some((e, false)) => println!("MATCH  [{}] {} -> {}", stat_map::family_for(m), m.text, e.id),
            None => println!("NONE   [{}] {}", stat_map::family_for(m), m.text),
        }
    }
    Ok(())
}

// Full trade search from the clipboard. Terminal-only (--search).
#[cfg(feature = "dev-tools")]
pub fn run_search() -> Result<()> {
    let cfg = crate::config::load();
    let text = item_text::read_clipboard()?;
    let item = item_parse::parse_item_text(&text)
        .with_context(|| "clipboard is not parseable item text")?;
    let catalog = stat_map::Catalog::load_default()?;

    let mut stats = Vec::new();
    for m in &item.mods {
        if let Some((e, _)) = catalog.find_for_item(&item, m) {
            stats.push(crate::trade::StatFilter {
                id: e.id.clone(),
                enabled: true,
                min: None,
                max: None,
            });
        }
    }
    if stats.is_empty() {
        anyhow::bail!("no mods mapped to trade stat ids — nothing to search");
    }

    let (name, item_type) = if item.rarity.eq_ignore_ascii_case("unique") {
        (Some(item.name.clone()), Some(item.base_type.clone()))
    } else {
        (None, Some(item.base_type.clone()))
    };

    let spec = crate::trade::SearchSpec {
        league: cfg.league.clone(),
        status: crate::trade::SEARCH_STATUS,
        name,
        item_type,
        rarity: Some(item.rarity.to_lowercase()),
        category: None,
        stats,
        // CLI debug arm prices mods only; property rows live in the panel.
        props: vec![],
    };

    println!(
        "Searching {} '{}' [{}] with {} stat filters...",
        spec.league,
        spec.item_type.as_deref().unwrap_or("?"),
        spec.rarity.as_deref().unwrap_or("?"),
        spec.stats.len()
    );

    let mut client = crate::trade::TradeClient::new(crate::session::cookie().as_deref())?;
    let outcome = client.search(&spec)?;
    println!("found {} results (search id {})", outcome.total, outcome.id);
    if outcome.hashes.is_empty() {
        anyhow::bail!("zero live listings — the panel's relax ladder handles this");
    }

    let take: Vec<String> = outcome.hashes.iter().take(10).cloned().collect();
    let listings = client.fetch(&take, &outcome.id)?;
    println!("--- cheapest {} live listings ---", listings.len());
    for (i, l) in listings.iter().enumerate() {
        println!("{}. {}", i + 1, l.summary());
    }
    Ok(())
}

// ------------------------------------------ league-survival hardening ----
// Refresh the trade2 stats catalog from GGG. Atomic write
// (tmp + rename) so a mid-download death can never leave a corrupt catalog
// behind — the old one stays whole until the new one is complete on disk.

/// CLI arm `--refresh-static`: fetch + validate + atomically cache the
/// trade2 stats catalog. Run this after every PoE2 patch, and before the
/// Dec 11 league. Manual by design rule — two-person project, no cron-bot.
pub fn run_refresh_static() -> Result<()> {
    println!("fetching trade2 stats catalog…");
    let (json, count) = crate::trade::fetch_stats_json()?;
    let path = crate::stat_map::Catalog::cache_path();
    match crate::lists::store(&path, &json)? {
        crate::lists::Outcome::Updated => println!("OK: {count} catalog entries written to {}", path.display()),
        crate::lists::Outcome::Unchanged => println!("OK: mod list unchanged ({count} entries) — kept as is"),
    }
    println!("fetching GGG item-name list (currency, fragments, runes…)…");
    match crate::lists::refresh_names()? {
        crate::lists::Outcome::Updated => println!("OK: item names written to {}", crate::ninja::static_names_path().display()),
        crate::lists::Outcome::Unchanged => println!("OK: item-name list unchanged — kept as is"),
    }
    println!("fetching GGG's item types…");
    match crate::lists::refresh_types()? {
        crate::lists::Outcome::Updated => println!("OK: item types written to {}", crate::lists::types_path().display()),
        crate::lists::Outcome::Unchanged => println!("OK: item types unchanged — kept as is"),
    }
    println!("fetching any missing currency icons…");
    let (ok, failed) = crate::icons::fetch_missing();
    println!("OK: {ok} icons downloaded ({failed} failed) into {}", crate::icons::dir().display());
    Ok(())
}

#[cfg(test)]
mod copy_fallback_tests {
    use super::{after_fallback, item_name};

    #[test]
    fn the_log_names_the_item() {
        assert_eq!(item_name(BONE), "Gnawed Jawbone");
        assert_eq!(item_name(RING_PLAIN), "Woe Loop");
        assert_eq!(item_name("nonsense"), "an unnamed item");
    }

    const BONE: &str = "Item Class: Stackable Currency\nRarity: Currency\nGnawed Jawbone\n--------\nStack Size: 4/20\n";
    const RING_ADVANCED: &str = "Item Class: Rings\nRarity: Rare\nWoe Loop\nRuby Ring\n--------\n{ Prefix Modifier \"Hale\" (Tier: 5) }\n+30(25-34) to maximum Life\n";
    const RING_PLAIN: &str = "Item Class: Rings\nRarity: Rare\nWoe Loop\nRuby Ring\n--------\n+30 to maximum Life\n";

    /// Found 2026-12-19: a bone in the inventory ignores
    /// Ctrl+Alt+C; the plain copy brings it, and that's what gets priced.
    #[test]
    fn the_plain_copy_prices_a_new_item() {
        assert_eq!(after_fallback(Some(RING_ADVANCED.into()), Some(BONE.into())).as_deref(), Some(BONE));
        assert_eq!(after_fallback(None, Some(BONE.into())).as_deref(), Some(BONE));
    }

    /// The same ring priced twice: its advanced copy (Prefix/Suffix labels)
    /// is kept, not swapped for the plain one.
    #[test]
    fn the_same_item_keeps_its_advanced_copy() {
        assert_eq!(after_fallback(Some(RING_ADVANCED.into()), Some(RING_PLAIN.into())).as_deref(), Some(RING_ADVANCED));
    }

    /// Neither copy brought anything: whatever was there is used (and the
    /// usual "no item" message comes from that).
    #[test]
    fn nothing_new_falls_back_to_what_was_there() {
        assert_eq!(after_fallback(Some(BONE.into()), None).as_deref(), Some(BONE));
        assert_eq!(after_fallback(None, None), None);
    }
}

#[cfg(test)]
mod white_base_tests {
    use super::*;

    /// "1 chance" on a listing is one Orb of Chance, at its real value.
    #[test]
    fn short_currency_names_have_a_value() {
        let mut c = ninja::NinjaCache::new("L", "Currency");
        c.ingest("Currency", r#"{"core":{"items":[],"rates":{"exalted":314.0,"chaos":24.6},"primary":"divine"},
            "lines":[{"id":"chance","primaryValue":0.05},{"id":"exalted","primaryValue":0.00318},{"id":"alch","primaryValue":0.0033}]}"#).unwrap();
        let r = rates_from_cache(&c);
        assert_eq!(r.divisor("chance"), Some(20.0));
        assert!(r.divisor("alch").is_some());
        assert!(r.divisor("exalted").is_some());
        assert_eq!(r.divisor("divine"), Some(1.0));
    }

    /// LIVE (asks poe.ninja and GGG): price a copied item the way a key
    /// press does. Run by hand:
    ///   ITEM=test-items/scarlet-hide.txt cargo test live_price_of_a_copy -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_price_of_a_copy() {
        let cfg = crate::config::load();
        assert_ne!(cfg.league, "Standard", "check config.toml before asking anyone");
        let text = std::fs::read_to_string(std::env::var("ITEM").unwrap()).unwrap();
        let cache = Arc::new(Mutex::new(ninja::NinjaCache::new(&cfg.league, &cfg.category)));
        for _ in 0..2 {
            match check_event(&cfg, cache.clone(), text.clone()).unwrap() {
                Event::Priced { lines, .. } => println!("PRICED {}", lines_text(&lines)),
                Event::NinjaMiss { lines, .. } => println!("MISS {}", lines_text(&lines)),
                _ => println!("not a poe.ninja item"),
            }
        }
        cache.lock().unwrap().refresh().unwrap();
        let snap = ninja::market_snapshot().unwrap();
        println!("market: {} items in {:?}", snap.rows.len(), crate::market::groups(&snap.rows));
    }

    /// LIVE (asks poe.ninja and GGG): the overlay's own search on a white
    /// Heavy Belt with nothing ticked. Run by hand:
    ///   cargo test live_white_heavy_belt -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_white_heavy_belt() {
        let cfg = crate::config::load();
        // Broken settings fall back to Standard: the wrong market.
        assert_ne!(cfg.league, "Standard", "check config.toml before asking anyone");
        let mut c = ninja::NinjaCache::new(&cfg.league, &cfg.category);
        c.ensure_fresh(std::time::Duration::from_secs(60)).unwrap();
        let cache = Arc::new(Mutex::new(c));
        let ui = ItemUi::name_only("Heavy Belt", "Normal", "Belts");
        let done = run_panel_search(&cfg, &cache, &ui, &|_| {}).unwrap();
        println!("league {} · {} listed · instant buyout only: {}", cfg.league, done.total, done.instant);
        for r in &done.comps {
            println!("  {} {} = {:.1} ex  x{}", r.amount, r.currency, r.exalted.unwrap_or(f64::NAN), r.seller_count);
        }
        println!("link {}", done.url);
        assert!(done.comps.iter().all(|r| r.divine.is_some()), "every price has a value");
    }
}

#[cfg(test)]
mod missing_mod_list_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_saved_list_is_used_without_fetching() {
        let fetched = Cell::new(false);
        let got = catalog_or_fetch(|| Ok(7), || {
            fetched.set(true);
            Ok(())
        });
        assert_eq!(got.unwrap(), 7);
        assert!(!fetched.get(), "nothing is downloaded when the list is there");
    }

    #[test]
    fn a_missing_list_is_fetched_right_away() {
        // First start with no connection; the connection is back now.
        let saved = Cell::new(false);
        let got = catalog_or_fetch(
            || if saved.get() { Ok(7) } else { anyhow::bail!("reading stats catalog: No such file") },
            || {
                saved.set(true);
                Ok(())
            },
        );
        assert_eq!(got.unwrap(), 7);
    }

    #[test]
    fn no_connection_says_so_plainly() {
        let got = catalog_or_fetch(|| -> Result<u8> { anyhow::bail!("No such file") }, || anyhow::bail!("dns error"));
        let shown = format!("{:#}", got.unwrap_err());
        assert_eq!(shown, NO_ITEM_DATA, "the panel shows exactly this, no technical chain");
        assert!(!shown.contains("probe") && !shown.contains(".cache"));
    }

    /// By hand, with HOME pointing at an empty folder: the real download
    /// (or, with no network, the real message).
    #[test]
    #[ignore]
    fn mod_list_when_missing_now() {
        let got = catalog_or_fetch(stat_map::Catalog::load_default, crate::lists::mods_now);
        println!("result: {:?}", got.map(|c| c.entries.len()).map_err(|e| format!("{e:#}")));
    }

    #[test]
    fn a_download_that_cant_be_read_says_so() {
        let got = catalog_or_fetch(|| -> Result<u8> { anyhow::bail!("bad json") }, || Ok(()));
        assert_eq!(format!("{:#}", got.unwrap_err()), ITEM_DATA_UNREADABLE);
    }
}
