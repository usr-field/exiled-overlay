// Market alerts (2026-11-21): a desktop notice when an item the
// user starred (★) in the Market has moved more than their threshold over
// 7 days.
//
// The poe.ninja background rule (2026-11-21):
// - poe.ninja only, never GGG's trade site;
// - only when the user turns Market alerts on (off by default);
// - slow: at most one check every CHECK_EVERY (or the currency refresh
//   time, if that's longer), reusing the Market's numbers when fresh;
// - no starred items = no checks at all.
//
// Each item alerts once per direction: "up 27%" fires once, and fires
// again only after the move has dropped back under the threshold (or
// turned into a fall). That memory is kept in ui-state.json so a restart
// doesn't repeat old alerts.

use crate::ninja::MarketRow;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

/// The slowest pace allowed between background checks.
pub const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);

/// One alert to show.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub summary: String,
    pub body: String,
    /// The item's name: clicking the alert shows it in the Market.
    pub name: String,
    /// poe.ninja's id, for the item's picture in the notification.
    pub id: String,
}

/// Which starred items have moved past `pct` since they last alerted.
/// `alerted`: item id -> +1 (alerted rising) / -1 (alerted falling); it is
/// updated in place (re-armed when a move drops back under the threshold).
pub fn due(
    rows: &[MarketRow],
    watch: &BTreeSet<String>,
    pct: f64,
    unit: crate::market::PriceUnit,
    alerted: &mut BTreeMap<String, i8>,
) -> Vec<Alert> {
    let mut out = Vec::new();
    // Starred items no longer starred: forget them.
    alerted.retain(|id, _| watch.contains(id));
    for r in rows.iter().filter(|r| watch.contains(&r.id)) {
        let Some(c) = r.change_7d else { continue };
        if c.abs() < pct {
            alerted.remove(&r.id);
            continue;
        }
        let dir: i8 = if c > 0.0 { 1 } else { -1 };
        if alerted.get(&r.id) == Some(&dir) {
            continue; // already told
        }
        alerted.insert(r.id.clone(), dir);
        let way = if dir > 0 { "up" } else { "down" };
        out.push(Alert {
            summary: format!("{} {way} {}% this week", r.name, c.abs().round() as i64),
            body: format!("Now {} on poe.ninja. Starred in your Market. Click to see it there.", crate::market::price_words(r, unit)),
            name: r.name.clone(),
            id: r.id.clone(),
        });
    }
    out
}

/// The background checker's own clock and in-flight flag.
#[derive(Default)]
pub struct Checker {
    last: Option<Instant>,
    running: bool,
}

impl Checker {
    /// Time for a check? Only with alerts allowed, something starred, no
    /// check already running, and the pace respected.
    pub fn due(&self, allowed: bool, starred: bool, every: Duration) -> bool {
        allowed && starred && !self.running && self.last.is_none_or(|t| t.elapsed() >= every)
    }

    pub fn started(&mut self) {
        self.running = true;
        self.last = Some(Instant::now());
    }

    pub fn finished(&mut self) {
        self.running = false;
    }

    /// Alerts turned off: the next turn-on checks straight away.
    pub fn reset(&mut self) {
        if !self.running {
            self.last = None;
        }
    }
}

/// The pace: CHECK_EVERY, or the currency refresh time if longer.
pub fn every(cfg: &crate::config::Config) -> Duration {
    CHECK_EVERY.max(Duration::from_secs(cfg.refresh_minutes.max(1) * 60))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::PriceUnit;

    fn row(id: &str, change: f64) -> MarketRow {
        MarketRow {
            id: id.into(),
            name: id.replace('-', " "),
            group: "Currency".into(),
            divine: 2.0,
            exalted_per_divine: Some(200.0),
            change_7d: Some(change),
            spark: vec![],
            volume: 50.0,
            pair: None,
            pair_rate: None,
            chaos_per_divine: Some(10.0),
        }
    }

    #[test]
    fn alerts_once_per_direction_and_only_for_starred_items() {
        let watch: BTreeSet<String> = ["divine-orb".to_string(), "chaos-orb".to_string()].into();
        let mut seen = BTreeMap::new();
        let rows = vec![row("divine-orb", 27.4), row("chaos-orb", 3.0), row("not-starred", 90.0)];
        let a = due(&rows, &watch, 25.0, PriceUnit::Auto, &mut seen);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].summary, "divine orb up 27% this week");
        // Same move next check: no repeat.
        assert!(due(&rows, &watch, 25.0, PriceUnit::Auto, &mut seen).is_empty());
        // Turns into a big fall: alerts again.
        let a = due(&[row("divine-orb", -30.0)], &watch, 25.0, PriceUnit::Auto, &mut seen);
        assert_eq!(a[0].summary, "divine orb down 30% this week");
        // Drops under the threshold, then climbs back: re-armed.
        assert!(due(&[row("divine-orb", 5.0)], &watch, 25.0, PriceUnit::Auto, &mut seen).is_empty());
        assert_eq!(due(&[row("divine-orb", 26.0)], &watch, 25.0, PriceUnit::Auto, &mut seen).len(), 1);
    }

    #[test]
    fn checker_paces_and_needs_consent_and_stars() {
        let mut c = Checker::default();
        let every = Duration::from_secs(1800);
        assert!(!c.due(false, true, every), "alerts off: never");
        assert!(!c.due(true, false, every), "nothing starred: never");
        assert!(c.due(true, true, every), "first check straight away");
        c.started();
        assert!(!c.due(true, true, every), "one at a time");
        c.finished();
        assert!(!c.due(true, true, every), "then waits the full pace");
        c.reset();
        assert!(c.due(true, true, every), "turned off and on: checks again");
    }

    #[test]
    fn pace_never_faster_than_thirty_minutes() {
        let mut cfg = crate::config::Config::default();
        cfg.refresh_minutes = 5;
        assert_eq!(every(&cfg), CHECK_EVERY);
        cfg.refresh_minutes = 60;
        assert_eq!(every(&cfg), Duration::from_secs(3600));
    }
}
