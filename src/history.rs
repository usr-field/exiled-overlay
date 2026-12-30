// Search History ("the Pantry" — codename only; users see "History").
//
// In short:
//   * one entry per deliberate Search press (what the user ASKED for), never
//     one per relax-ladder rung;
//   * every completed search is saved automatically, zeros included — the
//     zero is the most useful result of all, so it is shown loudly;
//   * entries are frozen snapshots: opening one never sends a request
//     (a saved search is a search never re-run — kind to GGG's limits);
//   * stored as UTC seconds, shown in local time; tagged with the league;
//   * a ring of the newest N (100 by default; the user picks 10–1000 in
//     Settings, and the file never passes 5 MB), oldest dropped; one Clear
//     button empties it;
//   * grouped into folders by the item's full name (2026-11-18);
//   * local disk only, never uploaded.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::panel_item::{CompRow, ItemUi, RelaxRung};

/// How many entries are kept unless the user picks otherwise (first 20; 2026-11-18 made it adjustable, then raised
/// the default to 100 — about 0.2 MB on disk).
pub const DEFAULT_CAPACITY: usize = 100;
/// The Settings range. 1000 entries of a measured ~2 KB (4 KB for a busy
/// item) stay well under the 5 MB ceiling.
pub const MIN_CAPACITY: usize = 10;
pub const MAX_CAPACITY: usize = 1000;
/// The file never passes this (2026-11-18: "try not to take up
/// more than 5 MB"); oldest entries go first if it would.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// How many of the cheapest captured prices an entry keeps.
pub const PRICES_KEPT: usize = 5;

/// One filter line as the user had it when they pressed Search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilterLine {
    pub text: String,
    /// Ticked when the search ran. A memory aid only — never a control.
    pub enabled: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Its panel heading (Prefixes, Suffixes, Totals …). Empty on entries
    /// saved before 2026-11-18: those show without headings.
    #[serde(default)]
    pub group: String,
}

/// One captured price (the cheapest listings, cheapest first).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PriceLine {
    pub amount: f64,
    pub currency: String,
    /// The same price in divines, when the rate was known at the time.
    pub divine: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since 1970, UTC (sorts cleanly, timezone-proof).
    pub when_utc: i64,
    pub league: String,
    pub name: String,
    pub base_type: String,
    pub rarity: String,
    /// Every filter line the user could tick, with its tick and bounds.
    pub filters: Vec<FilterLine>,
    /// True when the user's own filters found listings. False means the
    /// user's search found ZERO and the prices (if any) came from a
    /// loosened search — `relaxed_to` says which.
    pub exact: bool,
    pub relaxed_to: Option<String>,
    /// How many listings the search that produced the prices matched.
    pub total: u64,
    pub prices: Vec<PriceLine>,
}

impl Entry {
    /// Build an entry from what the user asked for (`asked`, captured at
    /// the moment Search was pressed) and what came back.
    pub fn new(asked: &ItemUi, league: &str, comps: &[CompRow], total: u64, rung: RelaxRung, when_utc: i64) -> Self {
        let filters = asked
            .rows
            .iter()
            // Only real filter lines: runes, corruption add-ons, gem
            // effects, hidden rows and unmapped lines were never choices.
            .filter(|r| !r.kind.never_a_filter() && !r.hidden)
            .filter(|r| r.stat_id.is_some() || r.prop.is_some())
            .map(|r| FilterLine { text: r.text.clone(), enabled: r.enabled, min: r.min_filter, max: r.max_filter, group: r.group().to_string() })
            .collect();
        let prices = comps
            .iter()
            .take(PRICES_KEPT)
            .map(|c| PriceLine { amount: c.amount, currency: c.currency.clone(), divine: c.divine })
            .collect();
        let exact = rung == RelaxRung::UserFilters && !comps.is_empty();
        Entry {
            when_utc,
            league: league.to_string(),
            name: asked.name.clone(),
            base_type: asked.base_type.clone(),
            rarity: asked.rarity.clone(),
            filters,
            exact,
            relaxed_to: (rung != RelaxRung::UserFilters).then(|| rung.label().to_string()),
            total,
            prices,
        }
    }

    /// Which folder this search belongs in: the item's full name (with its
    /// rarity, so a white base and a rare of the same base stay apart).
    pub fn folder_key(&self) -> String {
        format!("{}|{}|{}", self.rarity, self.name, self.base_type)
    }

    /// The item as the panel titles it: uniques by name, others by base.
    pub fn item_label(&self) -> String {
        if self.rarity.eq_ignore_ascii_case("unique") && !self.name.is_empty() {
            format!("{} — {}", self.name, self.base_type)
        } else {
            self.base_type.clone()
        }
    }
}

