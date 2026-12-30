// GGG's three lists kept up to date by themselves (2026-11-18:
// "ideally a user never has to touch a terminal").
//
//   * the mod list   (/api/trade2/data/stats  → trade-stats.json)
//   * the name list  (/api/trade2/data/static → trade-static.json)
//   * the item types (/api/trade2/data/filters → trade-filters.json), so a
//     class GGG adds (Traps, 1.0) is searched as "any of its kind" without
//     an app update
//
// When they're fetched:
//   * at startup, in the background, if a list was last checked more than
//     a day ago;
//   * when a price check meets a line the mod list doesn't know, at most
//     once an hour (lines GGG never lists, like Liminal Coil's curse line,
//     would otherwise fetch on every check);
//   * when a rare item's class has no known category, also at most hourly;
//   * when the user presses Update now in Settings, or runs --refresh-static.
//
// "If it's the same, ignore it": a fetched list whose contents
// match the saved one — the same entries, whatever their order (GGG
// reshuffles; probe 2026-11-18: 8,236 identical entries, different bytes) —
// is not written; only its "last checked" time moves. A changed list is
// validated first, then swapped in whole (temp file + rename). A failed
// fetch changes nothing.
//
// Probe 2026-11-18: these two lists carry NO rate-limit headers (only
// "cache for 4 hours"), and they're separate from the search limits.

use anyhow::Result;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// A list older than this is checked at startup.
pub const DAILY: Duration = Duration::from_secs(24 * 3600);
/// Unknown-line checks happen at most this often.
pub const MISS_COOLDOWN: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The contents changed and the new list is saved.
    Updated,
    /// Same contents as the saved list: ignored (only "last checked" moves).
    Unchanged,
}

/// The contents of a GGG list in a fixed order: every group's id and every
/// entry, each written with sorted keys, then sorted. (The ids count: a new
/// category filled with known items is a change, see `ninja::new_groups`.) Two lists with the
/// same entries give the same fingerprint, whatever order GGG sends.
pub fn fingerprint(body: &str) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let groups = v["result"].as_array()?;
    let mut entries: Vec<String> = groups
        .iter()
        // The mod and name lists keep theirs under "entries", the item
        // types under "filters".
        .flat_map(|g| g["entries"].as_array().or(g["filters"].as_array()).cloned().unwrap_or_default())
        .map(|e| e.to_string())
        .chain(groups.iter().map(|g| format!("group {}", g["id"])))
        .collect();
    entries.sort();
    Some(entries)
}

/// Save a fetched (already validated) list at `path` unless its contents
/// match what's there; either way the file's time becomes "now", which is
/// what "last checked" reads.
pub fn store(path: &Path, body: &str) -> Result<Outcome> {
    if let Ok(old) = std::fs::read_to_string(path) {
        if fingerprint(&old).is_some() && fingerprint(&old) == fingerprint(body) {
            let f = std::fs::OpenOptions::new().write(true).open(path)?;
            f.set_modified(SystemTime::now())?;
            return Ok(Outcome::Unchanged);
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path)?;
    Ok(Outcome::Updated)
}

/// How long ago a list was last checked (None: no list saved).
pub fn age(path: &Path) -> Option<Duration> {
    let t = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(SystemTime::now().duration_since(t).unwrap_or_default())
}

/// One mod-list download at a time: the startup check and a price check
/// can both want it, and both would write the same temporary file.
static MODS_TURN: Mutex<()> = Mutex::new(());

pub fn refresh_mods() -> Result<Outcome> {
    let _turn = MODS_TURN.lock().unwrap_or_else(|e| e.into_inner());
    fetch_and_store_mods()
}

/// A price check found no usable mod list (2026-12-26: a first start with
/// no connection used to need a restart or Update now). Fetch it right
/// away, unless a download that was already running has just saved one.
pub fn mods_now() -> Result<()> {
    let _turn = MODS_TURN.lock().unwrap_or_else(|e| e.into_inner());
    if crate::stat_map::Catalog::load_default().is_ok() {
        return Ok(());
    }
    fetch_and_store_mods().map(|_| ())
}

fn fetch_and_store_mods() -> Result<Outcome> {
    let (body, _) = crate::trade::fetch_stats_json()?;
    store(&crate::stat_map::Catalog::cache_path(), &body)
}

pub fn refresh_names() -> Result<Outcome> {
    let (body, _) = crate::ninja::fetch_static_body()?;
    store(&crate::ninja::static_names_path(), &body)
}

/// Where GGG's item-type list is kept.
pub fn types_path() -> std::path::PathBuf {
    crate::stat_map::Catalog::cache_path().with_file_name("trade-filters.json")
}

/// GGG's item categories as (id, text), e.g. ("weapon.trap", "Trap").
/// Validated: fewer than 30 = the list changed shape, so it isn't trusted.
pub fn parse_types(body: &str) -> Result<Vec<(String, String)>> {
    let v: serde_json::Value = serde_json::from_str(body)?;
    let out: Vec<(String, String)> = v["result"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["filters"].as_array().into_iter().flatten())
        .filter(|f| f["id"] == "category")
        .flat_map(|f| f["option"]["options"].as_array().into_iter().flatten())
        .filter_map(|o| Some((o["id"].as_str()?.to_string(), o["text"].as_str()?.to_string())))
        .collect();
    anyhow::ensure!(out.len() >= 30, "GGG's item-type list has only {} categories — shape drift?", out.len());
    Ok(out)
}

/// The saved item types (empty when there's no usable list).
pub fn saved_types() -> Vec<(String, String)> {
    std::fs::read_to_string(types_path()).ok().and_then(|b| parse_types(&b).ok()).unwrap_or_default()
}

pub fn refresh_types() -> Result<Outcome> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(crate::trade::UA)
        .timeout(Duration::from_secs(30))
        .build()?;
    let body = client
        .get("https://www.pathofexile.com/api/trade2/data/filters")
        .send()?
        .error_for_status()?
        .text()?;
    parse_types(&body)?;
    store(&types_path(), &body)
}

