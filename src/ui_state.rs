// What the panel remembers between opens (Settings → Window, 2026-11-20): which side panels were open, the Market's tab and group,
// which History folders were open, and the searches open inside them. A small file beside config.toml,
// ui-state.json. Each part is only used when its Settings switch is on.
// Nothing here is a setting the user types; it's where they left things.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UiState {
    /// History was open when the panel last closed.
    #[serde(default)]
    pub history_open: bool,
    /// The Market was open when the panel last closed.
    #[serde(default)]
    pub market_open: bool,
    /// The Market's last tab ("movers", "busiest", "watchlist", "all").
    #[serde(default)]
    pub market_view: Option<String>,
    /// The Market's last group filter (poe.ninja group id); None = all.
    #[serde(default)]
    pub market_group: Option<String>,
    /// History folders left open (folder keys).
    #[serde(default)]
    pub history_folders: BTreeSet<String>,
    /// Search cards left open inside History folders ("folder key|time").
    #[serde(default)]
    pub history_searches: BTreeSet<String>,
    /// Market alerts already shown: item id -> +1 rising / -1 falling, so
    /// a restart doesn't repeat them (`crate::alerts`).
    #[serde(default)]
    pub market_alerted: std::collections::BTreeMap<String, i8>,
    /// The user's league ended with no new one up yet, so the overlay is
    /// waiting in Standard/Hardcore and moves on when one starts
    /// (`trade::next_league`). Picking a league by hand clears it.
    #[serde(default)]
    pub league_parked: bool,
    /// "X has ended. Now pricing in Y.": kept until the panel has shown it.
    #[serde(default)]
    pub league_note: Option<String>,
    /// The newest Exiled Overlay release heard of, and the last one the
    /// user got a notification about (`crate::app_update`).
    #[serde(default)]
    pub update_latest: Option<String>,
    #[serde(default)]
    pub update_notified: Option<String>,
}

fn path() -> PathBuf {
    crate::config::config_path().with_file_name("ui-state.json")
}

pub fn load() -> UiState {
    std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Change part of the remembered state and save it (only if it changed).
pub fn update(f: impl FnOnce(&mut UiState)) {
    let old = load();
    let mut new = old.clone();
    f(&mut new);
    if new == old {
        return;
    }
    let ok = crate::private_files::write(&path(), serde_json::to_string_pretty(&new).unwrap_or_default().as_bytes());
    if let Err(e) = ok {
        eprintln!("warning: saving ui-state.json failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A ui-state.json saved before "remember open searches" existed still
    // loads, with no searches open; new files keep the open searches.
    #[test]
    fn open_searches_round_trip_and_old_files_load() {
        let old: UiState = serde_json::from_str(r#"{"history_open":true,"history_folders":["a"]}"#).unwrap();
        assert!(old.history_searches.is_empty());
        assert!(old.history_open);
        let mut st = UiState::default();
        st.history_searches.insert("folder|1700000000".into());
        let back: UiState = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
        assert_eq!(back, st);
    }
}
