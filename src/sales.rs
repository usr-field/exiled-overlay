// Your own sales (2026-12-21): what you sold on the trade site,
// kept on this machine and shown in History → Sales.
//
// Where it comes from: the trade site's own sales history for one league,
// https://www.pathofexile.com/api/trade2/history/<league>, which answers
// only with your POESESSID (probed 2026-12-21:
// 200 with the cookie, 401 without). The reply is
//   {"result":[{"time": "...+00:00", "item_id": "<64 chars>",
//               "item": {...the item...}, "price": {"amount", "currency"}}]}
// and names no buyer: nothing about another player is ever read or kept.
//
// What's kept (`sales.json`, beside history.json): one line per sale with
// the item's name, picture link, mod lines and price, newest first, at most
// `MAX_SALES` (about 700 bytes each: ~3.5 MB at the cap). A check adds only
// sales not seen before (same item id and time), so nothing is ever
// counted twice. Each sale's worth in divines is locked in when the overlay
// first sees it (poe.ninja's price that day), so a total never drifts.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The most sales kept; the oldest go first.
pub const MAX_SALES: usize = 5000;

/// One sale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sale {
    /// GGG's item id (64 characters).
    pub id: String,
    /// When it sold, UTC seconds.
    pub time: i64,
    pub league: String,
    /// Unique or rare name ("Tempest Ward"); empty for others.
    #[serde(default)]
    pub name: String,
    /// The type line ("Clandestine Jacket", or a magic item's full name).
    pub type_line: String,
    #[serde(default)]
    pub base: String,
    /// "Normal", "Magic", "Rare", "Unique", "Gem", "Currency".
    pub rarity: String,
    /// GGG's picture link.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub ilvl: Option<u32>,
    /// The item's lines, cleaned of GGG's [Tag|Text] markup, by kind.
    #[serde(default)]
    pub lines: Vec<SaleLine>,
    #[serde(default)]
    pub corrupted: bool,
    pub amount: f64,
    /// The trade site's currency id ("exalted", "divine", "chance"…).
    pub currency: String,
    /// When the overlay first saw it, UTC seconds.
    pub seen: i64,
    /// Its worth in divines when first seen (None: no price was known yet;
    /// filled in by the next check that has one).
    #[serde(default)]
    pub divine: Option<f64>,
}

impl LeagueTotal {
    /// Count one new sale (its worth is added when it's known).
    fn count(&mut self, s: &Sale) {
        self.items += 1;
        *self.earned.entry(s.currency.clone()).or_insert(0.0) += s.amount;
        self.first = if self.first == 0 { s.time } else { self.first.min(s.time) };
        self.last = self.last.max(s.time);
    }
}

/// One line of the item: its kind ("Implicit", "Explicit", "Rune"…) and text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaleLine {
    pub kind: String,
    pub text: String,
}

impl Sale {
    /// "Tempest Ward Clandestine Jacket", or just the type line.
    pub fn title(&self) -> String {
        if self.name.is_empty() {
            self.type_line.clone()
        } else {
            format!("{} {}", self.name, self.type_line)
        }
    }
}

/// The trade site lists at most this many of your latest sales (other
/// tools' notes; not proven). A reply this full that shares no sale with
/// what's saved may have skipped some.
pub const PAGE: usize = 100;

/// One league's running totals (2026-12-21: the scoreboard and
/// past leagues). Kept apart from the sales list: emptying the list or
/// trimming the oldest never lowers them.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeagueTotal {
    /// Worth of every sale counted, in divines (each locked when seen).
    pub divine: f64,
    pub items: u32,
    /// First and last sale, UTC seconds.
    pub first: i64,
    pub last: i64,
    /// Currency id → how much of it the sales brought (the ledger).
    #[serde(default)]
    pub earned: BTreeMap<String, f64>,
    /// When the total first reached a Mirror of Kalandra's worth.
    #[serde(default)]
    pub mirror_on: Option<i64>,
    /// Counting may have missed sales before this (a full reply that
    /// shared nothing with what was saved: the first check of a busy
    /// league, or a long time between checks).
    #[serde(default)]
    pub since: Option<i64>,
}