/// Startup: check each list that's more than a day old (or missing).
pub fn refresh_if_stale() {
    let stale = |p: &Path| age(p).is_none_or(|a| a > DAILY);
    if stale(&crate::stat_map::Catalog::cache_path()) {
        log("mod list", refresh_mods());
    }
    if stale(&crate::ninja::static_names_path()) {
        log("name list", refresh_names());
    }
    if stale(&types_path()) {
        log("item types", refresh_types());
    }
}

/// When the last unknown-line check was tried (successful or not).
static LAST_MISS_TRY: Mutex<Option<Instant>> = Mutex::new(None);

/// A price check met a line the mod list doesn't know. Fetch the mod list
/// again if it's due (last checked over an hour ago, and no try in the
/// last hour). True only when the list really changed — then the caller
/// matches the item again.
pub fn refresh_on_unknown_mod() -> bool {
    let checked_recently = age(&crate::stat_map::Catalog::cache_path()).is_some_and(|a| a < MISS_COOLDOWN);
    {
        let mut last = LAST_MISS_TRY.lock().unwrap();
        if checked_recently || last.is_some_and(|t| t.elapsed() < MISS_COOLDOWN) {
            return false;
        }
        *last = Some(Instant::now());
    }
    let r = refresh_mods();
    log("mod list (unknown line)", r.as_ref().map(|o| *o).map_err(|e| anyhow::anyhow!("{e:#}")));
    matches!(r, Ok(Outcome::Updated))
}

/// When the last unknown-class check was tried (successful or not).
static LAST_TYPE_TRY: Mutex<Option<Instant>> = Mutex::new(None);

/// A rare item's class has no known category: maybe GGG just added it.
/// Fetch the item types again, at most once an hour.
pub fn refresh_on_unknown_class() {
    let checked_recently = age(&types_path()).is_some_and(|a| a < MISS_COOLDOWN);
    {
        let mut last = LAST_TYPE_TRY.lock().unwrap();
        if checked_recently || last.is_some_and(|t| t.elapsed() < MISS_COOLDOWN) {
            return;
        }
        *last = Some(Instant::now());
    }
    log("item types (unknown class)", refresh_types());
}

fn log(what: &str, r: Result<Outcome>) {
    match r {
        Ok(Outcome::Updated) => eprintln!("[lists] {what}: updated"),
        Ok(Outcome::Unchanged) => eprintln!("[lists] {what}: no change"),
        Err(e) => eprintln!("[lists] {what}: couldn't fetch, kept the saved one ({e:#})"),
    }
}

/// For Settings: "checked 3 h ago" (or "not downloaded yet").
pub fn status_text() -> String {
    match age(&crate::stat_map::Catalog::cache_path()) {
        Some(a) => format!("checked {}", crate::panel::listed_ago(a.as_secs() as i64)),
        None => "not downloaded yet".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GGG's real lists before and after 1.0: the new one has Traps, and
    /// the difference counts as a change (so it's saved).
    #[test]
    fn a_new_item_type_is_noticed() {
        let old = std::fs::read_to_string("test-data/trade-filters-before-1.0.json").unwrap();
        let new = std::fs::read_to_string("test-data/trade-filters-1.0.json").unwrap();
        let trap = ("weapon.trap".to_string(), "Trap".to_string());
        assert!(!parse_types(&old).unwrap().contains(&trap));
        assert!(parse_types(&new).unwrap().contains(&trap));
        assert_ne!(fingerprint(&old), fingerprint(&new));
        assert!(parse_types(r#"{"result":[]}"#).is_err(), "a changed shape is never saved");
    }

    #[test]
    fn same_entries_in_another_order_are_ignored_and_changes_are_saved() {
        let dir = std::env::temp_dir().join(format!("lists-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("list.json");
        let a = r#"{"result":[{"id":"g1","entries":[{"id":"a","text":"A"},{"id":"b","text":"B"}]},{"id":"g2","entries":[{"text":"C","id":"c"}]}]}"#;
        // Same entries, groups and keys reordered (what GGG did on the probe).
        let a2 = r#"{"result":[{"id":"g2","entries":[{"id":"c","text":"C"}]},{"id":"g1","entries":[{"id":"b","text":"B"},{"id":"a","text":"A"}]}]}"#;
        let b = r#"{"result":[{"id":"g1","entries":[{"id":"a","text":"A"},{"id":"b","text":"B changed"}]},{"id":"g2","entries":[{"id":"c","text":"C"}]}]}"#;
        assert_eq!(store(&path, a).unwrap(), Outcome::Updated, "nothing saved yet");
        assert_eq!(store(&path, a2).unwrap(), Outcome::Unchanged);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), a, "an unchanged list is not rewritten");
        assert_eq!(store(&path, b).unwrap(), Outcome::Updated);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), b);
        assert!(age(&path).unwrap() < Duration::from_secs(5), "checked just now");
        std::fs::remove_dir_all(&dir).ok();
    }
}
