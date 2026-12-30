// trade.rs — GGG trade2 search + fetch client with rate limiting.
//
// Endpoint family (pinned by probe + PoEDB docs, 2026-11-10):
//   POST https://www.pathofexile.com/api/trade2/search/<LEAGUE>   body = query JSON
//   GET  https://www.pathofexile.com/api/trade2/fetch/<hash,hash,...>?query=<search-id>
//
// Query shape (documented at PoEDB API:Trade, matches the official example):
//   { "query": { "status": {"option":"available"},   (was "online" until 2026-11-16)
//                "name": ..., "type": ...,
//                "stats": [ { "type":"and", "filters": [
//                    {"id":"explicit.stat_X", "value":{"min":..,"max":..},
//                     "disabled": false} ] } ],
//                "filters": { "type_filters": { "filters": {
//                    "rarity": {"option":"rare"} } } } },
//     "sort": {"price":"asc"} }
//
// Rate limits (contract probed live 2026-11-11):
//   FOUR comma-delimited rules arrive in X-Rate-Limit-Ip (5/10s, 15/60s,
//   30/300s, 600/21600s — escalating jail timeouts). X-Rate-Limit-Ip-State is
//   the live per-rule scoreboard (used:period:penalty-seconds); a 429 also
//   carries Retry-After. We sleep BEFORE exceeding and back off during any
//   active penalty — NEVER HAMMER (design rule: penalties grow if you fight).

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const BASE: &str = "https://www.pathofexile.com/api/trade2";

// ------------------------------------------------ names in web addresses --
// Security review item 6 (2026-12-26): the league name comes from GGG's
// list or from the user's settings file, and went into web addresses with
// only its spaces changed (or not at all). A name holding "/", "?", "#" or
// "&" would have changed WHERE the request went (another page of the trade
// site, a cut-off address). Now every name is encoded the one strict way:
// letters, digits and - _ ~ stay; everything else, the dot included,
// becomes %XX. Real league names (letters, digits, spaces) give exactly
// the same addresses as before.