/// Everything saved: the sales, when each league was last checked, and
/// each league's totals.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub sales: Vec<Sale>,
    /// League → last successful check, UTC seconds.
    #[serde(default)]
    pub checked: BTreeMap<String, i64>,
    #[serde(default)]
    pub totals: BTreeMap<String, LeagueTotal>,
}

impl Store {
    pub fn load() -> Store {
        Store::load_from(&path())
    }

    /// Missing or unreadable → empty (a broken file is reported and kept
    /// until the next save replaces it; never a crash).
    pub fn load_from(path: &Path) -> Store {
        let mut st = match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                eprintln!("[sales] {} unreadable ({e}) — starting empty", path.display());
                Store::default()
            }),
            Err(_) => Store::default(),
        };
        st.backfill_totals();
        st
    }

    /// Sales saved before totals existed (the first build): count them
    /// once, for leagues that have no totals yet.
    fn backfill_totals(&mut self) {
        let leagues: Vec<String> = self.sales.iter().map(|s| s.league.clone()).filter(|l| !self.totals.contains_key(l)).collect();
        for l in leagues {
            if self.totals.contains_key(&l) {
                continue;
            }
            let mut t = LeagueTotal::default();
            for s in self.sales.iter().filter(|s| s.league == l) {
                t.count(s);
                t.divine += s.divine.unwrap_or(0.0);
            }
            self.totals.insert(l, t);
        }
    }

    pub fn save(&self) {
        self.save_to(&path());
    }

    /// Written to a temporary file, then swapped in: a crash mid-write
    /// never leaves half a file. Readable by its owner only
    /// (`crate::private_files`).
    pub fn save_to(&self, path: &Path) {
        let result = crate::private_files::write(path, &serde_json::to_vec(self).unwrap_or_default());
        if let Err(e) = result {
            eprintln!("[sales] could not save {}: {e}", path.display());
        }
    }

    /// One league's sales, newest first.
    pub fn in_league<'a>(&'a self, league: &'a str) -> impl Iterator<Item = &'a Sale> + 'a {
        self.sales.iter().filter(move |s| s.league == league)
    }

    /// Add the sales not seen before (same id and time); returns how many
    /// were new. Newest first; past `MAX_SALES` the oldest go. `worth`
    /// turns (amount, currency) into divines; sales still without a worth
    /// get one when a price is known.
    pub fn merge(&mut self, fresh: Vec<Sale>, worth: impl Fn(f64, &str) -> Option<f64>) -> usize {
        let mut new = 0;
        let full = fresh.len() >= PAGE;
        let oldest = fresh.iter().map(|s| s.time).min();
        let mut overlap = false;
        let mut leagues = std::collections::BTreeSet::new();
        for s in fresh {
            if self.sales.iter().any(|k| k.id == s.id && k.time == s.time) {
                overlap = true;
                continue;
            }
            self.totals.entry(s.league.clone()).or_default().count(&s);
            leagues.insert(s.league.clone());
            self.sales.push(s);
            new += 1;
        }
        // A full reply sharing nothing with what's saved may have skipped
        // older sales: the ledger says it counts from here.
        if full && !overlap {
            for l in &leagues {
                let t = self.totals.entry(l.clone()).or_default();
                if t.since.is_none() {
                    t.since = oldest;
                }
            }
        }
        for s in self.sales.iter_mut().filter(|s| s.divine.is_none()) {
            s.divine = worth(s.amount, &s.currency);
            if let Some(d) = s.divine {
                self.totals.entry(s.league.clone()).or_default().divine += d;
            }
        }
        self.sales.sort_by(|a, b| b.time.cmp(&a.time));
        self.sales.truncate(MAX_SALES);
        new
    }

    /// Once a league's total reaches a Mirror's worth (`mirror_div`, the
    /// Mirror's price in divines), note the day; it stays for the league.
    pub fn note_mirror(&mut self, league: &str, mirror_div: Option<f64>, now: i64) {
        let Some(m) = mirror_div.filter(|m| *m > 0.0) else { return };
        if let Some(t) = self.totals.get_mut(league) {
            if t.mirror_on.is_none() && t.divine >= m {
                t.mirror_on = Some(now);
            }
        }
    }

    /// Worth (divines) and count of one league's saved sales since `t0`.
    pub fn earned_since(&self, league: &str, t0: i64) -> (f64, usize) {
        let mine: Vec<&Sale> = self.in_league(league).filter(|s| s.time >= t0).collect();
        (mine.iter().filter_map(|s| s.divine).sum(), mine.len())
    }

    /// History → Sales' trash: every saved sale goes (all leagues). The
    /// check times and the totals stay: emptying the list never costs a
    /// check, nor lowers a scoreboard.
    pub fn clear(&mut self) {
        self.sales.clear();
    }
}

