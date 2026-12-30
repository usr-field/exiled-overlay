// poe.ninja PoE2 client — endpoint verified empirically on this machine
// (round 4 bake-off: HTTP 200, 43 currency lines for Standard):
//   https://poe.ninja/poe2/api/economy/exchange/current/overview?league=X&type=Y
// Response shape: { core: { items[], rates{}, primary, secondary }, lines[] }

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Overview {
    core: Core,
    lines: Vec<Line>,
    /// Every line's id and display name (probe 2026-11-20: one per line in
    /// every group; `core.items` only names divine/exalted/chaos).
    #[serde(default)]
    items: Vec<ItemMeta>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Core {
    #[serde(default)]
    items: Vec<ItemMeta>,
    #[serde(default)]
    rates: HashMap<String, f64>,
    primary: Option<String>,
    secondary: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ItemMeta {
    id: String,
    name: String,
    /// poe.ninja's own picture link, for items GGG's list has no picture of
    /// (`icons::remember_links`).
    #[serde(default)]
    image: Option<String>,
}
/// poe.ninja's PoE2 Currency feed names only 3 of its 44 line-slugs in
/// `core.items` (verified 2026-11-10: divine/exalted/chaos only). The rest
/// ship as raw slugs (`transmute`, `gcp`, `bauble`…) so we translate here.
/// Self-correcting: a wrong name just fails that one item's lookup visibly,
/// and the panel's error message shows the in-game name to fix the row with.
const SLUG_NAMES: &[(&str, &str)] = &[
    ("alch", "Orb of Alchemy"),
    ("ancient-infuser", "Ancient Infuser"),
    ("annul", "Orb of Annulment"),
    ("aug", "Orb of Augmentation"),
    ("wisdom", "Scroll of Wisdom"),
    ("architects-orb", "Architect's Orb"),
    ("artificers", "Artificer's Orb"),
    ("bauble", "Glassblower's Bauble"),
    ("chance", "Orb of Chance"),
    ("chance-shard", "Chance Shard"),
    ("core-destabiliser", "Core Destabiliser"),
    ("crystallised-corruption", "Crystallised Corruption"),
    ("cryptic-key", "Cryptic Key"),
    ("etcher", "Arcanist's Etcher"),
    ("fracturing-orb", "Fracturing Orb"),
    ("gcp", "Gemcutter's Prism"),
    ("greater-chaos-orb", "Greater Chaos Orb"),
    ("greater-exalted-orb", "Greater Exalted Orb"),
    ("greater-jewellers-orb", "Greater Jeweller's Orb"),
    ("greater-orb-of-augmentation", "Greater Orb of Augmentation"),
    ("greater-orb-of-transmutation", "Greater Orb of Transmutation"),
    ("greater-regal-orb", "Greater Regal Orb"),
    ("hinekoras-lock", "Hinekora's Lock"),
    ("lesser-jewellers-orb", "Lesser Jeweller's Orb"),
    ("mirror", "Mirror of Kalandra"),
    ("orb-of-extraction", "Orb of Extraction"),
    ("perfect-chaos-orb", "Perfect Chaos Orb"),
    ("perfect-exalted-orb", "Perfect Exalted Orb"),
    ("perfect-jewellers-orb", "Perfect Jeweller's Orb"),
    ("perfect-orb-of-augmentation", "Perfect Orb of Augmentation"),
    ("perfect-orb-of-transmutation", "Perfect Orb of Transmutation"),
    ("perfect-regal-orb", "Perfect Regal Orb"),
    ("regal", "Regal Orb"),
    ("scrap", "Armourer's Scrap"),
    ("transmute", "Orb of Transmutation"),
    ("vaal", "Vaal Orb"),
    ("vaal-arcanists-infuser", "Vaal Arcanist's Infuser"),
    ("vaal-armourers-infuser", "Vaal Armourer's Infuser"),
    ("vaal-blacksmiths-infuser", "Vaal Blacksmith's Infuser"),
    ("vaal-catalysing-infuser", "Vaal Catalysing Infuser"),
    ("vaal-cultivation-orb", "Vaal Cultivation Orb"),
    ("whetstone", "Blacksmith's Whetstone"),
    ("yuguls-orb-of-sacrifice", "Yugul's Orb of Sacrifice"),
];
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    id: String,
    #[serde(default)]
    primary_value: Option<f64>,
    #[serde(default)]
    sparkline: Option<Sparkline>,
    /// Value traded, in the primary currency (probe 2026-11-20: mirror
    /// 20,023, chaos 13,150, divine 13,150). Market view only.
    #[serde(default)]
    volume_primary_value: Option<f64>,
    /// The currency it trades against most, and at what rate (units of
    /// this item per one of that currency). Market view only.
    #[serde(default)]
    max_volume_currency: Option<String>,
    /// How many of this item one unit of that currency buys (probe
    /// 2026-11-20: alch vs divine 112.5; mirror vs divine 0.000175).
    #[serde(default)]
    max_volume_rate: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sparkline {
    /// % change over the last 7 days (probe 2026-11-16: every line has it).
    #[serde(default)]
    total_change: Option<f64>,
    /// The 7 daily points behind it: % change from the first day (probe
    /// 2026-11-20: the last point equals total_change). Market view only.
    #[serde(default)]
    data: Vec<Option<f64>>,
}

/// One line of the Market view (2026-11-20: day traders): every
/// item poe.ninja's exchange lists, with its trading numbers.
#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
pub struct MarketRow {
    /// poe.ninja's id (= GGG's static id, so the currency picture matches).
    pub id: String,
    pub name: String,
    /// The poe.ninja group it came from ("Currency", "Essences", …).
    pub group: String,
    /// Price in divines.
    pub divine: f64,
    /// Units per divine for exalted, to show small prices in exalted.
    pub exalted_per_divine: Option<f64>,
    /// % change over 7 days.
    pub change_7d: Option<f64>,
    /// The 7 daily points (% from the first day); gaps as None.
    pub spark: Vec<Option<f64>>,
    /// Value traded, in divines.
    pub volume: f64,
    /// The currency it's mostly traded against (poe.ninja id).
    pub pair: Option<String>,
    /// How many of this item one of `pair` buys, at the busiest rate.
    pub pair_rate: Option<f64>,
    /// Units per divine for chaos, to show the price in chaos too.
    pub chaos_per_divine: Option<f64>,
}

/// The newest market snapshot, refreshed with prices (any NinjaCache
/// refresh updates it).
#[derive(Debug, Clone, serde::Serialize, Deserialize)]
pub struct MarketSnapshot {
    pub rows: Vec<MarketRow>,
    pub when: std::time::SystemTime,
    /// The league these numbers are for.
    pub league: String,
}

static MARKET: std::sync::Mutex<Option<MarketSnapshot>> = std::sync::Mutex::new(None);

/// The newest market snapshot, if any. Right after the overlay starts
/// that's the one saved last time (`market_path`), so the Market opens at
/// once with the last prices instead of "Loading…" (2026-12-27);
/// it's old, so fresh ones are fetched as usual.
pub fn market_snapshot() -> Option<MarketSnapshot> {
    let mut m = MARKET.lock().ok()?;
    if m.is_none() && !cfg!(test) && !MARKET_READ.swap(true, std::sync::atomic::Ordering::Relaxed) {
        *m = read_market(&market_path());
    }
    m.clone()
}

/// The saved snapshot has been looked for (only once per run).
static MARKET_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// One save at a time (a price check and the Market may refresh together).
static MARKET_SAVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Where the last market snapshot is kept between runs (~0.5 MB).
pub fn market_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    std::path::PathBuf::from(format!("{home}/.cache/exiled-overlay/market.json"))
}

/// The saved snapshot; nothing if it's missing or unreadable.
fn read_market(path: &std::path::Path) -> Option<MarketSnapshot> {
    let text = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<MarketSnapshot>(&text) {
        Ok(m) => Some(m),
        Err(e) => {
            eprintln!("[ninja] saved market unreadable, ignored: {e}");
            None
        }
    }
}

fn save_market(path: &std::path::Path, m: &MarketSnapshot) {
    let _one = MARKET_SAVE.lock();
    let saved = serde_json::to_string(m).map_err(|e| e.to_string()).and_then(|t| crate::keybinds::write_atomic(path, &t));
    if let Err(e) = saved {
        eprintln!("[ninja] couldn't save the market for next time: {e}");
    }
}

/// Every poe.ninja PoE2 exchange group that carries prices (probe
/// 2026-11-16, test-data/ninja-groups/summary.json). Omens live in
/// "Ritual"; catalysts and splinters in "Breach"; uncut gems in
/// "UncutGems". Groups that answered empty (Omens, Catalysts, Splinters,
/// Waystones, Tablets, …) are left out. Currency comes first and is the
/// only one that must succeed — trade prices are converted with its rates.
/// This is only the starting list: categories the game adds later are found
/// by themselves (`new_groups`).
pub const GROUPS: &[&str] = &[
    "Currency",
    "Fragments",
    "Runes",
    "Essences",
    "SoulCores",
    "UncutGems",
    "Expedition",
    "Breach",
    "Ritual",
    "Delirium",
    "Abyss",
    "Idols",
    "LineageSupportGems",
    "Verisium",
];

/// Categories in GGG's own item list that aren't in GROUPS: a patch or a
/// league can add one, and poe.ninja names it as GGG does (Forgemarks,
/// 2026-12-21: 17 of its 18 items priced there, none shown here until
/// then). GGG's list updates itself daily and on every unknown item, so a
/// new category is asked for with no app update. Categories without a
/// named item (headings like "Misc") are left out.
pub fn new_groups(static_body: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(static_body).unwrap_or_default();
    v["result"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|g| g["entries"].as_array().into_iter().flatten().any(|e| e["id"] != "sep" && e["text"].is_string()))
        .filter_map(|g| g["id"].as_str())
        .filter(|id| !GROUPS.contains(id))
        .map(String::from)
        .collect()
}

/// Categories poe.ninja had nothing for, by league, and when it said so:
/// asked again only after EMPTY_RECHECK, or at once when an item isn't
/// found. (GGG's "Vaal" is poe.ninja's "SoulCores", and waystones aren't
/// traded there, so those two always answer empty.)
static EMPTY_GROUPS: std::sync::Mutex<Vec<(String, String, Instant)>> = std::sync::Mutex::new(Vec::new());
pub const EMPTY_RECHECK: Duration = Duration::from_secs(6 * 3600);

fn known_empty(league: &str, group: &str) -> bool {
    EMPTY_GROUPS.lock().is_ok_and(|m| m.iter().any(|(l, g, t)| l == league && g == group && t.elapsed() < EMPTY_RECHECK))
}

/// Remember that a category answered empty.
fn note_empty(league: &str, group: &str) {
    if let Ok(mut m) = EMPTY_GROUPS.lock() {
        m.retain(|(l, g, _)| !(l == league && g == group));
        m.push((league.to_string(), group.to_string(), Instant::now()));
    }
}

fn forget_empty(league: &str) {
    if let Ok(mut m) = EMPTY_GROUPS.lock() {
        m.retain(|(l, _, _)| l != league);
    }
}

/// poe.ninja's line ids are slugs of the in-game name
/// ("Atziri's Soul Core of Alacrity" -> "atziris-soul-core-of-alacrity",
/// "Uncut Spirit Gem (Level 20)" -> "uncut-spirit-gem-20"); only base
/// currency uses short codes (SLUG_NAMES). Lowercase, apostrophes dropped,
/// "(Level N)" -> "N", every other run of non-letters/digits -> one dash.
pub fn slugify(name: &str) -> String {
    let lower = name.to_lowercase().replace("(level ", "(");
    let mut out = String::with_capacity(lower.len());
    let mut dash = false;
    for c in lower.chars() {
        if c == '\'' || c == '’' {
            continue;
        }
        if c.is_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

#[derive(Debug, Clone)]
pub struct PriceInfo {
    pub primary: String,
    pub primary_value: f64,
    /// The same price in exalted and chaos, from poe.ninja's own rates
    /// (`core.rates` = units per divine; probe 2026-11-16: exalted 551.6,
    /// chaos 10.25). None when poe.ninja sent no rate.
    pub exalted_value: Option<f64>,
    pub chaos_value: Option<f64>,
    /// % price change over the last 7 days, when poe.ninja has it.
    pub change_7d: Option<f64>,
}

pub struct NinjaCache {
    league: String,
    /// Kept for config compatibility; every group in GROUPS is fetched now.
    #[allow(dead_code)]
    category: String,
    /// Prices by poe.ninja line id (slug).
    map: HashMap<String, PriceInfo>,
    /// Lowercased display name -> slug, for the names poe.ninja (or
    /// SLUG_NAMES) actually spells out. Everything else goes via slugify.
    names: HashMap<String, String>,
    /// Display names of the CURRENCY group only (rates + recogniser).
    currency_names: Vec<String>,
    /// GGG's own name list (lowercased in-game name -> id) from the trade
    /// static data; its ids ARE poe.ninja's line ids (590 of 598 matched,
    /// 2026-11-16). The dictionary that fills the gaps the slug rule and
    /// SLUG_NAMES miss. Empty if the cache is missing (slug rule still works).
    static_names: HashMap<String, String>,
    /// One automatic first-run fetch of the static names, never retried.
    static_fetch_tried: bool,
    /// When an unknown item last triggered a fresh fetch (see refetch_on_miss).
    last_miss_refetch: Option<Instant>,
    /// Market view rows from the latest refresh (one per id).
    market: Vec<MarketRow>,
    /// When the league isn't counted in divines: (what it is counted in,
    /// how many of those one divine is worth), from the Currency group.
    divine_in: Option<(String, f64)>,
    fetched_at: Option<Instant>,
}

impl NinjaCache {
    pub fn new(league: &str, category: &str) -> Self {
        Self {
            league: league.to_string(),
            category: category.to_string(),
            map: HashMap::new(),
            names: HashMap::new(),
            currency_names: Vec::new(),
            static_names: load_static_names().unwrap_or_default(),
            static_fetch_tried: false,
            last_miss_refetch: None,
            market: Vec::new(),
            divine_in: None,
            fetched_at: None,
        }
    }

    pub fn is_stale(&self, ttl: Duration) -> bool {
        self.fetched_at.map_or(true, |t| t.elapsed() > ttl)
    }

    pub fn refresh(&mut self) -> Result<()> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("exiled-overlay/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(10))
            .build()?;
        // First run with no saved GGG name list: fetch it once (a single
        // data request, not a search). Failure only warns.
        if self.static_names.is_empty() && !self.static_fetch_tried {
            self.static_fetch_tried = true;
            match refresh_static_names() {
                Ok(n) => {
                    eprintln!("[ninja] GGG item-name list fetched: {n} names");
                    self.static_names = load_static_names().unwrap_or_default();
                }
                Err(e) => eprintln!("warning: GGG item-name list unavailable ({e:#}); using name guesses"),
            }
        }
        let mut fresh = NinjaCache::new(&self.league, &self.category);
        // The saved list may have been updated since (`lists.rs`): use its
        // names and categories as they are now.
        let saved = std::fs::read_to_string(static_names_path()).unwrap_or_default();
        fresh.static_names = parse_static_names(&saved).unwrap_or_else(|_| self.static_names.clone());
        let extra = new_groups(&saved);
        let extra = extra.iter().map(String::as_str).filter(|g| !known_empty(&self.league, g));
        for group in GROUPS.iter().copied().chain(extra) {
            let url = format!(
                "https://poe.ninja/poe2/api/economy/exchange/current/overview?league={}&type={}",
                crate::trade::url_part(&self.league),
                crate::trade::url_part(group),
            );
            let got = client
                .get(&url)
                .send()
                .context("contacting poe.ninja")
                .and_then(|r| r.error_for_status().context("poe.ninja rejected the request"))
                .and_then(|r| r.text().context("reading poe.ninja response"));
            match got.and_then(|body| fresh.ingest(group, &body)) {
                Ok(0) if !GROUPS.contains(&group) => note_empty(&self.league, group),
                Ok(n) if !GROUPS.contains(&group) => eprintln!("[ninja] category from GGG's list: {group}, {n} prices"),
                Ok(_) => {}
                // Currency feeds the conversion rates: without it, fail.
                Err(e) if group == "Currency" => return Err(e),
                Err(e) => eprintln!("warning: poe.ninja group {group} skipped ({e:#})"),
            }
        }
        self.map = fresh.map;
        self.names = fresh.names;
        self.currency_names = fresh.currency_names;
        self.static_names = fresh.static_names;
        let snap = MarketSnapshot { rows: fresh.market.clone(), when: std::time::SystemTime::now(), league: self.league.clone() };
        if let Ok(mut m) = MARKET.lock() {
            *m = Some(snap.clone());
            MARKET_READ.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if !cfg!(test) {
            save_market(&market_path(), &snap);
        }
        self.market = fresh.market;
        self.fetched_at = Some(Instant::now());
        Ok(())
    }

    /// poe.ninja counts a young league in exalted (or chaos) instead of
    /// divines (1.0's first day, 2026-12-11; every older league: divine).
    /// Turn such a reply into divines here, so nothing after this can
    /// mistake "100 exalted" for "100 divines". Every line's value is in
    /// the league's own unit, so the Divine Orb's line IS the rate. No
    /// divine price yet: the reply stays as it is, in its own unit.
    fn count_in_divines(&mut self, ov: &mut Overview) {
        let Some(unit) = ov.core.primary.clone().filter(|p| p != "divine") else { return };
        let value = |id: &str| ov.lines.iter().find(|l| l.id == id).and_then(|l| l.primary_value).filter(|v| *v > 0.0);
        let per_unit = ov.core.rates.get("divine").copied().filter(|r| *r > 0.0);
        let known = self.divine_in.as_ref().filter(|(u, _)| *u == unit).map(|(_, r)| *r);
        let Some(per_div) = value("divine").or(known).or(per_unit.map(|r| 1.0 / r)) else { return };
        let mut rates = HashMap::new();
        for id in ["exalted", "chaos"] {
            let units = if id == unit {
                Some(per_div)
            } else {
                value(id).map(|v| per_div / v).or(ov.core.rates.get(id).map(|r| r * per_div))
            };
            if let Some(u) = units.filter(|u| *u > 0.0) {
                rates.insert(id.to_string(), u);
            }
        }
        for l in ov.lines.iter_mut() {
            l.primary_value = l.primary_value.map(|v| v / per_div);
            l.volume_primary_value = l.volume_primary_value.map(|v| v / per_div);
        }
        ov.core.rates = rates;
        ov.core.primary = Some("divine".into());
        self.divine_in = Some((unit, per_div));
    }

    /// Add one group's overview response. Pure apart from `self`, so the
    /// saved probe responses can drive the tests offline. Returns how many
    /// lines the group had.
    pub fn ingest(&mut self, group: &str, body: &str) -> Result<usize> {
        let mut ov: Overview = serde_json::from_str(body).context("parsing poe.ninja response")?;
        self.count_in_divines(&mut ov);
        let mut names: HashMap<String, String> =
            ov.core.items.iter().chain(&ov.items).map(|i| (i.id.clone(), i.name.clone())).collect();
        if group == "Currency" {
            for (slug, name) in SLUG_NAMES {
                names.entry((*slug).to_string()).or_insert_with(|| (*name).to_string());
            }
        }
        crate::icons::remember_links(ov.items.iter().filter_map(|i| Some((i.id.as_str(), i.name.as_str(), i.image.as_deref()?))));
        let primary = ov.core.primary.clone().unwrap_or_else(|| "divine".into());
        let ex_per_div = ov.core.rates.get("exalted").copied();
        let chaos_per_div = ov.core.rates.get("chaos").copied();
        for line in &ov.lines {
            // Market view: each item once, named, under the group it
            // belongs to (Currency comes first, so core items stay there).
            let full = ov.items.iter().find(|i| i.id == line.id).map(|i| &i.name);
            if let Some(name) = full.or_else(|| names.get(&line.id)) {
                if primary == "divine" && !self.market.iter().any(|m| m.id == line.id) {
                    if let Some(pv) = line.primary_value.filter(|v| *v > 0.0) {
                        self.market.push(MarketRow {
                            id: line.id.clone(),
                            name: name.clone(),
                            group: group.to_string(),
                            divine: pv,
                            exalted_per_divine: ex_per_div,
                            change_7d: line.sparkline.as_ref().and_then(|s| s.total_change),
                            spark: line.sparkline.as_ref().map(|s| s.data.clone()).unwrap_or_default(),
                            volume: line.volume_primary_value.unwrap_or(0.0),
                            pair: line.max_volume_currency.clone(),
                            pair_rate: line.max_volume_rate.filter(|r| *r > 0.0),
                            chaos_per_divine: chaos_per_div,
                        });
                    }
                }
            }
        }
        let count = ov.lines.len();
        for line in ov.lines {
            let pv = line
                .primary_value
                .or_else(|| ov.core.rates.get(&line.id).copied())
                .unwrap_or(0.0);
            let info = PriceInfo {
                primary: primary.clone(),
                primary_value: pv,
                exalted_value: in_units(&ov.core.rates, primary.as_str(), "exalted", pv),
                chaos_value: in_units(&ov.core.rates, primary.as_str(), "chaos", pv),
                change_7d: line.sparkline.and_then(|s| s.total_change),
            };
            // The same core items (divine/exalted/chaos) appear in every
            // group's header; only the group a line belongs to names it.
            if let Some(name) = names.get(&line.id) {
                self.names.insert(name.to_lowercase(), line.id.clone());
                if group == "Currency" {
                    self.currency_names.push(name.clone());
                }
            }
            self.map.entry(line.id).or_insert(info);
        }
        Ok(count)
    }

    /// An item wasn't found: fetch GGG's name list and poe.ninja's prices
    /// afresh so new items (a patch, a new league) are picked up on the
    /// spot (2026-11-16: "a way for the list to fetch for it
    /// automatically"). At most once per MISS_REFETCH_COOLDOWN, so a run of
    /// genuinely unpriced items never hammers either site. True = fetched.
    pub fn refetch_on_miss(&mut self, name: &str) -> bool {
        if self.last_miss_refetch.is_some_and(|t| t.elapsed() < MISS_REFETCH_COOLDOWN) {
            return false;
        }
        self.last_miss_refetch = Some(Instant::now());
        eprintln!("[ninja] '{name}' not found — fetching GGG's name list and poe.ninja prices afresh");
        match refresh_static_names() {
            Ok(n) => {
                eprintln!("[ninja] GGG item-name list: {n} names");
                if let Ok(names) = load_static_names() {
                    self.static_names = names;
                }
            }
            Err(e) => eprintln!("warning: GGG item-name list fetch failed ({e:#})"),
        }
        forget_empty(&self.league); // ask about every category again
        if let Err(e) = self.refresh() {
            eprintln!("warning: poe.ninja re-fetch failed, serving cached data ({e:#})");
        }
        true
    }

    /// Refresh only if stale; on refresh failure, keep serving old data.
    pub fn ensure_fresh(&mut self, ttl: Duration) -> Result<()> {
        if !self.is_stale(ttl) {
            return Ok(());
        }
        if let Err(e) = self.refresh() {
            if self.fetched_at.is_none() {
                return Err(e);
            }
            eprintln!("warning: refresh failed, serving cached data ({e:#})");
        }
        Ok(())
    }

    /// Currency-group display names (conversion rates and the fallback
    /// currency recogniser use these).
    pub fn known_names(&self) -> Vec<String> {
        self.currency_names.clone()
    }

    /// Every price by id. The ids are the trade site's own short currency
    /// names too ("chance", "alch", "gcp"), as listings spell them.
    pub fn prices_by_id(&self) -> impl Iterator<Item = (&String, &PriceInfo)> {
        self.map.iter()
    }

    /// Price for an in-game name, from any group: the spelled-out names
    /// first, then the slug rule.
    pub fn lookup(&self, name: &str) -> Option<PriceInfo> {
        self.map.get(&self.id_for(name)).cloned()
    }

    /// poe.ninja id for an in-game name: poe.ninja's own names, then GGG's
    /// name list, then the slug rule.
    fn id_for(&self, name: &str) -> String {
        let key = name.trim().to_lowercase();
        self.names
            .get(&key)
            .or_else(|| self.static_names.get(&key))
            .cloned()
            .unwrap_or_else(|| slugify(name))
    }

    /// Is this an exchange item (currency, fragment, rune, omen, …) by GGG's
    /// own list or poe.ninja's? Such items take the poe.ninja route with the
    /// Open-on-Trade fallback, never the gear search.
    pub fn is_exchange_name(&self, name: &str) -> bool {
        let key = name.trim().to_lowercase();
        self.static_names.contains_key(&key) || self.map.contains_key(&self.id_for(name))
    }
}

/// Minimum gap between two miss-triggered re-fetches.
pub const MISS_REFETCH_COOLDOWN: Duration = Duration::from_secs(10 * 60);

/// Where GGG's item-name list is cached (next to the stats catalog).
pub fn static_names_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    std::path::PathBuf::from(format!("{home}/.cache/exiled-overlay/trade-static.json"))
}

/// Parse GGG's trade static data (/api/trade2/data/static) into
/// lowercased name -> id. Validated: fewer than 100 names = drifted shape.
pub fn parse_static_names(body: &str) -> Result<HashMap<String, String>> {
    let v: serde_json::Value = serde_json::from_str(body).context("parsing GGG static data")?;
    let mut out = HashMap::new();
    for group in v["result"].as_array().context("GGG static data has no result list")? {
        for e in group["entries"].as_array().into_iter().flatten() {
            if let (Some(id), Some(text)) = (e["id"].as_str(), e["text"].as_str()) {
                if id != "sep" {
                    out.insert(text.trim().to_lowercase(), id.to_string());
                }
            }
        }
    }
    anyhow::ensure!(out.len() >= 100, "GGG static data has only {} names — shape drift?", out.len());
    Ok(out)
}

fn load_static_names() -> Result<HashMap<String, String>> {
    parse_static_names(&std::fs::read_to_string(static_names_path())?)
}

/// Fetch → validate → atomic write of GGG's item-name list. Used by
/// --refresh-static and the one automatic first-run fetch.
pub fn refresh_static_names() -> Result<usize> {
    let (body, n) = fetch_static_body()?;
    crate::lists::store(&static_names_path(), &body)?;
    Ok(n)
}

/// Fetch GGG's item-name list and validate it (not written anywhere).
pub fn fetch_static_body() -> Result<(String, usize)> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(crate::trade::UA)
        .timeout(Duration::from_secs(30))
        .build()?;
    let body = client
        .get("https://www.pathofexile.com/api/trade2/data/static")
        .send()
        .context("requesting GGG static data")?
        .error_for_status()
        .context("GGG static data request failed")?
        .text()?;
    let n = parse_static_names(&body).context("NOT caching GGG static data")?.len();
    Ok((body, n))
}

/// Convert a divine price into another currency with poe.ninja's rate.
/// The rate is units PER divine, so this MULTIPLIES. (The old exalted
/// line divided — the exalted figure came out ~300,000× too small.)
fn in_units(rates: &HashMap<String, f64>, primary: &str, unit: &str, pv: f64) -> Option<f64> {
    if primary != "divine" {
        return None;
    }
    let per_div = rates.get(unit).copied().filter(|r| *r > 0.0)?;
    Some(pv * per_div)
}

#[cfg(test)]
mod market_tests {
    use super::*;

    #[test]
    fn the_market_is_saved_and_read_back_for_the_next_start() {
        let dir = std::env::temp_dir().join(format!("market-save-{}", std::process::id()));
        let path = dir.join("market.json");
        let row = MarketRow {
            id: "divine".into(), name: "Divine Orb".into(), group: "Currency".into(), divine: 1.0,
            exalted_per_divine: Some(400.0), change_7d: Some(-2.5), spark: vec![Some(0.0), None, Some(-2.5)],
            volume: 1234.0, pair: Some("exalted".into()), pair_rate: Some(400.0), chaos_per_divine: Some(30.0),
        };
        let snap = MarketSnapshot { rows: vec![row.clone()], when: std::time::SystemTime::now(), league: "Fate of the Vaal".into() };
        save_market(&path, &snap);
        let back = read_market(&path).expect("read back");
        assert_eq!(back.rows, vec![row]);
        assert_eq!(back.league, snap.league);
        assert_eq!(back.when, snap.when);
        std::fs::write(&path, "{ half a file").unwrap();
        assert!(read_market(&path).is_none(), "a broken file is ignored, never a crash");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real divine-based numbers rewritten in exalted, as poe.ninja counts
    /// a new league: the same prices, rates and volumes must come out.
    #[test]
    fn a_league_counted_in_exalted_gives_the_same_prices() {
        let load = |g: &str| -> serde_json::Value {
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("test-data/ninja-groups/{g}.json")).unwrap()).unwrap();
            v.get("body").cloned().unwrap_or(v)
        };
        let per_div = 551.6; // exalted per divine in that file
        let mut want = NinjaCache::new("Standard", "Currency");
        let mut got = NinjaCache::new("Standard", "Currency");
        for g in ["Currency", "Essences"] {
            let mut v = load(g);
            want.ingest(g, &v.to_string()).unwrap();
            v["core"]["primary"] = "exalted".into();
            v["core"]["rates"] = serde_json::json!({});
            for l in v["lines"].as_array_mut().unwrap() {
                for k in ["primaryValue", "volumePrimaryValue"] {
                    if let Some(x) = l[k].as_f64() {
                        l[k] = (x * per_div).into();
                    }
                }
            }
            got.ingest(g, &v.to_string()).unwrap();
        }
        let close = |a: f64, b: f64| (a - b).abs() <= 0.01 * b.abs();
        assert_eq!(got.market.len(), want.market.len());
        for (a, b) in got.market.iter().zip(&want.market) {
            assert_eq!(a.id, b.id);
            assert!(close(a.divine, b.divine) && close(a.volume, b.volume), "{}", a.id);
            assert!(close(a.exalted_per_divine.unwrap(), per_div));
        }
        // (The old file's chaos rate and chaos line agree to within 1%.)
        assert!(close(got.market[0].chaos_per_divine.unwrap(), want.market[0].chaos_per_divine.unwrap()));
        let d = got.lookup("Divine Orb").unwrap();
        assert_eq!(d.primary, "divine");
        assert!(close(d.primary_value, 1.0));
    }

    /// poe.ninja's real reply on 1.0's first day, and the hours after it:
    /// prices in exalted but no divine trade yet. Never shown as divines.
    #[test]
    fn an_empty_or_divineless_league_is_not_misread() {
        let mut c = NinjaCache::new("New", "Currency");
        c.ingest("Currency", r#"{"core":{"items":[],"rates":{},"primary":"exalted","secondary":"divine"},"lines":[],"items":[]}"#).unwrap();
        assert!(c.market.is_empty());
        c.ingest("Currency", r#"{"core":{"items":[{"id":"chaos","name":"Chaos Orb"}],"rates":{},"primary":"exalted"},"lines":[{"id":"chaos","primaryValue":12.0}],"items":[]}"#).unwrap();
        assert!(c.market.is_empty(), "no divine rate: not in the Market yet");
        let p = c.lookup("Chaos Orb").unwrap();
        assert_eq!((p.primary.as_str(), p.primary_value), ("exalted", 12.0));
        assert!(!crate::pipeline::rates_from_cache(&c).per_divine.contains_key("chaos"), "12 exalted is not 12 divines");
    }

    #[test]
    fn market_rows_come_from_every_group_once_with_names_and_volume() {
        let mut c = NinjaCache::new("Standard", "Currency");
        for g in ["Currency", "Essences", "Ritual"] {
            let body = std::fs::read_to_string(format!("{}/test-data/ninja-groups/{g}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            let body = v.get("body").map(|b| b.to_string()).unwrap_or(body);
            c.ingest(g, &body).unwrap();
        }
        let m = &c.market;
        assert!(m.len() > 100, "{} rows", m.len());
        let mut ids: Vec<&str> = m.iter().map(|r| r.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), m.len(), "each item once");
        let div = m.iter().find(|r| r.id == "divine").expect("divine listed");
        assert_eq!(div.group, "Currency");
        assert_eq!(div.name, "Divine Orb");
        assert!(m.iter().any(|r| r.group == "Essences" && r.name.contains("Essence")));
        assert!(m.iter().all(|r| r.divine > 0.0 && !r.name.is_empty()));
        assert!(m.iter().any(|r| r.volume > 0.0 && r.spark.len() == 7));
        assert!(m.iter().any(|r| r.pair.is_some() && r.pair_rate.is_some()));
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    #[test]
    fn slugs_match_ninja_ids() {
        assert_eq!(slugify("Atziri's Soul Core of Alacrity"), "atziris-soul-core-of-alacrity");
        assert_eq!(slugify("Uncut Spirit Gem (Level 20)"), "uncut-spirit-gem-20");
        assert_eq!(slugify("Uncut Support Gem (Level 3)"), "uncut-support-gem-3");
        assert_eq!(slugify("Omen of Sinistral Exaltation"), "omen-of-sinistral-exaltation");
        assert_eq!(slugify("Greater Essence of Flames"), "greater-essence-of-flames");
        assert_eq!(slugify("  Divine Orb "), "divine-orb");
    }

    /// Feed the saved 2026-11-16 poe.ninja responses through ingest, with
    /// GGG's saved name list as the dictionary.
    fn cache_from_probe() -> NinjaCache {
        let mut c = NinjaCache::new("Forbidden Rites", "Currency");
        c.static_names = parse_static_names(
            &std::fs::read_to_string("test-data/trade2-static-2026-11-16.json").unwrap(),
        )
        .unwrap();
        for g in GROUPS {
            let body = std::fs::read_to_string(format!("test-data/ninja-groups/{g}.json")).unwrap();
            c.ingest(g, &body).unwrap();
        }
        c
    }

    #[test]
    fn every_group_prices_by_in_game_name() {
        let c = cache_from_probe();
        // Base currency (named + short-code dictionary).
        assert!(c.lookup("Divine Orb").is_some());
        assert!(c.lookup("Orb of Alchemy").is_some());
        // Other groups, by slug rule.
        for name in ["Uncut Spirit Gem (Level 20)", "Uncut Skill Gem (Level 12)", "Omen of Light",
                     "Atziri's Soul Core of Alacrity", "Essence of the Breach", "Breach Splinter",
                     // Fragments (names from GGG's trade static list).
                     "Breachlord Sac", "The Trialmaster's Reliquary Key", "Kulemak's Invitation",
                     "Simulacrum Splinter", "Ancient Crisis Fragment", "Deadly Fate", "Origin Core"] {
            assert!(c.lookup(name).is_some(), "{name}");
        }
        assert!(c.lookup("Not An Item").is_none());
    }

    #[test]
    fn real_fragment_and_splinter_pastes_price_from_ninja() {
        // Real in-game copies (2026-11-16). Map Fragments copy as
        // "Rarity: Normal" (the white-item route); splinters and pinnacle
        // keys as "Rarity: Currency" (the currency route).
        let c = cache_from_probe();
        for (file, want) in [
            ("fragment-ravens-reflection", "Raven's Reflection"),
            ("fragment-kulemaks-invitation", "Kulemak's Invitation"),
            ("splinter-simulacrum", "Simulacrum Splinter"),
            ("splinter-breach", "Breach Splinter"),
            ("pinnacle-key-weathered-crisis-fragment", "Weathered Crisis Fragment"),
        ] {
            let t = std::fs::read_to_string(format!("test-items/{file}.txt")).unwrap();
            let name = crate::item_text::extract_currency_name(&t, &c.known_names())
                .or_else(|| crate::item_text::normal_item_name(&t))
                .unwrap();
            assert_eq!(name, want);
            assert!(c.lookup(&name).is_some(), "{want} not priced");
        }
    }

    #[test]
    fn exalted_and_chaos_multiply_by_the_rate() {
        // Saved probe: 551.6 exalted and 10.25 chaos per divine.
        let c = cache_from_probe();
        let div = c.lookup("Divine Orb").unwrap();
        assert!((div.exalted_value.unwrap() - 551.6).abs() < 0.01);
        assert!((div.chaos_value.unwrap() - 10.25).abs() < 0.01);
        // An exalted orb is worth ~1 exalted, not 1/300000 of one.
        let ex = c.lookup("Exalted Orb").unwrap();
        assert!((ex.exalted_value.unwrap() - 1.0).abs() < 0.01);
    }

    #[test]
    fn real_ancient_liquid_envy_is_a_ninja_miss() {
        // Real paste (2026-11-16): recognised as currency, but
        // poe.ninja does not list it (too few trades) — the pipeline then
        // shows the "not enough data" message with an Open on Trade link.
        let t = std::fs::read_to_string("test-items/ancient-liquid-envy.txt").unwrap();
        let c = cache_from_probe();
        let name = crate::item_text::extract_currency_name(&t, &c.known_names()).unwrap();
        assert_eq!(name, "Ancient Liquid Envy");
        assert!(c.lookup(&name).is_none());
        assert!(c.lookup("Liquid Envy").is_some());
    }

    #[test]
    fn real_support_gem_pastes_route_right() {
        // Real pastes (2026-11-16).
        let c = cache_from_probe();
        let read = |f: &str| std::fs::read_to_string(format!("test-items/{f}.txt")).unwrap();
        // Uncut support: currency route, priced by level.
        let t = read("uncut-support-gem-5");
        let n = crate::item_text::extract_currency_name(&t, &c.known_names()).unwrap();
        assert!(c.lookup(&n).is_some(), "{n}");
        // Lineage support: support-gem route, priced on poe.ninja.
        let n = crate::item_text::support_gem_name(&read("support-gem-dominus-grasp")).unwrap();
        assert_eq!(n, "Dominus' Grasp");
        assert!(c.lookup(&n).is_some());
        // Ordinary supports: not on poe.ninja -> exact-name panel search.
        for (f, want) in [("support-gem-crystalline-shards", "Crystalline Shards"),
                          ("support-gem-accelerated-growth-ii", "Accelerated Growth II")] {
            let n = crate::item_text::support_gem_name(&read(f)).unwrap();
            assert_eq!(n, want);
            assert!(c.lookup(&n).is_none());
        }
        // Skill gems are not support gems (held for discussion).
        assert!(crate::item_text::support_gem_name(&read("high-level-skill-gem")).is_none());
        assert_eq!(crate::panel_item::rarity_filter("Gem"), None);
        assert_eq!(crate::panel_item::rarity_filter("Rare").as_deref(), Some("rare"));
    }

    #[test]
    fn ggg_name_list_fills_the_gaps() {
        let c = cache_from_probe();
        // Names the slug rule and the hand list used to miss.
        for name in ["Orb of Augmentation", "Scroll of Wisdom", "Oisín's Oath"] {
            assert!(c.lookup(name).is_some(), "{name}");
        }
        // Every poe.ninja item GGG names is now found by its in-game name.
        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string("test-data/trade2-static-2026-11-16.json").unwrap()).unwrap();
        let mut missed = vec![];
        for g in v["result"].as_array().unwrap() {
            for e in g["entries"].as_array().unwrap() {
                let (Some(id), Some(text)) = (e["id"].as_str(), e["text"].as_str()) else { continue };
                if c.map.contains_key(id) && c.lookup(text).is_none() { missed.push(text.to_string()); }
            }
        }
        assert!(missed.is_empty(), "{missed:?}");
        // Exchange items poe.ninja doesn't price are still recognised.
        assert!(c.is_exchange_name("Ancient Liquid Envy"));
        assert!(!c.is_exchange_name("Lament Amulet"));
    }

    /// Found 2026-12-21: Scarlet Hide (a real copy) said
    /// "not enough trades" though poe.ninja prices it, because its category
    /// is newer than our list. The category must come from GGG's list.
    #[test]
    fn a_category_the_game_adds_is_found_by_itself() {
        let ggg = r#"{"result":[
            {"id":"Currency","entries":[{"id":"alch","text":"Orb of Alchemy"}]},
            {"id":"Forgemarks","label":"Forgemarks & Bloodmarks","entries":[{"id":"sep","text":""},{"id":"scarlet-hide","text":"Scarlet Hide"}]},
            {"id":"NextLeague","entries":[{"id":"new-thing","text":"New Thing"}]},
            {"id":"Misc","label":null,"entries":[]}]}"#;
        assert_eq!(new_groups(ggg), vec!["Forgemarks", "NextLeague"], "known and empty ones left out");
        assert!(new_groups("not json").is_empty());

        // poe.ninja's real reply for the item, 2026-12-21.
        let mut c = NinjaCache::new("L", "Currency");
        c.static_names.clear(); // poe.ninja's own names are enough
        let n = c.ingest("Forgemarks", r#"{"core":{"items":[],"rates":{"exalted":303.9,"chaos":24.37},"primary":"divine","secondary":"chaos"},
            "lines":[{"id":"scarlet-hide","primaryValue":0.003767,"volumePrimaryValue":3.14,"maxVolumeCurrency":"exalted","maxVolumeRate":0.8735,"sparkline":{"totalChange":23.16,"data":[26.39,23.16]}}],
            "items":[{"id":"scarlet-hide","name":"Scarlet Hide"}]}"#).unwrap();
        assert_eq!(n, 1);
        let copy = std::fs::read_to_string("test-items/scarlet-hide.txt").unwrap();
        let name = crate::item_text::extract_currency_name(&copy, &c.known_names()).unwrap();
        let ex = c.lookup(&name).unwrap().exalted_value.unwrap();
        assert!((ex - 1.145).abs() < 0.01, "{ex}");
        assert_eq!(c.market[0].group, "Forgemarks", "and it's in the Market");
        // A category poe.ninja has nothing for.
        assert_eq!(c.ingest("Vaal", r#"{"core":{"items":[],"rates":{},"primary":"chaos","secondary":"divine"},"lines":[],"items":[]}"#).unwrap(), 0);
    }

    #[test]
    fn empty_categories_rest_until_an_item_is_missing() {
        assert!(!known_empty("Test League", "Vaal"));
        note_empty("Test League", "Vaal");
        assert!(known_empty("Test League", "Vaal"));
        assert!(!known_empty("Next League", "Vaal"), "each league asks for itself");
        forget_empty("Test League");
        assert!(!known_empty("Test League", "Vaal"));
    }

    #[test]
    fn miss_refetch_is_rate_limited() {
        // A refetch inside the cooldown does nothing (no network touched).
        let mut c = cache_from_probe();
        c.last_miss_refetch = Some(Instant::now());
        assert!(!c.refetch_on_miss("Some New Omen"));
        assert!(c.lookup("Divine Orb").is_some(), "cache untouched");
    }

    #[test]
    fn real_uncut_gem_paste_prices_by_level() {
        // Real in-game copy: "Uncut Spirit Gem (Level 20)", Rarity: Currency.
        // The level is part of the name, so the currency path prices it
        // directly (poe.ninja tracks every level separately).
        let t = std::fs::read_to_string("test-items/level-20-uncut-gem.txt").unwrap();
        let c = cache_from_probe();
        let name = crate::item_text::extract_currency_name(&t, &c.known_names()).unwrap();
        assert_eq!(name, "Uncut Spirit Gem (Level 20)");
        assert!(c.lookup(&name).unwrap().primary_value > 0.0);
    }

    #[test]
    fn seven_day_change_rides_along_and_rates_stay_currency_only() {
        let c = cache_from_probe();
        let gem = c.lookup("Uncut Skill Gem (Level 12)").unwrap();
        assert_eq!(gem.change_7d, Some(16.19)); // value in the saved probe
        // known_names = the Currency group only (feeds conversion rates).
        let names = c.known_names();
        assert!(names.iter().any(|n| n == "Exalted Orb"));
        assert!(!names.iter().any(|n| n.contains("Soul Core")));
    }
}