/// One piece of a web address (a path part or a query value), made safe.
pub fn url_part(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A league name that can go into a trade-site address. Empty, or dots
/// only, would make the address point somewhere else (web addresses
/// treat "." and ".." as "this folder" and "the folder above", even when
/// encoded), so those are refused before anything is sent.
pub fn league_ok(league: &str) -> std::result::Result<(), String> {
    if league.trim().is_empty() || league.chars().all(|c| c == '.') {
        return Err(format!("The league name \"{league}\" can't be used on the trade site. Pick a league in the panel's league list."));
    }
    Ok(())
}

/// The trade API's search address for a league.
fn search_url(league: &str) -> String {
    format!("{BASE}/search/{}", url_part(league))
}

/// The trade API's sales-history address for a league.
fn sales_url(league: &str) -> String {
    format!("{BASE}/history/{}", url_part(league))
}

/// The trade API's fetch address: listing ids and the search id come from
/// GGG's own reply; they are encoded the same way all the same.
fn fetch_url(hashes: &[String], query_id: &str) -> String {
    let ids: Vec<String> = hashes.iter().map(|h| url_part(h)).collect();
    format!("{BASE}/fetch/{}?query={}", ids.join(","), url_part(query_id))
}

/// Listing status for every price search AND the deep link. "available"
/// = players online now PLUS merchant (instant-buyout) listings. Live
/// probe 2026-11-16: online-only found 1 four-socket body armour,
/// merchants 1457, "available" 1458 — the union. Online-only made
/// the market look empty. Design choice 2026-11-16.
pub const SEARCH_STATUS: &str = "available";

/// Instant-buyout (merchant) listings only: white items are priced on
/// these (2026-12-21). Probe that day, white Heavy Belt: the ten
/// cheapest "available" were message-the-seller listings at 1 regal / 1 ex,
/// some a week old, while instant buyout sold for 10 ex to 1 chaos.
pub const INSTANT_STATUS: &str = "securable";
/// Fewer instant-buyout listings than this: search both kinds instead.
pub const MIN_INSTANT: u64 = 3;
pub(crate) const UA: &str = "exiled-overlay/0.1 (personal price-check tool)";
/// Fetch accepts at most 10 listing hashes per request.
const FETCH_BATCH: usize = 10;

// ------------------------------------------------------------- query types --

/// One stat filter. Ratified defaults (2026-11-10): enabled with min/max
/// UNSET — search "has this mod at all", sort price asc. Tighten deliberately.
#[derive(Debug, Clone)]
pub struct StatFilter {
    pub id: String,
    pub enabled: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct SearchSpec {
    pub league: String,
    /// Which listings: `SEARCH_STATUS` or `INSTANT_STATUS`.
    pub status: &'static str,
    /// Exact-name constraint (uniques). None for rares — names are random.
    pub name: Option<String>,
    /// Base type ("Vile Robe", "Heavy Belt").
    pub item_type: Option<String>,
    /// "rare" / "unique" — lowercased rarity filter.
    pub rarity: Option<String>,
    /// trade2 category ("armour.chest") — rares search a category instead
    /// of an exact base type (see panel_item::search_scope).
    pub category: Option<String>,
    pub stats: Vec<StatFilter>,
    /// Weapon/defence property filters (DPS, APS, armour…).
    pub props: Vec<PropFilter>,
}

/// One item-property filter. These are NOT stats: trade2 files them under
/// query.filters.equipment_filters.filters.<id> = {min, max}. Ids are
/// probe-verified against /api/trade2/data/filters (2026-11-16): dps, pdps, edps, aps, crit,
/// reload_time, ar, ev, es. A filter with neither bound means nothing to
/// the site, so it is never sent.
#[derive(Debug, Clone, PartialEq)]
pub struct PropFilter {
    pub id: &'static str,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

/// The equipment_filters object for a set of property filters, or None
/// when no filter carries a bound. Shared by the API query and the
/// site deep link so both speak the same shape.
pub fn equipment_filters(props: &[PropFilter]) -> Option<serde_json::Value> {
    filters_in_group(props, "equipment_filters")
}

/// Which trade2 filter group a property filter id lives in: gem level and gem sockets are
/// misc_filters, quality is a type_filter, everything else equipment.
pub fn filter_group(id: &str) -> &'static str {
    match id {
        "gem_level" | "gem_sockets" => "misc_filters",
        // Waystone top lines (2026-11-18, ids from trade2-filters.json).
        "map_iir" | "map_packsize" | "map_rare_monsters" | "map_magic_monsters" | "map_bonus" | "map_revives" => "map_filters",
        "quality" => "type_filters",
        _ => "equipment_filters",
    }
}

/// The `{"filters": {...}}` object for the property filters of one group.
pub fn filters_in_group(props: &[PropFilter], group: &str) -> Option<serde_json::Value> {
    let mut eq = serde_json::Map::new();
    for p in props.iter().filter(|p| filter_group(p.id) == group) {
        let mut v = serde_json::Map::new();
        if let Some(min) = p.min {
            v.insert("min".into(), serde_json::json!(min));
        }
        if let Some(max) = p.max {
            v.insert("max".into(), serde_json::json!(max));
        }
        if !v.is_empty() {
            eq.insert(p.id.to_string(), serde_json::Value::Object(v));
        }
    }
    (!eq.is_empty()).then(|| serde_json::json!({ "filters": eq }))
}

pub fn build_query(spec: &SearchSpec) -> serde_json::Value {
    let filters: Vec<serde_json::Value> = spec
        .stats
        .iter()
        .filter(|s| s.enabled)
        .map(|s| {
            let mut f = serde_json::json!({ "id": s.id, "disabled": false });
            if s.min.is_some() || s.max.is_some() {
                let mut v = serde_json::json!({});
                if let Some(min) = s.min {
                    v["min"] = serde_json::json!(min);
                }
                if let Some(max) = s.max {
                    v["max"] = serde_json::json!(max);
                }
                f["value"] = v;
            }
            f
        })
        .collect();

    let mut query = serde_json::json!({
        "status": { "option": spec.status },
        "stats": [ { "type": "and", "filters": filters } ]
    });
    let q = query.as_object_mut().expect("query is an object");
    if let Some(n) = &spec.name {
        q.insert("name".into(), serde_json::json!(n));
    }
    if let Some(t) = &spec.item_type {
        q.insert("type".into(), serde_json::json!(t));
    }
    let mut filters = serde_json::Map::new();
    let mut tf = serde_json::Map::new();
    if let Some(r) = &spec.rarity {
        tf.insert("rarity".into(), serde_json::json!({ "option": r }));
    }
    if let Some(c) = &spec.category {
        tf.insert("category".into(), serde_json::json!({ "option": c }));
    }
    if let Some(serde_json::Value::Object(q)) = filters_in_group(&spec.props, "type_filters")
        .and_then(|v| v.get("filters").cloned())
    {
        tf.extend(q);
    }
    if !tf.is_empty() {
        filters.insert("type_filters".into(), serde_json::json!({ "filters": tf }));
    }
    if let Some(eq) = equipment_filters(&spec.props) {
        filters.insert("equipment_filters".into(), eq);
    }
    if let Some(misc) = filters_in_group(&spec.props, "misc_filters") {
        filters.insert("misc_filters".into(), misc);
    }
    if let Some(map) = filters_in_group(&spec.props, "map_filters") {
        filters.insert("map_filters".into(), map);
    }
    if !filters.is_empty() {
        q.insert("filters".into(), serde_json::Value::Object(filters));
    }

    serde_json::json!({ "query": query, "sort": { "price": "asc" } })
}

// ---------------------------------------------------------- response types --

#[derive(Debug, Deserialize)]
struct SearchResp {
    id: String,
    #[serde(default)]
    total: u64,
    #[serde(default)]
    result: Vec<String>,
}

pub struct SearchOutcome {
    pub id: String,
    pub total: u64,
    pub hashes: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
struct FetchResp {
    #[serde(default)]
    result: Vec<Listing>,
}

#[derive(Debug, Deserialize, Default)]
pub struct Listing {
    #[serde(default)]
    listing: ListingInner,
    #[serde(default)]
    item: ListingItem,
}

/// The listed item — only what the gear icon needs (its picture link and
/// which base / unique it is).
#[derive(Debug, Deserialize, Default)]
struct ListingItem {
    #[serde(default)]
    icon: Option<String>,
    #[serde(rename = "baseType", default)]
    base_type: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    rarity: String,
}

#[derive(Debug, Deserialize, Default)]
struct ListingInner {
    #[serde(default)]
    price: Option<Price>,
    /// When GGG indexed the listing, "2026-11-11T15:50:43Z" (UTC).
    #[serde(default)]
    indexed: Option<String>,
    #[serde(default)]
    account: AccountInner,
}

#[derive(Debug, Deserialize, Default)]
struct Price {
    #[serde(rename = "type", default)]
    listing_type: String,
    #[serde(default)]
    currency: String,
    #[serde(default)]
    amount: f64,
}

#[derive(Debug, Deserialize, Default)]
struct AccountInner {
    #[serde(default)]
    name: Option<String>,
}

impl Listing {
    // Read-only views for the panel (innards stay private).
/// (rarity, name, base, picture link) — to keep this listing's picture for
/// later (2026-11-18: every result teaches the overlay its base).
pub fn icon_parts(&self) -> Option<(&str, &str, &str, &str)> {
    let it = &self.item;
    Some((it.rarity.as_str(), it.name.as_str(), it.base_type.as_str(), it.icon.as_deref()?))
}

/// This listing's picture link, if it is the same base (and, for a
/// unique, the same unique) as the item being priced. Rares search their
/// whole category, so other bases in the results are skipped.
pub fn icon_link(&self, base: &str, unique_name: Option<&str>) -> Option<&str> {
    let it = &self.item;
    let same = it.base_type.eq_ignore_ascii_case(base) && unique_name.is_none_or(|n| it.name.eq_ignore_ascii_case(n));
    if same { it.icon.as_deref() } else { None }
}

pub fn price_parts(&self) -> Option<(f64, String, String)> {
    self.listing.price.as_ref().map(|p| (p.amount, p.currency.clone(), p.listing_type.clone()))
}

/// When the listing went up, as seconds since 1970 (UTC). None if GGG
/// sent no time or an odd one.
pub fn listed_utc(&self) -> Option<i64> {
    self.listing.indexed.as_deref().and_then(parse_iso_utc)
}

/// Only for folding one seller's listings together — never shown, logged
/// or saved (2026-11-18).
pub fn seller(&self) -> String {
    self.listing.account.name.clone().unwrap_or_else(|| "?".to_string())
}

#[cfg(any(test, feature = "dev-tools"))]
pub fn summary(&self) -> String {
        let price = match &self.listing.price {
            Some(p) => format!("{} {} ({})", trim_amount(p.amount), p.currency, p.listing_type),
            None => "no price".to_string(),
        };
        price // no seller name (2026-11-18)
    }
}

/// "2026-11-11T15:50:43Z" → seconds since 1970 (UTC). Only GGG's plain
/// form is accepted; anything else gives None (the age is then not shown).
pub fn parse_iso_utc(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    // Days from 1970-01-01 to the civil date (Howard Hinnant's method).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se)
}

#[cfg(any(test, feature = "dev-tools"))]
fn trim_amount(a: f64) -> String {
    if a.fract() == 0.0 {
        format!("{}", a as i64)
    } else {
        format!("{a:.1}")
    }
}

// ------------------------------------------------------------ rate limiter --
// Contract probed live 2026-11-11:
//   X-Rate-Limit-Ip:        "5:10:60,15:60:300,30:300:1800,600:21600:3600"
//                           = limit:period:timeout per comma-delimited rule.
//   X-Rate-Limit-Ip-State:  "6:10:60,6:60:0,6:300:0,7:21600:0"
//                           = used:period:penalty-seconds, same comma order.
// A 429 also carries Retry-After and an error body repeating the wait. We
// parse ALL rules and ALL state entries — the old limiter obeyed only the
// first rule and ate 429s the 15/60s window had every right to throw.

/// One rate-limit rule: N hits per `period_s`, else a `timeout_s` penalty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateRule {
    pub limit: u32,
    pub period_s: u32,
    pub timeout_s: u32,
}

/// One live scoreboard entry: hits absorbed this window, penalty remaining
/// (0 = window healthy, >0 = currently jailed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateState {
    pub used: u32,
    pub period_s: u32,
    pub penalty_s: u32,
}

/// Parses a full comma-delimited X-Rate-Limit-Ip header into rules.
/// Strict: one malformed entry voids the whole header (fail safe to blind pacing).
pub fn parse_rate_rules(h: &str) -> Option<Vec<RateRule>> {
    let mut out = Vec::new();
    for entry in h.split(',') {
        let mut it = entry.trim().split(':');
        let limit = it.next()?.trim().parse().ok()?;
        let period_s = it.next()?.trim().parse().ok()?;
        let timeout_s = it.next()?.trim().parse().ok()?;
        if it.next().is_some() {
            return None; // more than three fields = unknown format, refuse it
        }
        out.push(RateRule { limit, period_s, timeout_s });
    }
    if out.is_empty() { return None; }
    Some(out)
}

/// Parses a full comma-delimited X-Rate-Limit-Ip-State header into states.
/// Same strictness: malformed anywhere → None.
pub fn parse_rate_states(h: &str) -> Option<Vec<RateState>> {
    let mut out = Vec::new();
    for entry in h.split(',') {
        let mut it = entry.trim().split(':');
        let used = it.next()?.trim().parse().ok()?;
        let period_s = it.next()?.trim().parse().ok()?;
        let penalty_s = it.next()?.trim().parse().ok()?;
        if it.next().is_some() { return None; }
        out.push(RateState { used, period_s, penalty_s });
    }
    if out.is_empty() { return None; }
    Some(out)
}

/// Largest penalty currently active across all scoreboard entries —
/// this is what drives the panel countdown.
pub fn max_penalty(states: &[RateState]) -> u32 {
    states.iter().map(|s| s.penalty_s).max().unwrap_or(0)
}

/// Typed sentinel for the panel: a 429 is "rate limited — retry in Xs",
/// not a generic error. The pipeline can downcast this to arm the countdown.
#[derive(Debug)]
pub struct RateLimited {
    pub retry_after_secs: u64,
}

impl std::fmt::Display for RateLimited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "rate limited — retry in {}s", self.retry_after_secs)
    }
}

impl std::error::Error for RateLimited {}

/// Spare slots kept in EVERY window. 2026-11-16: user experience
/// first — the overlay must never walk a user into a lockout (GGG's grow
/// from 60 s to 5, 30 and 60 minutes). One stray click must never be the
/// request that tips a window over.
pub const SAFETY_MARGIN: u32 = 1;

/// One named rule set from a reply. Anonymous requests get "Ip"; with a
/// session cookie GGG also applies "Account". X-Rate-Limit-Rules lists
/// which sets apply; each has X-Rate-Limit-<Name> and -<Name>-State.
/// (Probe-verified 2026-11-19 with a real cookie: "Account,Ip",
/// Account 3:5:60.)
#[derive(Debug, Clone)]
struct RuleSet {
    name: String,
    rules: Vec<RateRule>,
    states: Vec<RateState>,
}

/// The overlay's own "please wait": it declined to send so every window
/// keeps its spare slot. Not a GGG refusal — nothing was spent.
#[derive(Debug)]
pub struct Cooldown {
    pub secs: u64,
}

impl std::fmt::Display for Cooldown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pacing searches to avoid a lockout — ready in {}s", self.secs)
    }
}