/// `sales.json` sits beside the settings file, like history.json.
pub fn path() -> PathBuf {
    crate::config::config_path().with_file_name("sales.json")
}

/// The sales in one reply from the trade site (`seen` = now). Lines that
/// aren't a sale (no id, no time, no price) are skipped, never guessed.
pub fn parse_reply(body: &str, seen: i64) -> anyhow::Result<Vec<Sale>> {
    let v: serde_json::Value = serde_json::from_str(body)?;
    let list = v.get("result").and_then(|r| r.as_array()).ok_or_else(|| anyhow::anyhow!("no result list"))?;
    let mut out = Vec::new();
    for r in list {
        let s = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_str()).unwrap_or("").to_string();
        let item = r.get("item").cloned().unwrap_or_default();
        let id = s(r.get("item_id")).trim().to_string();
        let id = if id.is_empty() { s(item.get("id")) } else { id };
        let Some(time) = r.get("time").and_then(|t| t.as_str()).and_then(crate::trade::parse_iso_utc) else { continue };
        let price = r.get("price").cloned().unwrap_or_default();
        let Some(amount) = price.get("amount").and_then(|a| a.as_f64()) else { continue };
        let currency = s(price.get("currency"));
        if id.is_empty() || currency.is_empty() {
            continue;
        }
        let rarity = match item.get("rarity").and_then(|x| x.as_str()) {
            Some(r) if !r.is_empty() => r.to_string(),
            _ => match item.get("frameType").or_else(|| item.get("frameTypeId")).and_then(|f| f.as_u64()) {
                Some(1) => "Magic",
                Some(2) => "Rare",
                Some(3) => "Unique",
                Some(4) => "Gem",
                Some(5) => "Currency",
                _ => "Normal",
            }
            .to_string(),
        };
        let mut lines = Vec::new();
        for (key, kind) in [
            ("enchantMods", "Enchant"),
            ("runeMods", "Rune"),
            ("implicitMods", "Implicit"),
            ("fracturedMods", "Fractured"),
            ("explicitMods", "Explicit"),
            ("desecratedMods", "Desecrated"),
            ("craftedMods", "Crafted"),
        ] {
            for m in item.get(key).and_then(|m| m.as_array()).into_iter().flatten() {
                // A plain string, or {"description": "..."}.
                let text = m.as_str().or_else(|| m.get("description").and_then(|d| d.as_str())).unwrap_or("");
                let text = clean_markup(text);
                if !text.trim().is_empty() {
                    lines.push(SaleLine { kind: kind.to_string(), text });
                }
            }
        }
        let icon = item.get("icon").and_then(|i| i.as_str()).filter(|u| crate::icons::is_ggg_image(u)).map(String::from);
        out.push(Sale {
            id,
            time,
            league: s(item.get("league")),
            name: clean_markup(&s(item.get("name"))),
            type_line: clean_markup(&s(item.get("typeLine"))),
            base: s(item.get("baseType")),
            rarity,
            icon,
            ilvl: item.get("ilvl").and_then(|i| i.as_u64()).map(|i| i as u32),
            lines,
            corrupted: item.get("corrupted").and_then(|c| c.as_bool()).unwrap_or(false),
            amount,
            currency,
            seen,
            divine: None,
        });
    }
    Ok(out)
}

// ------------------------------------------------------------- checking --

/// What a check brought.
#[derive(Debug, Clone)]
pub struct Checked {
    /// Sales not seen before, newest first.
    pub new: Vec<Sale>,
    /// This league had never been checked: its sales are old news, so
    /// never a notice (2026-12-21: the first check is silent).
    pub first: bool,
}

