// Market (2026-11-20): a poe.ninja market view for "day traders",
// in the drawer the bottom-left button slides out of the panel's left
// edge. Saves the many small one-off poe.ninja lookups a trader would
// otherwise make.
//
// Four views over poe.ninja's exchange data (every group the overlay
// already fetches for price checks, `ninja::GROUPS`):
// - Movers: biggest 7-day rises and falls, among items that really trade.
// - Busiest: most value traded.
// - Watchlist: items the user pinned (★), kept in watchlist.json.
// - All: everything, searchable by name.
// A group filter (Currency, Essences, …) applies to every view.
//
// No new kind of request: the same poe.ninja overviews as price checks,
// at the same pace (Settings → Price check → Currency prices refresh).
// Nothing here touches GGG's trade site.

use crate::ninja::MarketRow;
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime};

/// Movers only counts items with at least this much traded (divines):
/// half of poe.ninja's items trade less than 1 div (probe 2026-11-20,
/// median 0.96), and their "+300%" swings are a single sale, not a market.
/// The default; Settings → Market → Movers threshold changes it.
pub const MIN_MOVER_VOLUME: f64 = 1.0;
/// Rows per Movers / Busiest list (default; Settings → Market).
pub const TOP_N: usize = 15;

// ------------------------------------------------------------ settings --
// Settings → Market (2026-11-20). Each reads config.toml.

/// The choices offered for Rows per list.
pub const ROW_CHOICES: [usize; 3] = [10, 15, 25];
/// The Movers threshold choices: (word saved in config.toml, divines, label).
pub const THRESHOLDS: [(&str, f64, &str); 4] = [("half", 0.5, "½ div"), ("1", 1.0, "1 div"), ("5", 5.0, "5 div"), ("10", 10.0, "10 div")];

/// Rows per Movers / Busiest list, from the settings.
pub fn top_n(cfg: &crate::config::Config) -> usize {
    cfg.market_rows.filter(|n| ROW_CHOICES.contains(n)).unwrap_or(TOP_N)
}

/// Movers' minimum traded (divines), from the settings.
pub fn min_volume(cfg: &crate::config::Config) -> f64 {
    let w = cfg.market_threshold.as_deref().unwrap_or("1");
    THRESHOLDS.iter().find(|t| t.0 == w).map_or(MIN_MOVER_VOLUME, |t| t.1)
}

/// How prices are shown (Settings → Market → Show prices in).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PriceUnit {
    /// Divines from 1 up, exalted below.
    Auto,
    Div,
    Ex,
    Chaos,
}

impl PriceUnit {
    pub const ALL: [PriceUnit; 4] = [PriceUnit::Auto, PriceUnit::Div, PriceUnit::Ex, PriceUnit::Chaos];
    pub fn word(self) -> &'static str {
        match self {
            PriceUnit::Auto => "auto",
            PriceUnit::Div => "div",
            PriceUnit::Ex => "ex",
            PriceUnit::Chaos => "chaos",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PriceUnit::Auto => "Automatic",
            PriceUnit::Div => "Divine",
            PriceUnit::Ex => "Exalted",
            PriceUnit::Chaos => "Chaos",
        }
    }
    pub fn from_config(cfg: &crate::config::Config) -> PriceUnit {
        let w = cfg.market_prices.as_deref().unwrap_or("auto");
        PriceUnit::ALL.into_iter().find(|u| u.word() == w).unwrap_or(PriceUnit::Auto)
    }
}
/// Rows shown in All at most (a search narrows it).
pub const ALL_MAX: usize = 200;

// ------------------------------------------------------------ the views --

/// Which of the four views.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum View {
    Movers,
    Busiest,
    Watchlist,
    All,
}

