// Cut support gems -> the Uncut Support Gem they are cut from.
//
// 2026-11-16: checking a cut support shows the price of the
// uncut gem needed to cut it ("it's better to just buy an uncut level 5
// support and cut it"). Players see both and learn the rest themselves;
// the overlay never says a cut gem is worthless.
//
// The tier is NOT the numeral in the name (Bleed III is tier 5, Burgeon II
// tier 4) and the in-game copy does not print it, so it comes from a table
// built from poe2db's support gem list (data/support-gem-tiers.json;
// rebuild on patch day).
// Gems missing from the table (new in a patch) fall back to the
// exact-name trade panel, so nothing breaks.

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(serde::Deserialize)]
struct Entry {
    tier: u8,
    lineage: bool,
}

fn table() -> &'static HashMap<String, Entry> {
    static T: OnceLock<HashMap<String, Entry>> = OnceLock::new();
    T.get_or_init(|| {
        serde_json::from_str(include_str!("../data/support-gem-tiers.json")).unwrap_or_default()
    })
}

/// Lineage supports drop as they are (never cut). The copy's tag line says
/// so ("Support, Lineage, Projectile, Chaining" — real paste); the table
/// is the backup.
pub fn is_lineage(text: &str, name: &str) -> bool {
    text.lines().any(|l| l.trim().starts_with("Support") && l.contains(", Lineage"))
        || table().get(name).is_some_and(|e| e.lineage)
}

/// The Uncut Support Gem level a cut support is made from, if known.
pub fn uncut_level(name: &str) -> Option<u8> {
    table().get(name).filter(|e| !e.lineage).map(|e| e.tier)
}

/// poe.ninja / in-game name of that uncut gem.
pub fn uncut_name(level: u8) -> String {
    format!("Uncut Support Gem (Level {level})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_match_poe2db_gem_pages() {
        // Each checked against its own poe2db page, 2026-11-16.
        assert_eq!(uncut_level("Bleed III"), Some(5));
        assert_eq!(uncut_level("Burgeon II"), Some(4));
        assert_eq!(uncut_level("Crystalline Shards"), Some(1));
        assert_eq!(uncut_level("Rapid Attacks III"), Some(5));
        assert!(table().len() >= 500);
    }

    #[test]
    fn lineage_is_never_cut() {
        let t = std::fs::read_to_string("test-items/support-gem-dominus-grasp.txt").unwrap();
        assert!(is_lineage(&t, "Dominus' Grasp"));
        assert_eq!(uncut_level("Dominus' Grasp"), None);
        let t = std::fs::read_to_string("test-items/support-gem-crystalline-shards.txt").unwrap();
        assert!(!is_lineage(&t, "Crystalline Shards"));
        assert_eq!(uncut_level("Some Future Support"), None);
    }
}