/// Check one league now (blocking: off the main thread). Fetch, add the
/// new sales, lock their worth from the Market's poe.ninja numbers, note
/// a Mirror's worth, save, and fetch pictures for the newest sold items
/// that have none (your own items only, never a bulk download).
pub fn check(league: &str) -> Result<Checked, crate::trade::SalesFail> {
    use crate::trade::SalesFail;
    let body = crate::trade::fetch_sales(league)?;
    let now = crate::history::now_utc();
    let mut fresh = parse_reply(&body, now).map_err(|e| SalesFail::Other(format!("couldn't read the reply ({e})")))?;
    for s in fresh.iter_mut().filter(|s| s.league.is_empty()) {
        s.league = league.to_string();
    }
    let snap = crate::ninja::market_snapshot().filter(|m| m.league == league);
    let mirror = snap.as_ref().and_then(|m| m.rows.iter().find(|r| r.id == "mirror" || r.name == "Mirror of Kalandra")).map(|r| r.divine);
    let worth = move |amount: f64, cur: &str| -> Option<f64> {
        if cur == "divine" {
            return Some(amount);
        }
        snap.as_ref()?.rows.iter().find(|r| r.id == cur).map(|r| amount * r.divine)
    };
    let mut st = Store::load();
    let first = !st.checked.contains_key(league);
    let before: std::collections::BTreeSet<(String, i64)> = st.sales.iter().map(|s| (s.id.clone(), s.time)).collect();
    let n = st.merge(fresh.clone(), worth);
    st.note_mirror(league, mirror, now);
    st.checked.insert(league.to_string(), now);
    st.save();
    eprintln!("[sales] {league}: {} in the reply, {n} new", fresh.len());
    let new: Vec<Sale> = st.sales.iter().filter(|s| s.league == league && !before.contains(&(s.id.clone(), s.time))).cloned().collect();
    if !crate::config::load().skip_item_pictures {
        let missing = new.iter().filter(|s| s.icon.is_some() && crate::icons::gear_icon(&s.rarity, &s.name, &s.base).is_none()).take(40);
        for s in missing {
            let _ = crate::icons::save_gear_icon(&s.rarity, &s.name, &s.base, s.icon.as_deref().unwrap_or(""));
        }
    }
    Ok(Checked { new, first })
}

/// The notice for new sales (2026-12-21: several sales make one
/// notice). (summary, body). `name_of` gives a currency's name.
pub fn notice(new: &[Sale], name_of: impl Fn(&str) -> String) -> (String, String) {
    let price = |s: &Sale| format!("{} {}", crate::panel::amount_text(s.amount), name_of(&s.currency));
    match new {
        [one] => (format!("Sold: {}", one.title()), format!("For {}. Click to see your sales.", price(one))),
        many => {
            let worth: f64 = many.iter().filter_map(|s| s.divine).sum();
            let names: Vec<String> = many.iter().take(2).map(|s| s.title()).collect();
            let more = many.len().saturating_sub(2);
            let list = if more > 0 { format!("{} and {more} more", names.join(", ")) } else { names.join(" and ") };
            let worth = if worth > 0.0 { format!("Worth {} divine in all. ", crate::panel::div_total_text(worth)) } else { String::new() };
            (format!("You sold {} items", many.len()), format!("{worth}{list}. Click to see your sales."))
        }
    }
}

/// Is Path of Exile 2 running? Looks for its program among this
/// computer's processes: "PathOfExileSteam.exe" under Steam/Proton,
/// "PathOfExile.exe" from GGG's own launcher (2026-12-21, read on a test machine: exactly one process, the game itself).
pub fn game_running() -> bool {
    let Ok(dir) = std::fs::read_dir("/proc") else { return false };
    dir.flatten().any(|e| {
        let name = e.file_name();
        let Some(pid) = name.to_str() else { return false };
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        std::fs::read(e.path().join("cmdline")).is_ok_and(|c| is_game_program(&c))
    })
}