impl std::error::Error for Cooldown {}

/// Whole seconds from `now` until `t`, rounded up plus 1 s grace (our clock
/// and GGG's never agree exactly; late is safe, early is a lockout).
fn secs_until(now: Instant, t: Instant) -> u64 {
    let d = t.saturating_duration_since(now);
    if d.is_zero() { 0 } else { d.as_secs() + 1 }
}

/// Logged in (GGG applies its Account rules: 3 searches per 5 s, probe
/// 2026-11-19), our searches keep at least this many seconds apart. Then no
/// 5-second window ever holds more than 2: the Account limit with its spare
/// slot kept (2026-11-19: "build it", 3 s, logged-in only).
/// Anonymous searches are untouched.
pub const LOGGED_IN_GAP_S: u64 = 3;

struct RateLimiter {
    /// "search" or "fetch" — for the log lines.
    label: &'static str,
    /// LOGGED_IN_GAP_S for the search scoreboard; 0 (none) for fetch.
    gap_s: u64,
    /// The X-Rate-Limit-Policy name this scoreboard belongs to, once seen.
    policy: Option<String>,
    /// Rule sets learned from the server. Empty until the first reply.
    sets: Vec<RuleSet>,
    /// When each of OUR requests under this policy went out, oldest first.
    /// With these the wait is exact instead of "sleep a whole window".
    hits: VecDeque<Instant>,
    /// When the latest scoreboard arrived.
    last_reply: Option<Instant>,
    /// When the server's current penalty ends, if any.
    penalty_until: Option<Instant>,
}

impl RateLimiter {
    const fn new(label: &'static str, gap_s: u64) -> Self {
        RateLimiter {
            label,
            gap_s,
            policy: None,
            sets: Vec::new(),
            hits: VecDeque::new(),
            last_reply: None,
            penalty_until: None,
        }
    }

    fn penalty_remaining_at(&self, now: Instant) -> u64 {
        self.penalty_until.map(|d| secs_until(now, d)).unwrap_or(0)
    }

    /// GGG is applying Account rules here (a session cookie it accepts).
    fn logged_in(&self) -> bool {
        self.sets.iter().any(|s| s.name.eq_ignore_ascii_case("account") && !s.rules.is_empty())
    }

    /// The gap between our requests, when one applies (search, logged in).
    fn gap(&self) -> Option<u64> {
        (self.gap_s > 0 && self.logged_in()).then_some(self.gap_s)
    }

    /// Exact time left before the gap allows the next request.
    fn gap_remaining(&self, now: Instant) -> Duration {
        match (self.gap(), self.hits.back()) {
            (Some(g), Some(last)) => (*last + Duration::from_secs(g)).saturating_duration_since(now),
            _ => Duration::ZERO,
        }
    }

    /// Seconds the panel should count down after a 429.
    fn retry_after_secs(&self) -> u64 {
        self.penalty_remaining_at(Instant::now())
    }

    /// Seconds until `n` more requests fit inside every window of every
    /// rule set with SAFETY_MARGIN slots to spare. 0 = go now.
    fn wait_for(&self, n: u32, now: Instant) -> u64 {
        let mut wait = self.penalty_remaining_at(now);
        if self.sets.iter().all(|s| s.rules.is_empty()) {
            // Not taught yet (first request since launch): one at a time,
            // 2 s apart, until a reply brings the rules.
            if let Some(last) = self.hits.back() {
                wait = wait.max(secs_until(now, *last + Duration::from_secs(2)));
            }
            return wait;
        }
        if !self.gap_remaining(now).is_zero() {
            wait = wait.max(secs_until(now, now + self.gap_remaining(now)));
        }
        for set in &self.sets {
            for rule in &set.rules {
                let used = set
                    .states
                    .iter()
                    .find(|s| s.period_s == rule.period_s)
                    .map(|s| s.used)
                    .unwrap_or(0);
                wait = wait.max(self.rule_wait(rule, used, n, now));
            }
        }
        wait
    }

    /// One rule: the earliest moment `n` more requests fit under
    /// limit − SAFETY_MARGIN. Requests GGG counted that we did not send
    /// (the trade site in a browser, another tool, an overlay restart) are
    /// assumed to have happened at the last reply — we cannot know when,
    /// and assuming "recently" can only make us wait longer, never less.
    fn rule_wait(&self, rule: &RateRule, used: u32, n: u32, now: Instant) -> u64 {
        let period = Duration::from_secs(rule.period_s as u64);
        let cap = rule.limit.saturating_sub(SAFETY_MARGIN).max(1);
        let reply = self.last_reply.unwrap_or(now);
        let count_at = |t: Instant| self.count_at(rule, used, now, t);
        let mut moments: Vec<Instant> = vec![now];
        moments.extend(self.hits.iter().map(|h| *h + period).filter(|t| *t > now));
        if reply + period > now {
            moments.push(reply + period);
        }
        // Logged in, the press's searches go out spaced by the gap, so
        // plan them that way: search k at t + k·gap must fit with what's
        // already in its window plus the press's own earlier searches.
        // (Asking for all n at one moment never fit Account 3:5, and then
        // made every new item wait for the last search to leave the 5 s
        // window: "6 seconds every time" in testing, 2026-11-19.)
        if let Some(g) = self.gap() {
            let g = Duration::from_secs(g);
            let start = now + self.gap_remaining(now);
            let fits = |t: Instant| {
                (0..n).all(|k| {
                    let tk = t + g * k;
                    let mine_before = (0..k).filter(|j| tk.saturating_duration_since(t + g * *j) < period).count() as u32;
                    count_at(tk) + mine_before + 1 <= cap
                })
            };
            let mut cands: Vec<Instant> = vec![start];
            for m in &moments {
                for k in 0..n {
                    if let Some(c) = m.checked_sub(g * k) {
                        if c > start {
                            cands.push(c);
                        }
                    }
                }
            }
            cands.sort();
            for t in cands {
                if fits(t) {
                    return secs_until(now, t);
                }
            }
            return rule.period_s as u64 + 1;
        }
        moments.sort();
        for t in moments {
            if count_at(t) + n <= cap {
                return secs_until(now, t);
            }
        }
        // `n` alone is bigger than the window: a full empty window is the
        // best there is.
        rule.period_s as u64 + 1
    }

    /// How many requests one rule's window holds at moment `t`: ours, plus
    /// any GGG counted that we didn't send (assumed made at the last reply).
    fn count_at(&self, rule: &RateRule, used: u32, now: Instant, t: Instant) -> u32 {
        let period = Duration::from_secs(rule.period_s as u64);
        let reply = self.last_reply.unwrap_or(now);
        let ours_at_reply = self.hits.iter().filter(|h| **h <= reply && **h + period > reply).count() as u32;
        let unknown = used.saturating_sub(ours_at_reply);
        let ours = self.hits.iter().filter(|h| **h + period > t).count() as u32;
        let theirs = if reply + period > t { unknown } else { 0 };
        ours + theirs
    }

    /// The longest window's budget (the scarce one: for sales checks,
    /// 15 per 3 hours) with its spare slot kept: (requests left, seconds
    /// until one more comes back). None until a reply taught the rules.
    fn long_budget(&self, now: Instant) -> Option<(u32, Option<u64>)> {
        let (set, rule) = self
            .sets
            .iter()
            .flat_map(|s| s.rules.iter().map(move |r| (s, r)))
            .max_by_key(|(_, r)| r.period_s)?;
        let used = set.states.iter().find(|s| s.period_s == rule.period_s).map(|s| s.used).unwrap_or(0);
        let cap = rule.limit.saturating_sub(SAFETY_MARGIN);
        let count = self.count_at(rule, used, now, now);
        let period = Duration::from_secs(rule.period_s as u64);
        let mut moments: Vec<Instant> = self.hits.iter().map(|h| *h + period).filter(|t| *t > now).collect();
        if let Some(r) = self.last_reply.filter(|r| *r + period > now) {
            moments.push(r + period);
        }
        moments.sort();
        let back = moments.into_iter().find(|t| self.count_at(rule, used, now, *t) < count).map(|t| secs_until(now, t));
        Some((cap.saturating_sub(count), back))
    }

    /// Called right before a request. Refuses (Err = seconds to wait)
    /// rather than sleeping: a silent sleep looks like a frozen panel, and
    /// a frozen panel gets pressed again (2026-11-16 test).
    fn admit(&mut self, now: Instant) -> std::result::Result<(), u64> {
        let w = self.wait_for(1, now);
        if w > 0 {
            return Err(w);
        }
        self.hits.push_back(now);
        let keep = self
            .sets
            .iter()
            .flat_map(|s| s.rules.iter())
            .map(|r| r.period_s as u64)
            .max()
            .unwrap_or(21600);
        while let Some(first) = self.hits.front() {
            if now.saturating_duration_since(*first).as_secs() > keep {
                self.hits.pop_front();
            } else {
                break;
            }
        }
        Ok(())
    }