impl View {
    pub const ALL: [View; 4] = [View::Movers, View::Busiest, View::Watchlist, View::All];
    /// The word saved for it (config.toml, ui-state.json).
    pub fn word(self) -> &'static str {
        match self {
            View::Movers => "movers",
            View::Busiest => "busiest",
            View::Watchlist => "watchlist",
            View::All => "all",
        }
    }
    pub fn from_word(w: &str) -> Option<View> {
        View::ALL.into_iter().find(|v| v.word() == w)
    }
    /// The tab the Market opens on: the Start-on setting, or (on "last")
    /// the remembered tab when Window → Remember the Market's view is on.
    pub fn starting(cfg: &crate::config::Config, remembered: Option<&str>) -> View {
        match cfg.market_start.as_deref().and_then(View::from_word) {
            Some(v) => v,
            None if cfg.remember_market_view => remembered.and_then(View::from_word).unwrap_or(View::Movers),
            None => View::Movers,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            View::Movers => "Movers",
            View::Busiest => "Busiest",
            View::Watchlist => "Watchlist",
            View::All => "All",
        }
    }
}

/// The groups present in a snapshot, in poe.ninja's order, for the filter.
pub fn groups(rows: &[MarketRow]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for r in rows {
        if !out.contains(&r.group) {
            out.push(r.group.clone());
        }
    }
    out
}

/// Plain words for a poe.ninja group id ("SoulCores" -> "Soul Cores").
pub fn group_words(g: &str) -> String {
    match g {
        "UncutGems" => "Uncut Gems".into(),
        "LineageSupportGems" => "Lineage Gems".into(),
        _ => {
            let mut out = String::new();
            for (i, c) in g.chars().enumerate() {
                if i > 0 && c.is_uppercase() {
                    out.push(' ');
                }
                out.push(c);
            }
            out
        }
    }
}

/// One view's rows, in order. Movers come as (risers, fallers); the other
/// views fill the first list only.
pub fn rows_for<'a>(
    rows: &'a [MarketRow],
    view: View,
    group: Option<&str>,
    search: &str,
    watch: &BTreeSet<String>,
    top: usize,
    min_vol: f64,
) -> (Vec<&'a MarketRow>, Vec<&'a MarketRow>) {
    let needle = search.trim().to_lowercase();
    let pool: Vec<&MarketRow> = rows
        .iter()
        .filter(|r| group.is_none_or(|g| r.group == g))
        .filter(|r| needle.is_empty() || r.name.to_lowercase().contains(&needle))
        .collect();
    match view {
        View::Movers => {
            let mut liquid: Vec<&MarketRow> = pool.into_iter().filter(|r| r.volume >= min_vol && r.change_7d.is_some()).collect();
            liquid.sort_by(|a, b| b.change_7d.partial_cmp(&a.change_7d).unwrap_or(std::cmp::Ordering::Equal));
            let up: Vec<&MarketRow> = liquid.iter().filter(|r| r.change_7d.unwrap_or(0.0) > 0.0).take(top).copied().collect();
            let down: Vec<&MarketRow> = liquid.iter().rev().filter(|r| r.change_7d.unwrap_or(0.0) < 0.0).take(top).copied().collect();
            (up, down)
        }
        View::Busiest => {
            let mut v = pool;
            v.sort_by(|a, b| b.volume.partial_cmp(&a.volume).unwrap_or(std::cmp::Ordering::Equal));
            v.truncate(top);
            (v, vec![])
        }
        View::Watchlist => {
            let mut v: Vec<&MarketRow> = pool.into_iter().filter(|r| watch.contains(&r.id)).collect();
            v.sort_by_key(|r| r.name.to_lowercase());
            (v, vec![])
        }
        View::All => {
            let mut v = pool;
            v.sort_by(|a, b| b.volume.partial_cmp(&a.volume).unwrap_or(std::cmp::Ordering::Equal));
            v.truncate(ALL_MAX);
            (v, vec![])
        }
    }
}

// --------------------------------------------------------------- words --

/// A price in plain words, in the chosen unit. Automatic: divines from 1
/// up, exalted below (0.03 div reads better as "6 ex"). Divines whenever
/// the chosen unit's rate is missing.
pub fn price_words(r: &MarketRow, unit: PriceUnit) -> String {
    let div = || format!("{} div", rate_or_short(r.divine));
    match unit {
        PriceUnit::Div => div(),
        PriceUnit::Ex => r.exalted_per_divine.map_or_else(div, |per| format!("{} ex", rate_or_short(r.divine * per))),
        PriceUnit::Chaos => r.chaos_per_divine.map_or_else(div, |per| format!("{} chaos", rate_or_short(r.divine * per))),
        PriceUnit::Auto => {
            if r.divine >= 1.0 {
                return format!("{} div", short_number(r.divine));
            }
            match r.exalted_per_divine {
                Some(per) => format!("{} ex", short_number(r.divine * per)),
                None => format!("{:.2} div", r.divine),
            }
        }
    }
}