/// A process's command line (NUL-separated) is the game: its program's
/// file name, either slash, starts "PathOfExile" and ends ".exe".
pub fn is_game_program(cmdline: &[u8]) -> bool {
    let argv0 = cmdline.split(|b| *b == 0).next().unwrap_or(&[]);
    let argv0 = String::from_utf8_lossy(argv0).to_lowercase();
    let file = argv0.rsplit(['/', '\\']).next().unwrap_or("");
    file.starts_with("pathofexile") && file.ends_with(".exe")
}

/// How often the background looks while the game is closed: 10 checks
/// per 3 hours (2026-12-21), leaving 5 of GGG's 15 spare.
pub const BACKGROUND_EVERY: i64 = 18 * 60;

/// What a background check is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// The game just closed: add what sold while playing, no notice (the
    /// player saw it in game).
    Quiet,
    /// The overlay started, or 18 minutes passed, with the game closed:
    /// new sales get a notice.
    Tell,
}

/// The background's memory (2026-12-21: only with the switch on
/// and a POESESSID; only while the game is closed; never with it open).
#[derive(Debug, Default)]
pub struct Watcher {
    /// Was the game running at the last look (None: not looked yet).
    was_running: Option<bool>,
    /// A check waiting for GGG's limit to allow it.
    pending: Option<Due>,
    busy: bool,
}

impl Watcher {
    /// Look once. `on`: the switch and a POESESSID. `last_check_age`:
    /// seconds since this league's last check (None: never). `can_send`:
    /// GGG's limit allows a check now. Returns the check to run, if any.
    pub fn look(&mut self, on: bool, game: bool, last_check_age: Option<i64>, can_send: bool) -> Option<Due> {
        let before = self.was_running.replace(game);
        if !on || game {
            // Playing (or turned off): nothing runs, nothing waits.
            self.pending = None;
            return None;
        }
        match before {
            Some(true) => self.pending = Some(Due::Quiet),
            None => self.pending = self.pending.or(Some(Due::Tell)),
            Some(false) => {}
        }
        if self.pending.is_none() && last_check_age.is_none_or(|a| a >= BACKGROUND_EVERY) {
            self.pending = Some(Due::Tell);
        }
        if self.busy || !can_send {
            return None;
        }
        let due = self.pending.take()?;
        self.busy = true;
        Some(due)
    }

    /// The check came back (either way).
    pub fn finished(&mut self) {
        self.busy = false;
    }
}