    /// One plain line per reply, so a lockout can always be explained
    /// afterwards: "Ip 3/5·10s 3/15·60s 9/30·300s 40/600·21600s".
    fn scoreboard_line(&self) -> String {
        self.sets
            .iter()
            .map(|set| {
                let windows = set
                    .rules
                    .iter()
                    .map(|r| {
                        let st = set.states.iter().find(|s| s.period_s == r.period_s);
                        let used = st.map(|s| s.used).unwrap_or(0);
                        let pen = st.map(|s| s.penalty_s).unwrap_or(0);
                        if pen > 0 {
                            format!("{used}/{}·{}s LOCKED {pen}s", r.limit, r.period_s)
                        } else {
                            format!("{used}/{}·{}s", r.limit, r.period_s)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("{} {}", set.name, windows)
            })
            .collect::<Vec<_>>()
            .join(" | ")
    }

    /// Feed the response headers in after EVERY request — 200s and 429s
    /// alike. The server is truth: whatever it says the wait is, that is
    /// the wait (state penalties and Retry-After corroborate each other).
    fn update(&mut self, headers: &reqwest::header::HeaderMap, now: Instant) {
        let read = |name: &str| -> Option<String> {
            headers.get(name).and_then(|v| v.to_str().ok()).map(|s| s.to_string())
        };
        // Guard: each scoreboard belongs to ONE GGG policy. If a reply names
        // a different policy, everything learned is for the wrong rules —
        // forget it and relearn from this reply (never pace on stale rules).
        if let Some(p) = read("X-Rate-Limit-Policy") {
            match &self.policy {
                Some(old) if *old != p => {
                    eprintln!("rate-limit [{}]: policy changed {old} -> {p}; relearning", self.label);
                    *self = RateLimiter::new(self.label, self.gap_s);
                    self.policy = Some(p);
                }
                None => self.policy = Some(p),
                _ => {}
            }
        }
        let listed: Option<Vec<String>> = read("X-Rate-Limit-Rules")
            .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect());
        // A set GGG no longer lists is dropped (a cookie that stopped
        // working: Account goes, and with it the logged-in gap). Only when
        // the header is there: a bare 429 lists nothing.
        if let Some(l) = &listed {
            self.sets.retain(|s| l.contains(&s.name));
        }
        let names: Vec<String> = listed.unwrap_or_else(|| vec!["Ip".to_string()]);
        let mut seen_state = false;
        let mut penalty = 0u32;
        for name in names {
            let rules = read(&format!("X-Rate-Limit-{name}")).and_then(|s| parse_rate_rules(&s));
            let Some(states) = read(&format!("X-Rate-Limit-{name}-State")).and_then(|s| parse_rate_states(&s)) else {
                continue;
            };
            seen_state = true;
            penalty = penalty.max(max_penalty(&states));
            match self.sets.iter().position(|s| s.name == name) {
                Some(i) => {
                    if let Some(r) = rules {
                        self.sets[i].rules = r;
                    }
                    self.sets[i].states = states;
                }
                None => {
                    let rules = rules.unwrap_or_default();
                    if !rules.is_empty() {
                        let summary = rules
                            .iter()
                            .map(|r| format!("{}/{}s", r.limit, r.period_s))
                            .collect::<Vec<_>>()
                            .join(", ");
                        eprintln!("rate-limit learned [{}] {name}: {} rule(s) — {summary}", self.label, rules.len());
                    }
                    self.sets.push(RuleSet { name, rules, states });
                }
            }
        }
        if seen_state {
            self.last_reply = Some(now);
            eprintln!("rate-limit [{}] {}", self.label, self.scoreboard_line());
            let retry_after = read("Retry-After").and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
            let wait = (penalty as u64).max(retry_after);
            if wait > 0 {
                eprintln!("rate-limit [{}]: {wait}s wait seen — arming back-off", self.label);
                self.penalty_until = Some(now + Duration::from_secs(wait));
            } else {
                self.penalty_until = None; // scoreboard says free — server is truth
            }
        } else if let Some(wait) = read("Retry-After").and_then(|s| s.trim().parse::<u64>().ok()) {
            if wait > 0 && self.penalty_remaining_at(now) < wait {
                self.penalty_until = Some(now + Duration::from_secs(wait));
            }
        }
    }
}

/// A refusal is logged in full (minus any cookie), so the rule that
/// tripped is always on record.
fn log_refusal(label: &str, headers: &reqwest::header::HeaderMap) {
    let shown: Vec<String> = headers
        .iter()
        .filter(|(k, _)| {
            let k = k.as_str();
            k.starts_with("x-rate-limit") || k == "retry-after"
        })
        .map(|(k, v)| format!("{k}: {}", v.to_str().unwrap_or("?")))
        .collect();
    eprintln!("rate-limit [{label}] REFUSED (429) — {}", shown.join(" ; "));
}

/// GGG rate-limits searching and fetching under SEPARATE policies with
/// different rules (live replies 2026-11-16: search "trade-search-request-
/// limit" windows 10s/60s/300s/21600s; fetch windows 4s/12s/300s/21600s).
/// One shared scoreboard let every fetch reply overwrite the search
/// counts, so the next search was paced by the wrong rules.
/// Sales checks (History → Sales) are a third policy, "trade-history-
/// request-limit" (Account 5/60 s, 10/10 min, 15/3 h; probe 2026-12-21),
/// with their own scoreboard: they never eat into searching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    Search,
    Fetch,
    History,
}

struct Limiters {
    search: RateLimiter,
    fetch: RateLimiter,
    history: RateLimiter,
}

impl Limiters {
    const fn new() -> Self {
        Limiters {
            search: RateLimiter::new("search", LOGGED_IN_GAP_S),
            fetch: RateLimiter::new("fetch", 0),
            history: RateLimiter::new("sales", 0),
        }
    }
    fn get(&mut self, p: Policy) -> &mut RateLimiter {
        match p {
            Policy::Search => &mut self.search,
            Policy::Fetch => &mut self.fetch,
            Policy::History => &mut self.history,
        }
    }
}

/// The scoreboards live as long as the overlay does. A fresh TradeClient
/// is built for every Search press; when the scoreboard lived inside it,
/// each press started blind and its first request ignored what the last
/// press had spent. Requests wait on this lock, so they also never race.
static LIMITERS: std::sync::Mutex<Limiters> = std::sync::Mutex::new(Limiters::new());

fn limiters() -> std::sync::MutexGuard<'static, Limiters> {
    // A panic elsewhere must not leave the overlay unable to search.
    LIMITERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The logged-in gap still to wait before the next search (zero when
/// anonymous). The relax ladder waits this out between its steps.
pub fn search_gap_remaining() -> Duration {
    limiters().search.gap_remaining(Instant::now())
}

/// Where sales checks stand: for History → Sales' refresh line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SalesBudget {
    /// Checks left in the 3-hour window (one spare kept); None until the
    /// first reply taught GGG's rules.
    pub left: Option<u32>,
    /// Seconds before the next check may go (a short window or a penalty).
    pub wait_s: u64,
    /// Seconds until one more check comes back to the 3-hour window.
    pub back_in_s: Option<u64>,
}

pub fn sales_budget() -> SalesBudget {
    let now = Instant::now();
    let l = limiters();
    let (left, back_in_s) = match l.history.long_budget(now) {
        Some((left, back)) => (Some(left), back),
        None => (None, None),
    };
    SalesBudget { left, wait_s: l.history.wait_for(1, now), back_in_s }
}

/// Why a sales check brought nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SalesFail {
    /// No POESESSID saved.
    NoCookie,
    /// GGG refused the POESESSID (401/403).
    NotAccepted,
    /// Rate limit: wait this many seconds (ours or GGG's).
    Wait(u64),
    /// Anything else (network, the site down), in plain words.
    Other(String),
}