/// One item's searches. `entries[0]` is the newest.
#[derive(Debug)]
pub struct Folder<'a> {
    pub key: String,
    pub entries: Vec<&'a Entry>,
}

/// The diary itself, newest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<Entry>,
}

impl History {
    /// Add the newest entry, then trim to the user's limit `cap`.
    pub fn push(&mut self, e: Entry, cap: usize) {
        self.entries.insert(0, e);
        self.trim(cap);
    }

    /// Keep the newest `cap` entries (clamped to the Settings range), and
    /// drop more of the oldest if the file would pass `MAX_BYTES`.
    pub fn trim(&mut self, cap: usize) {
        self.entries.truncate(cap.clamp(MIN_CAPACITY, MAX_CAPACITY));
        // Measure the file once, then subtract each entry dropped.
        let mut bytes = serde_json::to_vec(self).map_or(0, |b| b.len());
        while self.entries.len() > 1 && bytes > MAX_BYTES {
            if let Some(old) = self.entries.pop() {
                bytes -= serde_json::to_vec(&old).map_or(0, |b| b.len() + 1).min(bytes);
            }
        }
    }

    /// This league's entries grouped into folders by the item's full name,
    /// the most recently searched item first; each folder's searches newest
    /// first. (Two different items with the same name would share a folder
    /// — to revisit once the concept is proven.)
    pub fn folders<'a>(&'a self, league: &'a str) -> Vec<Folder<'a>> {
        let mut out: Vec<Folder<'a>> = Vec::new();
        for e in self.for_league(league) {
            let key = e.folder_key();
            match out.iter_mut().find(|f| f.key == key) {
                Some(f) => f.entries.push(e),
                None => out.push(Folder { key, entries: vec![e] }),
            }
        }
        out
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Entries for one league (switching leagues scopes the view;
    /// old-economy prices are never mixed in as if current).
    pub fn for_league<'a>(&'a self, league: &'a str) -> impl Iterator<Item = &'a Entry> + 'a {
        self.entries.iter().filter(move |e| e.league == league)
    }

    /// Read `history.json`. Missing or unreadable → an empty diary (never
    /// a crash; a broken file is reported and left for inspection until
    /// the next save replaces it).
    pub fn load() -> History {
        let path = path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                eprintln!("[history] {} unreadable ({e}) — starting empty", path.display());
                History::default()
            }),
            Err(_) => History::default(),
        }
    }

    /// Write `history.json` safely: to a temporary file, then swapped in,
    /// so a crash mid-write can never leave half a file. Readable by its
    /// owner only (`crate::private_files`).
    pub fn save(&self) {
        let path = path();
        // Compact (not pretty-printed): about a third smaller on disk.
        // Owner-only: the user's searches are nobody else's business.
        let result = crate::private_files::write(&path, &serde_json::to_vec(self).unwrap_or_default());
        if let Err(e) = result {
            eprintln!("[history] could not save {}: {e}", path.display());
        }
    }
}

/// `history.json` sits alongside the settings file.
pub fn path() -> PathBuf {
    crate::config::config_path().with_file_name("history.json")
}