/// Short numbers from 1 up, two significant digits below (0.0089).
fn rate_or_short(v: f64) -> String {
    if v >= 1.0 {
        short_number(v)
    } else {
        rate_number(v)
    }
}

/// The trading pair's two rates as amounts: (how many of this item one
/// of the pair buys, what one of this item costs in the pair). Shown as
/// "[pair] 1 = [item] 113" and "[item] 1 = [pair] 0.0089".
pub fn pair_amounts(r: &MarketRow) -> Option<(String, String)> {
    let rate = r.pair_rate?;
    Some((rate_number(rate), rate_number(1.0 / rate)))
}

/// Rates keep small numbers readable: 0.008888 -> "0.0089", 5721.3 -> "5,721".
pub fn rate_number(v: f64) -> String {
    if v >= 1000.0 {
        let n = v.round() as i64;
        let s = n.to_string();
        let mut out = String::new();
        for (i, c) in s.chars().enumerate() {
            if i > 0 && (s.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        return out;
    }
    if v >= 1.0 {
        return short_number(v);
    }
    // Two significant digits below 1.
    let digits = (-v.log10()).floor() as usize + 2;
    trim(format!("{v:.digits$}"))
}

/// The price in every unit poe.ninja gives, as (amount, currency id):
/// [("0.0089", "divine"), ("1.78", "exalted"), ("0.089", "chaos")].
pub fn price_parts(r: &MarketRow) -> Vec<(String, &'static str)> {
    let mut parts = vec![(rate_number(r.divine), "divine")];
    if let Some(per) = r.exalted_per_divine {
        parts.push((rate_number(r.divine * per), "exalted"));
    }
    if let Some(per) = r.chaos_per_divine {
        parts.push((rate_number(r.divine * per), "chaos"));
    }
    parts
}

/// A name ending in "(Level N)" — the uncut gems — split into the name and
/// "Level N", so the row shows the level on its second line where it can't
/// be cut off (2026-12-19). Other names come back whole.
pub fn split_level(name: &str) -> (&str, Option<&str>) {
    if let Some(open) = name.rfind(" (Level ") {
        let inner = &name[open + 2..];
        if let Some(level) = inner.strip_suffix(')') {
            if level["Level ".len()..].chars().all(|c| c.is_ascii_digit()) && level.len() > "Level ".len() {
                return (&name[..open], Some(level));
            }
        }
    }
    (name, None)
}

/// Volume in plain words ("13.2k div traded").
pub fn volume_words(v: f64) -> String {
    format!("{} div traded", short_number(v))
}

/// 5721 -> "5.7k", 13150 -> "13.2k", 1.95 -> "1.95", 0.5 -> "0.5", 47 -> "47".
pub fn short_number(v: f64) -> String {
    if v >= 1000.0 {
        let k = v / 1000.0;
        return if k >= 100.0 { format!("{}k", k.round() as i64) } else { format!("{}k", trim(format!("{k:.1}"))) };
    }
    if v >= 100.0 {
        return format!("{}", v.round() as i64);
    }
    if v >= 10.0 {
        return trim(format!("{v:.1}"));
    }
    trim(format!("{v:.2}"))
}

fn trim(s: String) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// "+47%" / "−12%" / "0%".
pub fn change_words(c: f64) -> String {
    if c > 0.0 {
        format!("+{}%", c.round() as i64)
    } else if c < 0.0 {
        format!("−{}%", (-c).round() as i64)
    } else {
        "0%".into()
    }
}

/// "updated 12 min ago" for the drawer's header.
pub fn age_words(when: SystemTime) -> String {
    let mins = when.elapsed().map(|d| d.as_secs() / 60).unwrap_or(0);
    match mins {
        0 => "updated just now".into(),
        1..=59 => format!("updated {mins} min ago"),
        _ => format!("updated {} h ago", mins / 60),
    }
}

// ----------------------------------------------------------- watchlist --

/// The starred items (poe.ninja ids). How they're organized: watchlist.rs.
pub fn load_watch() -> BTreeSet<String> {
    crate::watchlist::load().ids()
}

/// Star or unstar an item; saved at once.
pub fn set_watched(id: &str, on: bool) -> BTreeSet<String> {
    crate::watchlist::update(|w| if on { w.star(id) } else { w.unstar(id) }).ids()
}

/// Unstar everything (Settings → Market → Watchlist → Clear).
pub fn clear_watch() {
    crate::watchlist::update(|w| w.clear());
}

// ------------------------------------------------------------- refresh --

/// The snapshot is missing or for another league than the chosen one.
pub fn is_stale_league() -> bool {
    let league = crate::config::load().league;
    crate::ninja::market_snapshot().is_none_or(|m| m.league != league)
}

/// The snapshot is missing, for another league (the user switched), or
/// older than the currency-price refresh time.
pub fn is_stale() -> bool {
    let cfg = crate::config::load();
    let ttl = Duration::from_secs(cfg.refresh_minutes.max(1) * 60);
    match crate::ninja::market_snapshot() {
        Some(m) => m.league != cfg.league || m.when.elapsed().map_or(true, |age| age > ttl),
        None => true,
    }
}

/// Fetch poe.ninja's exchange afresh (blocking: call off the main thread).
/// The same overviews a price check fetches; at most once per refresh
/// time, because the drawer only asks when the snapshot is stale.
pub fn refresh_now() -> anyhow::Result<()> {
    let cfg = crate::config::load();
    let mut c = crate::ninja::NinjaCache::new(&cfg.league, &cfg.category);
    c.refresh()
}

#[cfg(test)]
mod tests {
    #[test]
    fn uncut_gem_levels_move_to_the_second_line() {
        assert_eq!(split_level("Uncut Skill Gem (Level 7)"), ("Uncut Skill Gem", Some("Level 7")));
        assert_eq!(split_level("Uncut Support Gem (Level 19)"), ("Uncut Support Gem", Some("Level 19")));
        assert_eq!(split_level("Divine Orb"), ("Divine Orb", None));
        assert_eq!(split_level("Odd (Level x)"), ("Odd (Level x)", None));
        assert_eq!(split_level("Odd (Level )"), ("Odd (Level )", None));
    }

    use super::*;

    fn row(id: &str, group: &str, divine: f64, change: f64, volume: f64) -> MarketRow {
        MarketRow {
            id: id.into(),
            name: id.replace('-', " "),
            group: group.into(),
            divine,
            exalted_per_divine: Some(200.0),
            change_7d: Some(change),
            spark: vec![],
            volume,
            pair: None,
            pair_rate: None,
            chaos_per_divine: Some(10.0),
        }
    }

    #[test]
    fn movers_only_count_items_that_trade() {
        let rows = vec![
            row("big-riser", "Currency", 2.0, 40.0, 50.0),
            row("one-sale-wonder", "Currency", 2.0, 900.0, 0.2),
            row("small-riser", "Essences", 0.1, 5.0, 3.0),
            row("faller", "Currency", 1.0, -30.0, 10.0),
            row("flat", "Currency", 1.0, 0.0, 10.0),
        ];
        let (up, down) = rows_for(&rows, View::Movers, None, "", &BTreeSet::new(), TOP_N, MIN_MOVER_VOLUME);
        let ids = |v: &[&MarketRow]| v.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&up), vec!["big-riser", "small-riser"]);
        assert_eq!(ids(&down), vec!["faller"]);
        // Group filter and search apply too.
        let (up, _) = rows_for(&rows, View::Movers, Some("Essences"), "", &BTreeSet::new(), TOP_N, MIN_MOVER_VOLUME);
        assert_eq!(ids(&up), vec!["small-riser"]);
        let (all, _) = rows_for(&rows, View::All, None, "RISER", &BTreeSet::new(), TOP_N, MIN_MOVER_VOLUME);
        assert_eq!(ids(&all), vec!["big-riser", "small-riser"]);
    }

    #[test]
    fn busiest_and_watchlist() {
        let rows = vec![row("a", "Currency", 1.0, 1.0, 5.0), row("b", "Currency", 1.0, 1.0, 500.0), row("c", "Ritual", 1.0, 1.0, 50.0)];
        let (busy, _) = rows_for(&rows, View::Busiest, None, "", &BTreeSet::new(), TOP_N, MIN_MOVER_VOLUME);
        assert_eq!(busy.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["b", "c", "a"]);
        let watch: BTreeSet<String> = ["c".to_string(), "a".to_string()].into();
        let (w, _) = rows_for(&rows, View::Watchlist, None, "", &watch, TOP_N, MIN_MOVER_VOLUME);
        assert_eq!(w.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["a", "c"]);
    }

    #[test]
    fn market_settings_read_from_config_with_safe_defaults() {
        let mut cfg = crate::config::Config::default();
        assert_eq!(top_n(&cfg), 15);
        assert_eq!(min_volume(&cfg), 1.0);
        assert_eq!(PriceUnit::from_config(&cfg), PriceUnit::Auto);
        cfg.market_rows = Some(25);
        cfg.market_threshold = Some("half".into());
        cfg.market_prices = Some("chaos".into());
        assert_eq!((top_n(&cfg), min_volume(&cfg), PriceUnit::from_config(&cfg)), (25, 0.5, PriceUnit::Chaos));
        cfg.market_rows = Some(7); // not a choice: default
        assert_eq!(top_n(&cfg), 15);
        // Start on: "last" uses the remembered tab only while remembering.
        let cfg = crate::config::Config::default();
        assert_eq!(View::starting(&cfg, Some("watchlist")), View::Watchlist);
        let mut off = cfg.clone();
        off.remember_market_view = false;
        assert_eq!(View::starting(&off, Some("watchlist")), View::Movers);
        let mut fixed = cfg.clone();
        fixed.market_start = Some("busiest".into());
        assert_eq!(View::starting(&fixed, Some("watchlist")), View::Busiest);
    }

    #[test]
    fn numbers_read_plainly() {
        assert_eq!(short_number(5721.0), "5.7k");
        assert_eq!(short_number(13150.0), "13.2k");
        assert_eq!(short_number(250000.0), "250k");
        assert_eq!(short_number(1.95), "1.95");
        assert_eq!(short_number(0.5), "0.5");
        assert_eq!(short_number(47.0), "47");
        assert_eq!(price_words(&row("x", "Currency", 0.03, 0.0, 0.0), PriceUnit::Auto), "6 ex");
        assert_eq!(price_words(&row("x", "Currency", 11.57, 0.0, 0.0), PriceUnit::Auto), "11.6 div");
        // Chosen units (rates in the test row: 200 ex, 10 chaos per div).
        assert_eq!(price_words(&row("x", "Currency", 0.03, 0.0, 0.0), PriceUnit::Div), "0.03 div");
        assert_eq!(price_words(&row("x", "Currency", 2.0, 0.0, 0.0), PriceUnit::Ex), "400 ex");
        assert_eq!(price_words(&row("x", "Currency", 2.0, 0.0, 0.0), PriceUnit::Chaos), "20 chaos");
        assert_eq!(change_words(46.95), "+47%");
        assert_eq!(change_words(-11.16), "−11%");
        assert_eq!(group_words("SoulCores"), "Soul Cores");
        assert_eq!(group_words("UncutGems"), "Uncut Gems");
        assert_eq!(volume_words(13150.0), "13.2k div traded");
        assert_eq!(rate_number(0.008888), "0.0089");
        assert_eq!(rate_number(5721.3), "5,721");
        assert_eq!(rate_number(112.5), "113");
        assert_eq!(rate_number(11.46), "11.5");
        let mut alch = row("x", "Currency", 0.008888, 0.0, 33.0);
        alch.pair = Some("divine".into());
        alch.pair_rate = Some(112.5);
        assert_eq!(pair_amounts(&alch), Some(("113".into(), "0.0089".into())));
        let parts: Vec<String> = price_parts(&alch).iter().map(|(a, c)| format!("{a} {c}")).collect();
        assert_eq!(parts, vec!["0.0089 divine", "1.78 exalted", "0.089 chaos"]);
    }
}