/// Ask the trade site for one league's sales (your own; it needs the
/// POESESSID). Blocking: call it off the main thread. Paced by its own
/// scoreboard, keeping a spare slot in every window; never sent if that
/// says wait. Returns the reply's text for `sales::parse_reply`.
pub fn fetch_sales(league: &str) -> std::result::Result<String, SalesFail> {
    let Some(cookie) = crate::session::cookie() else { return Err(SalesFail::NoCookie) };
    let client = TradeClient::new(Some(&cookie)).map_err(|e| SalesFail::Other(format!("{e:#}")))?;
    league_ok(league).map_err(SalesFail::Other)?;
    let url = sales_url(league);
    let mut lim = limiters();
    if let Err(secs) = lim.get(Policy::History).admit(Instant::now()) {
        return Err(SalesFail::Wait(secs));
    }
    let sent = client.auth(client.client.get(&url)).send();
    let resp = match sent {
        Ok(r) => r,
        Err(e) => return Err(SalesFail::Other(format!("couldn't reach the trade site ({e})"))),
    };
    lim.get(Policy::History).update(resp.headers(), Instant::now());
    crate::session::note_reply(resp.headers().get("x-rate-limit-rules").and_then(|v| v.to_str().ok()));
    let retry = lim.get(Policy::History).retry_after_secs();
    drop(lim);
    let status = resp.status().as_u16();
    if status == 429 {
        log_refusal("sales", resp.headers());
        return Err(SalesFail::Wait(retry.max(60)));
    }
    if status == 401 || status == 403 {
        eprintln!("[sales] the trade site refused the POESESSID (HTTP {status})");
        return Err(SalesFail::NotAccepted);
    }
    if !(200..300).contains(&status) {
        return Err(SalesFail::Other(format!("the trade site answered {status}")));
    }
    resp.text().map_err(|e| SalesFail::Other(format!("reading the reply ({e})")))
}

/// Seconds until a WHOLE Search press fits — `searches` search requests
/// (the relax ladder can use up to 3) plus `fetches` listing fetches —
/// with every window keeping its spare slot. 0 = go. Checked before a
/// press sends anything, so a press is never cut off halfway.
pub fn press_wait(searches: u32, fetches: u32) -> u64 {
    let now = Instant::now();
    let l = limiters();
    l.search.wait_for(searches, now).max(l.fetch.wait_for(fetches, now))
}

// ------------------------------------------------------------------ client --

pub struct TradeClient {
    client: reqwest::blocking::Client,
    session: Option<String>,
}