pub fn now_utc() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    fn real_ui(f: &str) -> ItemUi {
        // Read as the clipboard would be (one fixture is Latin-1).
        let text = crate::item_text::decode_clipboard(&std::fs::read(format!("test-items/{f}.txt")).unwrap());
        let item = parse_item_text(&text).unwrap();
        let cat = crate::stat_map::Catalog::load_default().expect("stats catalog");
        ItemUi::build(&item, &cat)
    }

    fn comp(amount: f64, currency: &str, divine: Option<f64>) -> CompRow {
        CompRow { amount, currency: currency.into(), listing_type: "~price".into(), listed_utc: None, divine, exalted: None, seller_count: 1 }
    }

    #[test]
    fn entry_records_what_the_user_asked_for() {
        let mut ui = real_ui("crossbow-rare");
        // The user ticks the first unticked filter line before pressing.
        let i = ui.rows.iter().position(|r| !r.enabled && r.stat_id.is_some()).unwrap();
        ui.rows[i].enabled = true;
        let comps: Vec<_> = (1..=8).map(|n| comp(n as f64, "exalted", Some(n as f64 / 100.0))).collect();
        let e = Entry::new(&ui, "Forbidden Rites", &comps, 42, RelaxRung::UserFilters, 1_700_000_000);
        assert!(e.exact && e.relaxed_to.is_none());
        assert_eq!(e.prices.len(), PRICES_KEPT, "only the five cheapest are kept");
        assert_eq!(e.prices[0].amount, 1.0);
        assert!(e.filters.iter().any(|f| f.enabled && f.text == ui.rows[i].text));
        // Unmapped / never-a-filter lines are not memory-aid lines.
        assert!(e.filters.len() <= ui.rows.len());
    }

    #[test]
    fn zeros_are_kept_and_said_plainly() {
        let ui = real_ui("crossbow-rare");
        // Nothing at all, even after loosening.
        let e = Entry::new(&ui, "L", &[], 0, RelaxRung::BaseTypeOnly, 0);
        assert!(!e.exact);
        assert!(e.prices.is_empty() && e.relaxed_to.as_deref() == Some("base type only"));
        // The user's own filters found nothing; the ladder loosened them.
        // The zero must not be hidden behind the loosened prices.
        let e = Entry::new(&ui, "L", &[comp(3.0, "divine", Some(3.0))], 7, RelaxRung::BoundsDropped, 0);
        assert!(!e.exact);
        assert_eq!((e.relaxed_to.as_deref(), e.total, e.prices.len()), (Some("bounds relaxed"), 7, 1));
    }

    #[test]
    fn ring_keeps_the_newest_hundred_and_clear_empties_it() {
        let ui = real_ui("crossbow-rare");
        let mut h = History::default();
        for t in 0..(DEFAULT_CAPACITY + 5) as i64 {
            h.push(Entry::new(&ui, "L", &[], 0, RelaxRung::UserFilters, t), DEFAULT_CAPACITY);
        }
        assert_eq!(h.entries.len(), DEFAULT_CAPACITY);
        assert_eq!(h.entries[0].when_utc, DEFAULT_CAPACITY as i64 + 4, "newest first");
        assert_eq!(h.entries.last().unwrap().when_utc, 5, "oldest dropped");
        h.clear();
        assert!(h.entries.is_empty());
    }

    #[test]
    fn leagues_are_kept_apart_and_the_file_round_trips() {
        let ui = real_ui("unique-mjolner-latin1");
        let mut h = History::default();
        h.push(Entry::new(&ui, "Runes of Aldur", &[comp(1.0, "divine", Some(1.0))], 1, RelaxRung::UserFilters, 1), 20);
        h.push(Entry::new(&ui, "Forbidden Rites", &[], 0, RelaxRung::BaseTypeOnly, 2), 20);
        assert_eq!(h.for_league("Runes of Aldur").count(), 1);
        assert_eq!(h.for_league("Standard").count(), 0);
        let back: History = serde_json::from_str(&serde_json::to_string(&h).unwrap()).unwrap();
        assert_eq!(back, h);
        assert_eq!(h.entries[1].item_label(), "Mjölner — Torment Club");
    }

    #[test]
    fn searches_are_grouped_into_folders_by_item_name() {
        let coat = real_ui("crossbow-rare");
        let mj = real_ui("unique-mjolner-latin1");
        let mut h = History::default();
        for (ui, t) in [(&coat, 1), (&mj, 2), (&coat, 3)] {
            h.push(Entry::new(ui, "L", &[], 0, RelaxRung::UserFilters, t), 20);
        }
        let f = h.folders("L");
        assert_eq!(f.len(), 2, "one folder per item");
        // The most recently searched item comes first; inside, newest first.
        assert_eq!(f[0].entries.len(), 2);
        assert_eq!(f[0].entries[0].when_utc, 3);
        assert_eq!(f[0].entries[1].when_utc, 1);
        assert_eq!(f[1].entries[0].name, "Mjölner");
        assert!(h.folders("Other league").is_empty());
    }

    #[test]
    fn the_limit_is_adjustable_and_the_file_stays_under_5_mb() {
        let ui = real_ui("crossbow-rare");
        let mut h = History::default();
        for t in 0..60 {
            h.push(Entry::new(&ui, "L", &[], 0, RelaxRung::UserFilters, t), 50);
        }
        assert_eq!(h.entries.len(), 50);
        h.trim(5);
        assert_eq!(h.entries.len(), MIN_CAPACITY.min(50), "never below the Settings minimum");
        h.trim(100_000);
        assert!(h.entries.len() <= MAX_CAPACITY);
        // Huge entries: the 5 MB ceiling wins over the count.
        let mut big = Entry::new(&ui, "L", &[], 0, RelaxRung::UserFilters, 0);
        big.filters.iter_mut().for_each(|f| f.text = "x".repeat(40_000));
        let mut h = History::default();
        for t in 0..40 {
            let mut e = big.clone();
            e.when_utc = t;
            h.push(e, MAX_CAPACITY);
        }
        let bytes = serde_json::to_vec(&h).unwrap().len();
        assert!(bytes <= MAX_BYTES, "{bytes} bytes");
        assert!(h.entries.len() < 40, "some were dropped to stay under 5 MB");
        assert_eq!(h.entries[0].when_utc, 39, "the newest are the ones kept");
    }

    #[test]
    fn history_file_sits_beside_the_settings_file() {
        assert_eq!(path().parent(), crate::config::config_path().parent());
        assert_eq!(path().file_name().unwrap(), "history.json");
    }
}