/// GGG's markup: "[Tag|Shown text]" → "Shown text", "[Word]" → "Word".
pub fn clean_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find(']') {
            Some(j) => {
                let inner = &after[..j];
                out.push_str(inner.rsplit('|').next().unwrap_or(inner));
                rest = &after[j + 1..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reply's shape, from the one real request (2026-12-21); the item
    /// is a made-up one, with GGG's markup in its lines.
    const REPLY: &str = r#"{"result":[
      {"time":"2026-12-19T21:57:12+00:00","item_id":"aaaa1111",
       "item":{"realm":"poe2","league":"Conquerors of Wraeclast","id":"aaaa1111","name":"Tempest Ward",
               "typeLine":"Clandestine Jacket","baseType":"Clandestine Jacket","rarity":"Rare","ilvl":79,
               "icon":"https://web.poecdn.com/gen/image/abc/def/Item.png",
               "implicitMods":[{"description":"+12% to [Resistances|Cold Resistance]"}],
               "explicitMods":[{"description":"+85 to maximum [Life]"},"+31% to [Resistances|Fire Resistance]"],
               "frameTypeId":2},
       "price":{"amount":1,"currency":"exalted"}},
      {"time":"2026-12-19T21:10:00+00:00","item_id":"bbbb2222",
       "item":{"league":"Conquerors of Wraeclast","name":"","typeLine":"Phoenix Eye Emerald","frameTypeId":2,
               "icon":"http://elsewhere.example/x.png"},
       "price":{"amount":2,"currency":"divine"}},
      {"time":"not a time","item_id":"cccc3333","item":{},"price":{"amount":1,"currency":"chaos"}}
    ]}"#;

    #[test]
    fn a_reply_becomes_sales_with_clean_lines_and_no_strangers() {
        let sales = parse_reply(REPLY, 100).unwrap();
        assert_eq!(sales.len(), 2, "the line with no real time is skipped");
        let a = &sales[0];
        assert_eq!(a.title(), "Tempest Ward Clandestine Jacket");
        assert_eq!(a.rarity, "Rare");
        assert_eq!(a.ilvl, Some(79));
        assert_eq!((a.amount, a.currency.as_str()), (1.0, "exalted"));
        assert_eq!(a.lines[0], SaleLine { kind: "Implicit".into(), text: "+12% to Cold Resistance".into() });
        assert_eq!(a.lines[1].text, "+85 to maximum Life");
        assert_eq!(a.lines[2].text, "+31% to Fire Resistance", "plain strings work too");
        assert!(a.icon.is_some());
        let b = &sales[1];
        assert_eq!(b.title(), "Phoenix Eye Emerald");
        assert_eq!(b.rarity, "Rare", "rarity from the frame type when the word is missing");
        assert_eq!(b.icon, None, "only GGG's picture server is trusted");
    }

    #[test]
    fn markup_keeps_the_shown_text() {
        assert_eq!(clean_markup("+85 to maximum [Life]"), "+85 to maximum Life");
        assert_eq!(clean_markup("[Resistances|Fire Resistance]"), "Fire Resistance");
        assert_eq!(clean_markup("no markup"), "no markup");
        assert_eq!(clean_markup("broken [tag"), "broken [tag");
    }

    #[test]
    fn a_check_adds_only_new_sales_and_locks_their_worth() {
        let mut st = Store::default();
        let worth = |a: f64, c: &str| (c == "divine").then_some(a).or((c == "exalted").then_some(a / 300.0));
        assert_eq!(st.merge(parse_reply(REPLY, 100).unwrap(), worth), 2);
        assert_eq!(st.merge(parse_reply(REPLY, 200).unwrap(), worth), 0, "the same sales again add nothing");
        assert_eq!(st.sales.len(), 2);
        assert_eq!(st.sales[0].seen, 100, "first seen stays");
        assert_eq!(st.sales[1].divine, Some(2.0));
        // A later price never changes a locked worth.
        let pricier = |a: f64, _: &str| Some(a * 1000.0);
        st.merge(vec![], pricier);
        assert_eq!(st.sales[1].divine, Some(2.0));
    }

    #[test]
    fn sales_without_a_price_get_one_later() {
        let mut st = Store::default();
        st.merge(parse_reply(REPLY, 100).unwrap(), |_, _| None);
        assert!(st.sales.iter().all(|s| s.divine.is_none()));
        st.merge(vec![], |a, _| Some(a));
        assert!(st.sales.iter().all(|s| s.divine.is_some()));
    }

    #[test]
    fn the_newest_are_kept_at_the_cap() {
        let mut st = Store::default();
        let one = parse_reply(REPLY, 0).unwrap().remove(0);
        let many: Vec<Sale> = (0..MAX_SALES as i64 + 3).map(|t| Sale { id: format!("id{t}"), time: t, ..one.clone() }).collect();
        st.merge(many, |_, _| None);
        assert_eq!(st.sales.len(), MAX_SALES);
        assert_eq!(st.sales[0].time, MAX_SALES as i64 + 2, "newest first");
        assert_eq!(st.sales.last().unwrap().time, 3, "the three oldest went");
    }

    #[test]
    fn saved_and_read_back_and_a_broken_file_is_no_crash() {
        let dir = std::env::temp_dir().join(format!("sales-test-{}", std::process::id()));
        let p = dir.join("sales.json");
        let mut st = Store::default();
        st.merge(parse_reply(REPLY, 5).unwrap(), |_, _| None);
        st.checked.insert("Conquerors of Wraeclast".into(), 42);
        st.save_to(&p);
        let back = Store::load_from(&p);
        assert_eq!(back.sales, st.sales);
        assert_eq!(back.checked.get("Conquerors of Wraeclast"), Some(&42));
        std::fs::write(&p, "{ not json").unwrap();
        assert!(Store::load_from(&p).sales.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn totals_count_each_sale_once_and_survive_clearing() {
        let mut st = Store::default();
        let worth = |a: f64, c: &str| (c == "divine").then_some(a).or((c == "exalted").then_some(a / 100.0));
        st.merge(parse_reply(REPLY, 100).unwrap(), worth);
        st.merge(parse_reply(REPLY, 200).unwrap(), worth);
        let t = st.totals.get("Conquerors of Wraeclast").unwrap().clone();
        assert_eq!(t.items, 2);
        assert!((t.divine - 2.01).abs() < 1e-9, "{}", t.divine);
        assert_eq!(t.earned.get("exalted"), Some(&1.0));
        assert_eq!(t.earned.get("divine"), Some(&2.0));
        assert!(t.first < t.last);
        assert_eq!(t.since, None, "a short reply skipped nothing");
        st.clear();
        st.sales.truncate(0);
        assert_eq!(st.totals.get("Conquerors of Wraeclast"), Some(&t), "emptying the list keeps the scoreboard");
    }

    #[test]
    fn a_worth_found_later_joins_the_total() {
        let mut st = Store::default();
        st.merge(parse_reply(REPLY, 100).unwrap(), |_, _| None);
        assert_eq!(st.totals["Conquerors of Wraeclast"].divine, 0.0);
        st.merge(vec![], |a, _| Some(a));
        assert_eq!(st.totals["Conquerors of Wraeclast"].divine, 3.0);
        st.merge(vec![], |a, _| Some(a * 10.0));
        assert_eq!(st.totals["Conquerors of Wraeclast"].divine, 3.0, "never counted twice");
    }

    #[test]
    fn a_full_reply_with_nothing_known_marks_where_counting_starts() {
        let one = parse_reply(REPLY, 0).unwrap().remove(0);
        let page: Vec<Sale> = (0..PAGE as i64).map(|t| Sale { id: format!("p{t}"), time: 1000 + t, ..one.clone() }).collect();
        let mut st = Store::default();
        st.merge(page.clone(), |_, _| None);
        assert_eq!(st.totals["Conquerors of Wraeclast"].since, Some(1000));
        // The next full reply overlaps: no new gap.
        let mut next = page[1..].to_vec();
        next.push(Sale { id: "new".into(), time: 5000, ..one.clone() });
        st.merge(next, |_, _| None);
        assert_eq!(st.totals["Conquerors of Wraeclast"].since, Some(1000));
    }

    #[test]
    fn the_mirror_line_comes_once_and_stays() {
        let mut st = Store::default();
        st.merge(parse_reply(REPLY, 0).unwrap(), |a, _| Some(a * 1000.0));
        st.note_mirror("Conquerors of Wraeclast", Some(5000.0), 10);
        assert_eq!(st.totals["Conquerors of Wraeclast"].mirror_on, None, "3000 div is not a Mirror at 5000");
        st.note_mirror("Conquerors of Wraeclast", Some(1864.0), 20);
        st.note_mirror("Conquerors of Wraeclast", Some(1000.0), 30);
        assert_eq!(st.totals["Conquerors of Wraeclast"].mirror_on, Some(20), "the first day stays");
        st.note_mirror("Conquerors of Wraeclast", Some(1e9), 40);
        assert_eq!(st.totals["Conquerors of Wraeclast"].mirror_on, Some(20), "a pricier Mirror later takes nothing away");
    }

    #[test]
    fn sales_saved_before_totals_are_counted_once() {
        let dir = std::env::temp_dir().join(format!("sales-backfill-{}", std::process::id()));
        let p = dir.join("sales.json");
        let mut st = Store::default();
        st.merge(parse_reply(REPLY, 5).unwrap(), |a, _| Some(a));
        st.totals.clear();
        st.save_to(&p);
        let back = Store::load_from(&p);
        assert_eq!(back.totals["Conquerors of Wraeclast"].items, 2);
        assert_eq!(back.totals["Conquerors of Wraeclast"].divine, 3.0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn earned_since_counts_saved_sales_after_a_moment() {
        let mut st = Store::default();
        st.merge(parse_reply(REPLY, 5).unwrap(), |a, _| Some(a));
        let t_jacket = st.sales[0].time;
        assert_eq!(st.earned_since("Conquerors of Wraeclast", t_jacket), (1.0, 1));
        assert_eq!(st.earned_since("Conquerors of Wraeclast", 0), (3.0, 2));
    }

    /// Is the game running on this machine right now? (Run by hand.)
    #[test]
    #[ignore]
    fn game_running_now() {
        eprintln!("game running: {}", game_running());
    }

    #[test]
    fn the_game_is_its_own_program_not_the_launchers_around_it() {
        assert!(is_game_program(b"S:\\steamapps\\common\\Path of Exile 2\\PathOfExileSteam.exe\0--nopatch\0"));
        assert!(is_game_program(b"C:/Games/Path of Exile 2/PathOfExile.exe\0"));
        // Steam's helper and Proton name the game only as a later argument.
        assert!(!is_game_program(b"c:\\windows\\system32\\steam.exe\0/mnt/games/Path of Exile 2/PathOfExileSteam.exe\0"));
        assert!(!is_game_program(b"python3\0proton\0waitforexitandrun\0/x/PathOfExileSteam.exe\0"));
        assert!(!is_game_program(b""));
    }

    #[test]
    fn the_background_waits_for_the_game_to_close() {
        let mut w = Watcher::default();
        // Overlay starts with the game closed: one check that may notify.
        assert_eq!(w.look(true, false, Some(60), true), Some(Due::Tell));
        w.finished();
        // Nothing more until 18 minutes have passed.
        assert_eq!(w.look(true, false, Some(5 * 60), true), None);
        assert_eq!(w.look(true, false, Some(BACKGROUND_EVERY), true), Some(Due::Tell));
        w.finished();
        // Playing: nothing, however old the last check.
        assert_eq!(w.look(true, true, Some(99_999), true), None);
        assert_eq!(w.look(true, true, None, true), None);
        // The game closes: one quiet check (no notice for sales seen in game).
        assert_eq!(w.look(true, false, Some(10), true), Some(Due::Quiet));
        w.finished();
        assert_eq!(w.look(true, false, Some(20), true), None);
    }

    #[test]
    fn the_background_is_off_without_the_switch_and_waits_for_ggg() {
        let mut w = Watcher::default();
        assert_eq!(w.look(false, false, None, true), None, "off: nothing, ever");
        let mut w = Watcher::default();
        assert_eq!(w.look(true, false, None, false), None, "GGG says wait");
        assert_eq!(w.look(true, false, None, true), Some(Due::Tell), "then it goes");
        assert_eq!(w.look(true, false, None, true), None, "one at a time");
        // A game close while GGG says wait stays a quiet check.
        let mut w = Watcher::default();
        w.look(true, true, None, true);
        assert_eq!(w.look(true, false, Some(10), false), None);
        assert_eq!(w.look(true, false, Some(BACKGROUND_EVERY + 5), true), Some(Due::Quiet));
    }

    #[test]
    fn one_notice_for_many_sales() {
        let sales = parse_reply(REPLY, 0).unwrap();
        let name = |c: &str| if c == "exalted" { "Exalted Orb".to_string() } else { "Divine Orb".to_string() };
        let (t, b) = notice(&sales[..1], name);
        assert_eq!(t, "Sold: Tempest Ward Clandestine Jacket");
        assert_eq!(b, "For 1 Exalted Orb. Click to see your sales.");
        let mut many = sales.clone();
        many[0].divine = Some(0.5);
        many[1].divine = Some(2.0);
        many.push(Sale { id: "z".into(), ..many[1].clone() });
        let (t, b) = notice(&many, name);
        assert_eq!(t, "You sold 3 items");
        assert_eq!(b, "Worth 4.5 divine in all. Tempest Ward Clandestine Jacket, Phoenix Eye Emerald and 1 more. Click to see your sales.");
    }

    #[test]
    fn clearing_keeps_the_check_times() {
        let mut st = Store::default();
        st.merge(parse_reply(REPLY, 5).unwrap(), |_, _| None);
        st.checked.insert("L".into(), 9);
        st.clear();
        assert!(st.sales.is_empty());
        assert_eq!(st.checked.get("L"), Some(&9));
    }
}