impl TradeClient {
    pub fn new(poesessid: Option<&str>) -> Result<Self> {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::USER_AGENT,
            reqwest::header::HeaderValue::from_static(UA),
        );
        let client = reqwest::blocking::ClientBuilder::new()
            .default_headers(headers)
            .timeout(Duration::from_secs(20))
            .build()
            .context("building trade client")?;
        Ok(TradeClient {
            client,
            session: poesessid.filter(|s| !s.is_empty()).map(|s| s.to_string()),
        })
    }

    fn auth(&self, req: reqwest::blocking::RequestBuilder) -> reqwest::blocking::RequestBuilder {
        match &self.session {
            Some(sid) => req.header("Cookie", format!("POESESSID={sid}")),
            None => req,
        }
    }

    pub fn search(&mut self, spec: &SearchSpec) -> Result<SearchOutcome> {
        let body = build_query(spec).to_string();
        league_ok(&spec.league).map_err(|e| anyhow::anyhow!(e))?;
        let url = search_url(&spec.league);
        let mut lim = limiters();
        if let Err(secs) = lim.get(Policy::Search).admit(Instant::now()) {
            return Err(Cooldown { secs }.into());
        }
        let resp = self
            .auth(self.client.post(&url))
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .with_context(|| format!("POST {url}"))?;
        lim.get(Policy::Search).update(resp.headers(), Instant::now());
        // Sent with the cookie: is GGG still treating us as logged in?
        if self.session.is_some() {
            crate::session::note_reply(resp.headers().get("x-rate-limit-rules").and_then(|v| v.to_str().ok()));
        }
        let retry_after = lim.get(Policy::Search).retry_after_secs();
        drop(lim);
        let status = resp.status();
        if status.as_u16() == 429 {
            log_refusal("search", resp.headers());
        }
        let text = resp.text().unwrap_or_default();
        if status.as_u16() == 429 {
            // Typed 429 (design: rate-limited is a "please wait", not an
            // error). The wait is the server's, from Retry-After / the state
            // header's penalty field — the countdown's fuel, floored at 60s.
            return Err(RateLimited { retry_after_secs: retry_after.max(60) }.into());
        }
        if !status.is_success() {
            let snippet: String = text.chars().take(300).collect();
            bail!("trade search failed: HTTP {status} — {snippet}");
        }
        let parsed: SearchResp =
            serde_json::from_str(&text).context("parsing search response")?;
        Ok(SearchOutcome {
            id: parsed.id,
            total: parsed.total,
            hashes: parsed.result,
        })
    }

    pub fn fetch(&mut self, hashes: &[String], query_id: &str) -> Result<Vec<Listing>> {
        let mut out = Vec::new();
        for chunk in hashes.chunks(FETCH_BATCH) {
            let url = fetch_url(chunk, query_id);
            let mut lim = limiters();
            if let Err(secs) = lim.get(Policy::Fetch).admit(Instant::now()) {
                return Err(Cooldown { secs }.into());
            }
            let resp = self
                .auth(self.client.get(&url))
                .send()
                .with_context(|| format!("GET {}", &url[..url.len().min(90)]))?;
            lim.get(Policy::Fetch).update(resp.headers(), Instant::now());
            let retry_after = lim.get(Policy::Fetch).retry_after_secs();
            drop(lim);
            let status = resp.status();
            if status.as_u16() == 429 {
                log_refusal("fetch", resp.headers());
            }
            let text = resp.text().unwrap_or_default();
            if status.as_u16() == 429 {
                // Same "please wait" as a search 429, with the fetch
                // policy's own countdown.
                return Err(RateLimited { retry_after_secs: retry_after.max(60) }.into());
            }
            if !status.is_success() {
                let snippet: String = text.chars().take(300).collect();
                bail!("trade fetch failed: HTTP {status} — {snippet}");
            }
            let parsed: FetchResp =
                serde_json::from_str(&text).context("parsing fetch response")?;
            out.extend(parsed.result);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod url_tests {
    use super::*;

    #[test]
    fn real_league_names_give_the_same_addresses_as_before() {
        for league in ["Standard", "Hardcore", "Conquerors of Wraeclast", "HC Conquerors of Wraeclast", "Rise of the Abyssal"] {
            // Before: spaces only (sales), or the name as it was (search,
            // which the web library then encoded the same way).
            let before = reqwest::Url::parse(&format!("{BASE}/search/{league}")).unwrap();
            assert_eq!(reqwest::Url::parse(&search_url(league)).unwrap(), before, "{league}");
            assert_eq!(sales_url(league), format!("{BASE}/history/{}", league.replace(' ', "%20")));
            assert!(league_ok(league).is_ok());
        }
    }

    #[test]
    fn odd_characters_cannot_change_where_a_request_goes() {
        assert_eq!(url_part("a/b?c#d&e=f+g%h.i j"), "a%2Fb%3Fc%23d%26e%3Df%2Bg%25h%2Ei%20j");
        assert_eq!(url_part("Ancestral ü"), "Ancestral%20%C3%BC", "non-English letters as UTF-8");
        for league in ["x/../../data/leagues", "Standard?realm=pc", "Standard#frag", "a/b"] {
            let url = reqwest::Url::parse(&search_url(league)).unwrap();
            assert_eq!(url.host_str(), Some("www.pathofexile.com"));
            let path: Vec<_> = url.path_segments().unwrap().collect();
            assert_eq!(path.len(), 4, "{league}: one part for the league, nothing more ({path:?})");
            assert_eq!(&path[..3], ["api", "trade2", "search"]);
            assert_eq!(url.query(), None, "{league}");
            assert_eq!(url.fragment(), None, "{league}");
            let sales = reqwest::Url::parse(&sales_url(league)).unwrap();
            assert_eq!(sales.path_segments().unwrap().count(), 4, "{league}");
        }
        // Names that would mean "this folder" or "the folder above" are
        // refused before anything is sent.
        for league in ["", "  ", ".", ".."] {
            assert!(league_ok(league).is_err(), "{league:?}");
        }
        // Fetch: ids keep their commas between them; the search id stays
        // the query's one value.
        let url = reqwest::Url::parse(&fetch_url(&["ab12".into(), "cd/34".into()], "Q1&x=y")).unwrap();
        assert_eq!(url.path(), "/api/trade2/fetch/ab12,cd%2F34");
        assert_eq!(url.query_pairs().collect::<Vec<_>>(), vec![("query".into(), "Q1&x=y".into())]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_documented_query_shape() {
        let spec = SearchSpec {
            status: SEARCH_STATUS,
            league: "Standard".into(),
            name: Some("Headhunter".into()),
            item_type: Some("Heavy Belt".into()),
            rarity: Some("unique".into()),
            stats: vec![
                StatFilter {
                    id: "explicit.stat_3299347043".into(),
                    enabled: true,
                    min: Some(40.0),
                    max: None,
                },
                StatFilter {
                    id: "implicit.stat_680068163".into(),
                    enabled: false, // unchecked mods stay out of the query
                    min: None,
                    max: None,
                },
            ],
            props: vec![],
            category: None,
        };
        let q = build_query(&spec);

        assert_eq!(q["sort"]["price"], "asc");
        assert_eq!(q["query"]["status"]["option"], "available");
        assert_eq!(q["query"]["name"], "Headhunter");
        assert_eq!(q["query"]["type"], "Heavy Belt");
        assert_eq!(
            q["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "unique"
        );

        let filters = q["query"]["stats"][0]["filters"]
            .as_array()
            .expect("filters array");
        assert_eq!(filters.len(), 1, "disabled filter must be excluded");
        assert_eq!(filters[0]["id"], "explicit.stat_3299347043");
        assert_eq!(filters[0]["disabled"], false);
        assert_eq!(filters[0]["value"]["min"], 40.0);
        assert!(
            filters[0]["value"].get("max").is_none(),
            "unset max must be omitted, not null"
        );
    }

    #[test]
    fn omits_value_when_no_bounds() {
        let spec = SearchSpec {
            status: SEARCH_STATUS,
            league: "Standard".into(),
            name: None,
            item_type: Some("Vile Robe".into()),
            rarity: Some("rare".into()),
            stats: vec![StatFilter {
                id: "explicit.stat_3489782002".into(),
                enabled: true,
                min: None,
                max: None,
            }],
            props: vec![],
            category: None,
        };
        let q = build_query(&spec);
        assert!(q["query"].get("name").is_none(), "rares send no name");
        let f = &q["query"]["stats"][0]["filters"][0];
        assert!(f.get("value").is_none(), "no bounds -> no value object at all");
    }

    #[test]
    fn property_filters_ride_in_equipment_filters() {
        let spec = SearchSpec {
            status: SEARCH_STATUS,
            league: "Standard".into(),
            name: None,
            item_type: Some("Razor Quarterstaff".into()),
            rarity: Some("rare".into()),
            stats: vec![],
            category: Some("weapon.warstaff".into()),
            props: vec![
                PropFilter { id: "pdps", min: Some(570.0), max: None },
                PropFilter { id: "reload_time", min: None, max: Some(0.9) },
                // Bound-less property filters say nothing — never sent.
                PropFilter { id: "aps", min: None, max: None },
            ],
        };
        let q = build_query(&spec);
        let eq = &q["query"]["filters"]["equipment_filters"]["filters"];
        assert_eq!(eq["pdps"]["min"], 570.0);
        assert!(eq["pdps"].get("max").is_none());
        assert_eq!(eq["reload_time"]["max"], 0.9);
        assert!(eq.get("aps").is_none(), "bound-less filter must be omitted");
        // Rarity and category ride together in type_filters.
        assert_eq!(q["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"], "rare");
        assert_eq!(q["query"]["filters"]["type_filters"]["filters"]["category"]["option"], "weapon.warstaff");
        // No properties -> no equipment_filters key at all.
        assert!(equipment_filters(&[]).is_none());
    }

    // ---- rate-limit tests (offline; specimens are VERBATIM headers from the
    // 2026-11-11 probe not synthetic)

    #[test]
    fn parses_all_four_probe_rules() {
        let rules = parse_rate_rules("5:10:60,15:60:300,30:300:1800,600:21600:3600")
            .expect("verbatim probe rule header must parse");
        assert_eq!(rules.len(), 4);
        assert_eq!(rules[0], RateRule { limit: 5, period_s: 10, timeout_s: 60 });
        assert_eq!(rules[1], RateRule { limit: 15, period_s: 60, timeout_s: 300 });
        assert_eq!(rules[2], RateRule { limit: 30, period_s: 300, timeout_s: 1800 });
        assert_eq!(rules[3], RateRule { limit: 600, period_s: 21600, timeout_s: 3600 });
    }

    #[test]
    fn parses_probe_state_with_no_penalties() {
        let states = parse_rate_states("1:10:0,1:60:0,1:300:0,2:21600:0")
            .expect("healthy state header must parse");
        assert_eq!(states.len(), 4);
        assert_eq!(states[0], RateState { used: 1, period_s: 10, penalty_s: 0 });
        assert_eq!(max_penalty(&states), 0, "no rule should be penalised");
    }

    #[test]
    fn parses_jailed_state_and_finds_max_penalty() {
        // verbatim state from the probe's 429: rule 1 serving a 60s penalty
        let states = parse_rate_states("6:10:60,6:60:0,6:300:0,7:21600:0").unwrap();
        assert_eq!(max_penalty(&states), 60, "countdown fuel = max penalty across rules");
    }

    #[test]
    fn rejects_malformed_rate_headers() {
        assert!(parse_rate_rules("garbage").is_none());
        assert!(parse_rate_rules("").is_none());
        assert!(parse_rate_rules("20:x:60").is_none());
        // one bad entry voids the whole list (strict = fail-safe blind pacing)
        assert!(parse_rate_rules("5:10:60,bogus").is_none());
        assert!(parse_rate_states("6:10:60,x:y:0").is_none());
        assert!(parse_rate_states("").is_none());
    }

    #[test]
    fn update_arms_penalty_from_verbatim_429_headers() {
        let mut limiter = RateLimiter::new("search", LOGGED_IN_GAP_S);
        let mut headers = reqwest::header::HeaderMap::new();
        for (k, v) in [
            ("x-rate-limit-ip", "5:10:60,15:60:300,30:300:1800,600:21600:3600"),
            ("x-rate-limit-ip-state", "6:10:60,6:60:0,6:300:0,7:21600:0"),
            ("retry-after", "60"),
        ] {
            headers.insert(
                reqwest::header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                reqwest::header::HeaderValue::from_str(v).unwrap(),
            );
        }
        limiter.update(&headers, Instant::now());
        assert_eq!(limiter.sets[0].rules.len(), 4);
        let wait = limiter.retry_after_secs();
        assert!(wait > 0 && wait <= 60, "countdown driven by state penalty, got {wait}s");
    }

    #[test]
    fn update_clears_penalty_on_healthy_response() {
        let mut limiter = RateLimiter::new("search", LOGGED_IN_GAP_S);
        let mut headers = reqwest::header::HeaderMap::new();
        // First: the probe's verbatim jailed state arms the back-off...
        headers.insert(
            reqwest::header::HeaderName::from_static("x-rate-limit-ip-state"),
            reqwest::header::HeaderValue::from_static("6:10:60,6:60:0,6:300:0,7:21600:0"),
        );
        limiter.update(&headers, Instant::now());
        assert!(limiter.retry_after_secs() > 0);
        // ...then the probe's verbatim post-cooldown header disarms it.
        headers.insert(
            reqwest::header::HeaderName::from_static("x-rate-limit-ip-state"),
            reqwest::header::HeaderValue::from_static("1:10:0,1:60:0,7:300:0,8:21600:0"),
        );
        limiter.update(&headers, Instant::now());
        assert_eq!(limiter.retry_after_secs(), 0, "a drained scoreboard must disarm the penalty");
    }

    fn hdrs(pairs: &[(&str, &str)]) -> reqwest::header::HeaderMap {
        let mut h = reqwest::header::HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                reqwest::header::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                reqwest::header::HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    /// The sales-history reply's headers (probe 2026-12-21), `used` checks
    /// already counted in each window.
    fn sales_reply(used: u32) -> reqwest::header::HeaderMap {
        let st = format!("{used}:60:0,{used}:600:0,{used}:10800:0");
        hdrs(&[
            ("x-rate-limit-policy", "trade-history-request-limit"),
            ("x-rate-limit-rules", "Account"),
            ("x-rate-limit-account", "5:60:60,10:600:120,15:10800:3600"),
            ("x-rate-limit-account-state", &st),
        ])
    }

    #[test]
    fn sales_checks_count_the_three_hour_window_with_a_spare() {
        let mut l = RateLimiter::new("sales", 0);
        let now = Instant::now();
        assert_eq!(l.long_budget(now), None, "nothing known before the first reply");
        l.admit(now).unwrap();
        l.update(&sales_reply(1), now);
        // 15 per 3 h, one kept spare, one used: 13 left; it comes back when
        // the 3-hour window lets go of it.
        let (left, back) = l.long_budget(now).unwrap();
        assert_eq!(left, 13);
        assert!(back.is_some_and(|b| (10_800..=10_802).contains(&b)), "{back:?}");
        // Requests made elsewhere (the trade site in a browser) count too.
        l.update(&sales_reply(9), now);
        assert_eq!(l.long_budget(now).unwrap().0, 5);
        // At the cap: none left, and the next check must wait.
        l.update(&sales_reply(14), now);
        assert_eq!(l.long_budget(now).unwrap().0, 0);
        assert!(l.wait_for(1, now) > 0);
    }

    #[test]
    fn sales_checks_never_touch_the_search_scoreboard() {
        let mut lims = Limiters::new();
        let now = Instant::now();
        lims.get(Policy::History).update(&sales_reply(3), now);
        assert!(lims.search.sets.is_empty());
        assert!(lims.fetch.sets.is_empty());
    }

    #[test]
    fn search_and_fetch_keep_separate_scoreboards() {
        let mut lims = Limiters::new();
        // Verbatim search reply (2026-11-11 probe, burst04): 5 used of 5/10s.
        let now = Instant::now();
        lims.get(Policy::Search).update(&hdrs(&[
            ("x-rate-limit-policy", "trade-search-request-limit"),
            ("x-rate-limit-ip", "5:10:60,15:60:300,30:300:1800,600:21600:3600"),
            ("x-rate-limit-ip-state", "5:10:0,5:60:0,5:300:0,6:21600:0"),
        ]), now);
        // Verbatim fetch scoreboard seen 2026-11-16 (different windows).
        lims.get(Policy::Fetch).update(&hdrs(&[("x-rate-limit-ip-state", "1:4:0,1:12:0,4:300:0,22:21600:0")]), now);
        // The fetch reply must not touch the search scoreboard.
        let s = &lims.search.sets[0];
        assert_eq!(s.states[0], RateState { used: 5, period_s: 10, penalty_s: 0 });
        assert_eq!(s.rules.len(), 4);
        assert_eq!(lims.fetch.sets[0].states[0].period_s, 4);
        assert!(lims.fetch.sets[0].rules.is_empty(), "fetch learns only its own rules");
    }

    #[test]
    fn policy_change_forgets_stale_rules() {
        let mut l = RateLimiter::new("search", LOGGED_IN_GAP_S);
        let now = Instant::now();
        l.update(&hdrs(&[
            ("x-rate-limit-policy", "trade-search-request-limit"),
            ("x-rate-limit-ip", "5:10:60,15:60:300,30:300:1800,600:21600:3600"),
            ("x-rate-limit-ip-state", "5:10:0,5:60:0,5:300:0,6:21600:0"),
        ]), now);
        l.update(&hdrs(&[
            ("x-rate-limit-policy", "some-other-policy"),
            ("x-rate-limit-ip-state", "1:4:0,1:12:0,4:300:0,22:21600:0"),
        ]), now);
        assert_eq!(l.policy.as_deref(), Some("some-other-policy"));
        assert!(l.sets[0].rules.is_empty(), "search rules must not pace another policy");
        assert_eq!(l.sets[0].states[0].period_s, 4);
    }

    const SEARCH_RULES: &str = "5:10:60,15:60:300,30:300:1800,600:21600:3600";

    /// A limiter that sent `sent_at` (seconds after `base`) and then got a
    /// scoreboard reply at the last of them showing `used` in every window.
    fn taught(base: Instant, sent_at: &[u64], state: &str) -> RateLimiter {
        let mut l = RateLimiter::new("search", LOGGED_IN_GAP_S);
        for s in sent_at {
            l.hits.push_back(base + Duration::from_secs(*s));
        }
        let reply = base + Duration::from_secs(*sent_at.last().unwrap_or(&0));
        l.update(&hdrs(&[("x-rate-limit-ip", SEARCH_RULES), ("x-rate-limit-ip-state", state)]), reply);
        l
    }

    /// The real-cookie reply (probe 2026-11-19), with our searches at the
    /// given seconds.
    fn taught_logged_in(base: Instant, sent_at: &[u64], account_state: &str) -> RateLimiter {
        let mut l = RateLimiter::new("search", LOGGED_IN_GAP_S);
        for s in sent_at {
            l.hits.push_back(base + Duration::from_secs(*s));
        }
        let reply = base + Duration::from_secs(*sent_at.last().unwrap_or(&0));
        l.update(
            &hdrs(&[
                ("x-rate-limit-rules", "Account,Ip"),
                ("x-rate-limit-account", "3:5:60"),
                ("x-rate-limit-account-state", account_state),
                ("x-rate-limit-ip", "8:10:60,15:60:120,60:300:1800,600:10800:3600"),
                ("x-rate-limit-ip-state", "1:10:0,1:60:0,1:300:0,1:10800:0"),
            ]),
            reply,
        );
        l
    }

    #[test]
    fn logged_in_press_fits_and_searches_keep_3s_apart() {
        let base = Instant::now();
        let l = taught_logged_in(base, &[0], "1:5:0");
        assert!(l.logged_in());
        // Right after a search: the gap holds the next one ~3 s.
        let w = l.wait_for(1, base);
        assert!((3..=4).contains(&w), "gap wait {w}");
        assert_eq!(l.gap_remaining(base + Duration::from_secs(1)), Duration::from_secs(2));
        // A new item soon after: only the gap is waited, never the whole
        // 5 s window ("6 seconds every time" in testing).
        let w = l.wait_for(3, base + Duration::from_secs(1));
        assert!(w <= 3, "1 s after a search, a new press waits only the gap: {w}");
        assert_eq!(l.wait_for(3, base + Duration::from_secs(3)), 0, "3 s after: go straight away");
        assert_eq!(l.wait_for(3, base + Duration::from_secs(6)), 0);
        // A press right after two quick searches (0 and 3 s): the next
        // search waits until it fits, never forever.
        let busy = taught_logged_in(base, &[0, 3], "2:5:0");
        let w = busy.wait_for(3, base + Duration::from_secs(3));
        assert!((3..=4).contains(&w), "{w}");
        // Anonymous scoreboards have no gap.
        let anon = taught(base, &[0], "1:10:0,1:60:0,1:300:0,1:21600:0");
        assert!(!anon.logged_in());
        assert_eq!(anon.gap_remaining(base), Duration::ZERO);
    }

    #[test]
    fn a_cookie_that_stops_working_drops_the_account_rules() {
        let base = Instant::now();
        let mut l = taught_logged_in(base, &[0], "1:5:0");
        l.update(
            &hdrs(&[
                ("x-rate-limit-rules", "Ip"),
                ("x-rate-limit-ip", SEARCH_RULES),
                ("x-rate-limit-ip-state", "1:10:0,1:60:0,1:300:0,1:21600:0"),
            ]),
            base,
        );
        assert!(!l.logged_in(), "Account set dropped, gap gone");
    }

    #[test]
    fn keeps_one_slot_spare_and_waits_exactly() {
        let base = Instant::now();
        // 4 of our searches at 0,1,2,3 s: the 10 s window is at its
        // safe cap (5 − 1 spare). At 4 s the next one must wait until the
        // 0 s search leaves the window at 10 s: 6 s, +1 s grace = 7.
        let l = taught(base, &[0, 1, 2, 3], "4:10:0,4:60:0,4:300:0,4:21600:0");
        assert_eq!(l.wait_for(1, base + Duration::from_secs(4)), 7);
        // Three searches: one more fits right now.
        let l = taught(base, &[0, 1, 2], "3:10:0,3:60:0,3:300:0,3:21600:0");
        assert_eq!(l.wait_for(1, base + Duration::from_secs(4)), 0);
        // …but a whole press (up to 3 ladder searches) does not: 3+3 > 4.
        // It fits once two of them have left the window (at 11 s).
        assert_eq!(l.wait_for(3, base + Duration::from_secs(4)), 8);
    }

    #[test]
    fn requests_we_did_not_send_count_as_recent() {
        // Fresh start (restart, or the trade site busy in a browser): GGG
        // says 5 used in the last 10 s, none of them ours. Assume they
        // just happened: wait the full window.
        let base = Instant::now();
        let mut l = RateLimiter::new("search", LOGGED_IN_GAP_S);
        l.update(&hdrs(&[("x-rate-limit-ip", SEARCH_RULES), ("x-rate-limit-ip-state", "5:10:0,5:60:0,5:300:0,5:21600:0")]), base);
        assert_eq!(l.wait_for(1, base), 11);
        assert_eq!(l.wait_for(1, base + Duration::from_secs(11)), 0);
    }

    #[test]
    fn admit_refuses_instead_of_sleeping() {
        let base = Instant::now();
        let mut l = taught(base, &[0, 1, 2, 3], "4:10:0,4:60:0,4:300:0,4:21600:0");
        let t = base + Duration::from_secs(4);
        assert_eq!(l.admit(t), Err(7));
        assert_eq!(l.hits.len(), 4, "a refused request is not recorded");
        assert_eq!(l.admit(base + Duration::from_secs(11)), Ok(()));
        assert_eq!(l.hits.len(), 5);
    }

    #[test]
    fn account_rules_also_bind_when_a_cookie_is_attached() {
        // SYNTHETIC headers in GGG's documented shape (no logged-in capture
        // exists yet): Ip has room, the Account set is full — must wait.
        let base = Instant::now();
        let mut l = RateLimiter::new("search", LOGGED_IN_GAP_S);
        l.update(&hdrs(&[
            ("x-rate-limit-rules", "Ip,Account"),
            ("x-rate-limit-ip", SEARCH_RULES),
            ("x-rate-limit-ip-state", "0:10:0,0:60:0,0:300:0,0:21600:0"),
            ("x-rate-limit-account", "3:5:60"),
            ("x-rate-limit-account-state", "3:5:0"),
        ]), base);
        assert_eq!(l.sets.len(), 2);
        assert!(l.wait_for(1, base) > 0, "the Account window is full");
    }

    #[test]
    fn a_server_penalty_blocks_everything() {
        let base = Instant::now();
        let mut l = RateLimiter::new("fetch", 0);
        l.update(&hdrs(&[("x-rate-limit-ip", SEARCH_RULES), ("x-rate-limit-ip-state", "6:10:60,6:60:0,6:300:0,7:21600:0"), ("retry-after", "60")]), base);
        assert_eq!(l.wait_for(1, base), 61);
        assert!(l.scoreboard_line().contains("LOCKED 60s"));
    }

    #[test]
    fn rate_limited_error_carries_the_countdown() {
        let e = RateLimited { retry_after_secs: 60 };
        assert!(e.to_string().contains("60"), "the display must carry the seconds");
    }

    #[test]
    fn trims_price_amounts() {
        assert_eq!(trim_amount(5.0), "5");
        assert_eq!(trim_amount(2.5), "2.5");
    }
}
// ------------------------------------------------ static-data refresh ----
// League-survival hardening (2026-11-10). Runtime fetch of the
// trade2 stats catalog. Source probed live: HTTP 200, ~855 KB,
// shape result[].entries[] matches StatEntry exactly. The catalog is DATA —
// it rotates when GGG ships a patch, so fetching beats baking.
// NOTE: pathofexile2.com serves an HTML shell here; the PoE1 domain hosts
// the PoE2 API (same lesson as the 2e domain fix, now doubly confirmed).

pub const STATIC_STATS_URL: &str = "https://www.pathofexile.com/api/trade2/data/stats";

/// Fetch the stats catalog JSON and validate it parses against OUR structs
/// before returning it. Returns (body, entry_count). Never caches garbage.
pub fn fetch_stats_json() -> anyhow::Result<(String, usize)> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| anyhow::anyhow!("building stats-refresh client: {e}"))?;
    let resp = client
        .get(STATIC_STATS_URL)
        .send()
        .map_err(|e| anyhow::anyhow!("requesting stats catalog: {e}"))?;
    let resp = resp
        .error_for_status()
        .map_err(|e| anyhow::anyhow!("stats catalog request failed: {e}"))?;
    let body = resp
        .text()
        .map_err(|e| anyhow::anyhow!("reading stats catalog body: {e}"))?;
    let cat = crate::stat_map::Catalog::parse(&body).map_err(|e| {
        anyhow::anyhow!("fetched catalog does not parse — schema may have drifted; NOT caching it: {e}")
    })?;
    Ok((body, cat.entries.len()))
}

// ---------------------------------------------------- league switcher ----
// Live league list for the panel dropdown.
// Endpoint probed live 2026-11-11: HTTP 200, shape {"result":[{"id",
// "realm","text"}...]}. NOTE (probed the hard way): a bare "Mozilla/5.0"
// User-Agent gets 403'd by Cloudflare — the FULL Firefox UA string sails
// through. Short UAs bounce; send the string a browser sends.
const LEAGUES_URL: &str = "https://www.pathofexile.com/api/trade2/data/leagues";
const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0";

/// Parse the leagues payload (probed shape). Kept separate from the fetch
/// so the unit test exercises the filter without network. Only entries with
/// realm == "poe2" survive — the list is self-curating that way.
pub fn parse_leagues(json: &str) -> anyhow::Result<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(json)?;
    let mut leagues = Vec::new();
    if let Some(entries) = v.get("result").and_then(|r| r.as_array()) {
        for e in entries {
            let realm_ok = e.get("realm").and_then(|r| r.as_str()) == Some("poe2");
            if let Some(text) = e.get("text").and_then(|t| t.as_str()) {
                if realm_ok && !text.is_empty() {
                    leagues.push(text.to_string());
                }
            }
        }
    }
    Ok(leagues)
}

/// The leagues that never end.
const PERMANENT_LEAGUES: &[&str] = &["Standard", "Hardcore"];

pub fn is_permanent_league(league: &str) -> bool {
    PERMANENT_LEAGUES.contains(&league)
}

/// Hardcore, by GGG's naming: "Hardcore", "HC Conquerors of Wraeclast".
fn is_hardcore(league: &str) -> bool {
    league.starts_with("HC ") || league.starts_with("Hardcore")
}

/// The league to move to, or None to stay (just open
/// the overlay and it works as expected). A league still on GGG's list is
/// never left, with one exception: `parked` means the overlay itself put
/// the user in Standard/Hardcore because nothing new was up yet. Hardcore
/// follows hardcore and softcore follows softcore.
pub fn next_league(saved: &str, parked: bool, leagues: &[String]) -> Option<String> {
    let same_kind = |l: &&String| is_hardcore(l) == is_hardcore(saved);
    let new_one = leagues.iter().filter(same_kind).find(|l| !is_permanent_league(l));
    if leagues.iter().any(|l| l == saved) {
        return if parked && is_permanent_league(saved) { new_one.cloned() } else { None };
    }
    new_one.or_else(|| leagues.iter().find(same_kind)).or(leagues.first()).cloned()
}

/// What the panel says, once, after `next_league` moved the user.
pub fn league_change_note(from: &str, to: &str) -> String {
    if is_permanent_league(from) {
        format!("{to} has started. Now pricing there.")
    } else if is_permanent_league(to) {
        format!("{from} has ended. Now pricing in {to} until a new league starts.")
    } else {
        format!("{from} has ended. Now pricing in {to}.")
    }
}

/// Live fetch. Blocking call — callers run it OFF the UI thread
/// (the daemon spawns the startup fetch on its own thread).
pub fn fetch_leagues() -> anyhow::Result<Vec<String>> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(BROWSER_UA)
        .timeout(std::time::Duration::from_secs(15))
        .build()?;
    let json = client.get(LEAGUES_URL).send()?.text()?;
    let leagues = parse_leagues(&json)?;
    eprintln!("[leagues] fetched {} poe2 league(s)", leagues.len());
    Ok(leagues)
}

#[cfg(test)]
mod league_fetch_tests {
    use super::*;

    /// GGG's real list on 2026-12-11, the day 1.0 started.
    #[test]
    fn an_ended_league_is_followed_by_the_new_one_of_the_same_kind() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let now = l(&["Conquerors of Wraeclast", "HC Conquerors of Wraeclast", "Standard", "Hardcore"]);
        let next = |saved, parked, list: &[String]| next_league(saved, parked, list);
        assert_eq!(next("Forbidden Rites", false, &now).as_deref(), Some("Conquerors of Wraeclast"));
        assert_eq!(next("HC Forbidden Rites", false, &now).as_deref(), Some("HC Conquerors of Wraeclast"));
        // Still running, or chosen by the user: never moved.
        assert_eq!(next("HC Conquerors of Wraeclast", false, &now), None);
        assert_eq!(next("Standard", false, &now), None);
        assert_eq!(next("Hardcore", false, &now), None);
        // Between leagues: wait in the permanent one, then move on.
        let gap = l(&["Standard", "Hardcore"]);
        assert_eq!(next("Forbidden Rites", false, &gap).as_deref(), Some("Standard"));
        assert_eq!(next("HC Forbidden Rites", false, &gap).as_deref(), Some("Hardcore"));
        assert_eq!(next("Hardcore", true, &gap), None);
        assert_eq!(next("Hardcore", true, &now).as_deref(), Some("HC Conquerors of Wraeclast"));
        assert_eq!(next("Standard", true, &now).as_deref(), Some("Conquerors of Wraeclast"));
        assert_eq!(league_change_note("Old", "New"), "Old has ended. Now pricing in New.");
        assert_eq!(league_change_note("Hardcore", "HC New"), "HC New has started. Now pricing there.");
        assert_eq!(league_change_note("Old", "Standard"), "Old has ended. Now pricing in Standard until a new league starts.");
        // No list (GGG unreachable): stay.
        assert_eq!(next("Forbidden Rites", false, &[]), None);
        assert_eq!(next("Forbidden Rites", false, &l(&["Forbidden Rites"])), None);
    }

    #[test]
    fn filters_realm_poe2_and_keeps_order() {
        let sample = r#"{"result":[
            {"id":"Standard","realm":"poe2","text":"Standard"},
            {"id":"Legacy","realm":"poe1","text":"Legacy"},
            {"id":"Hardcore","realm":"poe2","text":"Hardcore"}
        ]}"#;
        let got = parse_leagues(sample).expect("parse failed");
        assert_eq!(got, vec!["Standard".to_string(), "Hardcore".to_string()]);
    }

    #[test]
    fn empty_result_is_ok_not_error() {
        let got = parse_leagues(r#"{"result":[]}"#).expect("parse failed");
        assert!(got.is_empty());
    }
}
