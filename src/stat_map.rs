// stat_map.rs — Map parsed clipboard mods to trade2 stat ids.
//
// Catalog source (pinned by live probe, 2026-11-10, three rounds):
//   https://www.pathofexile2.com/api/trade2/data/stats   <- WRONG (HTML shell)
//   https://www.pathofexile.com/api/trade2/data/stats    <- THE ONE (854KB JSON)
// NOTE: the PoE2 trade API lives on the PoE1 domain under /api/trade2/.
//
// Matching rules, derived from real catalog greps:
//   * Game mod text " +92(91-96) to maximum Energy Shield" normalizes to
//     catalog label "# to maximum Energy Shield": sign + number + optional
//     (min-max) range collapse into a single '#'. Multiple numbers produce
//     multiple '#' in order.
//   * Family prefixes are first-class stat namespaces (counts from probe):
//     explicit.(3108) crafted.(1081) fractured.(1261) rune.(595)
//     enchant.(1001) desecrated.(755) implicit.(182) skill.(131)
//     pseudo.(36) sanctum.(164)
//     Family context disambiguates identical labels across namespaces.
//   * Plural trap: game writes "Charm Slots", catalog "Has # Charm Slot".
//     Last-word singular/plural tolerance required.
//
// 2b scope: catalog is loaded from a local cache file. HTTP fetching and
// cache refresh move to trade.rs in 2c alongside the search client.

use crate::item_parse::{ModKind, ParsedItem, ParsedMod};
use anyhow::{Context, Result};

#[derive(Debug, Clone, serde::Deserialize)]
struct StatsResponse {
    result: Vec<StatGroup>,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct StatGroup {
    id: String,
    #[serde(default)]
    label: Option<String>,
    entries: Vec<StatEntry>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct StatEntry {
    pub id: String,
    pub text: String,
    #[serde(rename = "type")]
    pub etype: String,
}

pub struct Catalog {
    pub entries: Vec<StatEntry>,
}

impl Catalog {
    /// Parse a raw catalog JSON document.
    pub fn parse(json: &str) -> Result<Catalog> {
        let resp: StatsResponse =
            serde_json::from_str(json).context("parsing trade2 stats catalog")?;
        let mut entries = Vec::new();
        for group in resp.result {
            entries.extend(group.entries);
        }
        Ok(Catalog { entries })
    }

    /// Load from the default cache path (~/.cache/exiled-overlay/trade-stats.json).
    pub fn load_default() -> Result<Catalog> {
        let home = std::env::var("HOME").context("HOME not set")?;
        let path = format!("{home}/.cache/exiled-overlay/trade-stats.json");
        let json = std::fs::read_to_string(&path)
            .with_context(|| format!("reading stats catalog at {path}"))?;
        Catalog::parse(&json)
    }

    /// The stat to search for `m` on this item: `find_match_signed`, then
    /// the "(Local)" copy when the mod is local on this item.
    ///
    /// GGG's trade list has two versions of a few stats: a global one and a
    /// "(Local)" one ("#% increased Attack Speed" and "#% increased Attack
    /// Speed (Local)"; 8 of them in 2026-12: attack speed, accuracy, flat
    /// and % armour, flat and % evasion, flat energy shield, block). The
    /// item's own text never says "(Local)", so the word match always took
    /// the global one, and on a weapon or armour piece that finds nothing:
    /// the trade site files those mods under "(Local)" (a real rare
    /// dagger, 2026-12-26: "no results" with 8% attack speed ticked; saved
    /// body-armour listings carry only the Local evasion/armour/ES stats).
    ///
    /// A mod is local when it changes a number the item itself shows, so
    /// that decides it (`local_on`), not a list of item classes: a weapon
    /// shows "Attacks per Second", a shield "Block chance", armour pieces
    /// their defences. Rings, amulets, belts, quivers and gloves' attack
    /// speed show none of those and keep the global stat.
    pub fn find_for_item<'a>(&'a self, item: &ParsedItem, m: &ParsedMod) -> Option<(&'a StatEntry, bool)> {
        let (e, negated) = self.find_match_signed(m)?;
        match self.local_twin(e) {
            Some(local) if local_on(item, &e.text) => Some((local, negated)),
            _ => Some((e, negated)),
        }
    }

    /// The "(Local)" copy of a stat, in the same family ("explicit.",
    /// "desecrated." …), if GGG lists one.
    fn local_twin(&self, e: &StatEntry) -> Option<&StatEntry> {
        let fam = e.id.split('.').next()?;
        let want = format!("{} (local)", normalize_entry_text(&e.text).to_lowercase());
        self.exact_in_family(&want, fam)
    }

    /// Map a parsed mod to its catalog entry. Family-aware:
    /// exact-label match inside the mod's family first, then singular/plural
    /// variant, then fuzzy word-overlap within the family, then fuzzy
    /// globally (penalized) as a last resort.
    /// Like `find_match`, but a "reduced" line with no stat of its own is
    /// matched to its "increased" twin, flagged `true` (negated): the trade
    /// site knows "30% reduced Attribute Requirements" only as −30 of
    /// "#% increased Attribute Requirements". 2026-11-18: map them
    /// (reversing the "reduced stays unmapped" choice) — a new player should
    /// be able to tick it and see what it does to the price.
    pub fn find_match_signed<'a>(&'a self, m: &ParsedMod) -> Option<(&'a StatEntry, bool)> {
        let norm = normalize_mod_text(&m.text).to_lowercase();
        let fam = family_for(m);
        if norm.contains(" reduced ") || norm.starts_with("reduced ") {
            // Its own stat first (exact), then the increased twin (exact),
            // before any fuzzy guess could pair it unsigned.
            if let Some(e) = self.exact_in_family(&norm, fam) {
                return Some((e, false));
            }
            let twin = norm.replacen("reduced", "increased", 1);
            if let Some(e) = self.exact_in_family(&twin, fam) {
                return Some((e, true));
            }
        }
        self.find_match(m).map(|e| (e, false))
    }

    pub fn find_match<'a>(&'a self, m: &ParsedMod) -> Option<&'a StatEntry> {
        let norm = normalize_mod_text(&m.text).to_lowercase();
        let fam = family_for(m);

        // 0. A granted skill with a level ("Grants Skill: Level 11 Heart of
        // Ice") lives in skill.*. GGG also lists ten of them without a level
        // under explicit.*, which the word match below would pick first
        // (found 2026-12-16).
        if norm.starts_with("grants skill: level ") {
            if let Some(e) = self.exact_in_family(&norm, "skill") {
                return Some(e);
            }
        }

        // 1. Exact match within family.
        if let Some(e) = self.exact_in_family(&norm, fam) {
            return Some(e);
        }

        // 2. Singular/plural last-word tolerance within family.
        let mod_sg = singular_last_word(&norm);
        for e in self.family_entries(fam) {
            let e_norm = normalize_entry_text(&e.text).to_lowercase();
            let e_pl = plural_last_word(&e_norm);
            if e_norm == mod_sg || e_pl == norm || e_norm == norm {
                return Some(e);
            }
        }

        // 3. Fuzzy within family.
        if let Some((e, score)) = self.best_fuzzy(&norm, fam, true) {
            if score >= 0.6 {
                return Some(e);
            }
        }

        // 4. Fuzzy globally (cross-family penalty).
        if let Some((e, score)) = self.best_fuzzy(&norm, "", false) {
            if score >= 0.75 {
                return Some(e);
            }
        }
        None
    }

    fn family_entries<'a>(&'a self, fam: &str) -> impl Iterator<Item = &'a StatEntry> {
        let prefix = format!("{fam}.");
        self.entries.iter().filter(move |e| e.id.starts_with(&prefix))
    }

    fn exact_in_family<'a>(&'a self, norm: &str, fam: &str) -> Option<&'a StatEntry> {
        self.family_entries(fam).find(|e| {
            normalize_entry_text(&e.text).to_lowercase() == norm
        })
    }

    fn best_fuzzy<'a>(
        &'a self,
        norm: &str,
        fam: &str,
        _in_family: bool,
    ) -> Option<(&'a StatEntry, f64)> {
        let target = word_set(norm);
        if target.is_empty() {
            return None;
        }
        let mut best: Option<(&StatEntry, f64)> = None;
        let pool: Vec<&StatEntry> = if fam.is_empty() {
            self.entries.iter().collect()
        } else {
            self.family_entries(fam).collect()
        };
        for e in pool {
            let cand = word_set(&normalize_entry_text(&e.text).to_lowercase());
            if cand.is_empty() {
                continue;
            }
            let inter = target.intersection(&cand).count();
            let union = target.union(&cand).count();
            let score = inter as f64 / union as f64;
            if best.map_or(true, |(_, s)| score > s) {
                best = Some((e, score));
            }
        }
        best
    }
}

/// Which stat-id namespace prefix fits this parsed mod.
/// League-survival T3: SHAPE-DRIFT check — is the cached catalog shaped
/// like a real trade2 stats response? Healthy catalogs carry thousands of
/// entries and all three families `find_match` consumes (explicit,
/// implicit, rune — the same buckets live gear lookups read, so a zero
/// here means live mapping is ALREADY broken, not merely stale).
/// Warn loudly, never fatal — the daemon runs partial, per design.
pub fn catalog_shape_warnings(cat: &Catalog) -> Vec<String> {
    let mut w = Vec::new();
    if cat.entries.is_empty() {
        w.push("stats catalog is EMPTY — schema drift or bad cache. Fix: exiled-overlay --refresh-static".to_string());
        return w;
    }
    for fam in ["explicit", "implicit", "rune"] {
        if cat.family_entries(fam).next().is_none() {
            w.push(format!(
                "stats catalog family '{fam}' has ZERO entries — schema drift suspected. Fix: exiled-overlay --refresh-static"
            ));
        }
    }
    if cat.entries.len() < 500 {
        w.push(format!(
            "stats catalog suspiciously small ({} entries) — partial cache or schema drift. Fix: exiled-overlay --refresh-static",
            cat.entries.len()
        ));
    }
    w
}
/// Is a mod with this (global) stat text local on this item? Yes when the
/// item shows the number the mod changes. Attack mods (speed, accuracy,
/// damage, critical hit chance) change a weapon's own numbers, which every
/// weapon shows with "Attacks per Second"; defence and block mods change
/// the item's own Armour / Evasion Rating / Energy Shield / Block chance.
/// Damage and critical hit chance have no "(Local)" copy today (the weapon
/// version is the only one with that wording); they're here so a copy GGG
/// adds later is picked up the same way.
pub fn local_on(item: &ParsedItem, stat_text: &str) -> bool {
    let t = stat_text.to_lowercase();
    let shows = |p: &str| item.property(p).is_some();
    let property = if t.contains("attack speed") || t.contains("accuracy") || t.contains("critical hit chance") || t.contains(" damage") {
        "Attacks per Second"
    } else if t.contains("block") {
        "Block chance"
    } else if t.contains("energy shield") {
        "Energy Shield"
    } else if t.contains("evasion") {
        "Evasion Rating"
    } else if t.contains("armour") {
        "Armour"
    } else {
        return false;
    };
    shows(property)
}

pub fn family_for(m: &ParsedMod) -> &'static str {
    if m.kind == ModKind::Rune || m.tags.iter().any(|t| t == "rune") {
        "rune"
    } else if m.kind == ModKind::Corruption {
        // Never a filter, but mapped so it never trips the partial-pricing
        // warning; enchant.* is where the trade site files these.
        "enchant"
    } else if m.kind == ModKind::Implicit {
        "implicit"
    } else {
        // Prefix, Suffix, Other, Unique all live in explicit.* on the
        // trade site's stat filter list.
        //
        // Desecrated mods map here too, on purpose (Design choice
        // 2026-11-16: price the outcome, not the mod's origin). Live probe: an
        // explicit.* filter already matches desecrated, crafted and
        // fractured copies of the same stat — zero misses each — so
        // explicit is the source-agnostic search. desecrated.* would have
        // demanded "this mod must be desecrated".
        "explicit"
    }
}

/// Normalize GAME mod text: collapse each signed number (+ optional
/// parenthesized base range) into a single '#'.
///   "+92(91-96) to maximum Energy Shield" -> "# to maximum Energy Shield"
///   "89(80-91)% increased Energy Shield"  -> "#% increased Energy Shield"
///   "Has 2(1-3) Charm Slots"               -> "Has # Charm Slots"
pub fn normalize_mod_text(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let num_start = c.is_ascii_digit()
            || ((c == '+' || c == '-')
                && chars.get(i + 1).map_or(false, |n| n.is_ascii_digit()));
        if num_start {
            i += 1; // consume sign-or-first-digit
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            // Swallow a "(min-max)" range if present.
            if chars.get(i) == Some(&'(') {
                while i < chars.len() && chars[i] != ')' {
                    i += 1;
                }
                if i < chars.len() {
                    i += 1; // consume ')'
                }
            }
            out.push('#');
        } else {
            out.push(c);
            i += 1;
        }
    }
    // The game pluralises affix-limit lines ("+2 Prefix Modifiers
    // allowed", Penumbra/Tenebrous bases) but the catalog only has the
    // singular — GGG's own item data files both under the same stat.
    collapse_spaces(&out)
        .replace("# Prefix Modifiers allowed", "# Prefix Modifier allowed")
        .replace("# Suffix Modifiers allowed", "# Suffix Modifier allowed")
}

/// Normalize CATALOG label text: '#'-placeholders stay, but tidy spacing.
/// (Catalog labels are already '#'-shaped; this mostly guards whitespace.)
pub fn normalize_entry_text(text: &str) -> String {
    collapse_spaces(text.trim())
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn word_set(s: &str) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    for tok in s.split(|c: char| !c.is_alphanumeric()) {
        if !tok.is_empty() {
            set.insert(tok.to_lowercase());
        }
    }
    set
}

/// "Charm Slots" -> "Charm Slot" (last word, conservative singularization).
fn singular_last_word(s: &str) -> String {
    let trimmed = s.trim_end();
    match trimmed.rfind(' ') {
        Some(pos) => {
            let (head, last) = trimmed.split_at(pos);
            let last = last.trim();
            let sing = strip_plural(last);
            format!("{} {}", head.trim(), sing)
        }
        None => strip_plural(trimmed).to_string(),
    }
}

/// "Charm Slot" -> "Charm Slots" (inverse tolerance).
fn plural_last_word(s: &str) -> String {
    let trimmed = s.trim_end();
    match trimmed.rfind(' ') {
        Some(pos) => {
            let (head, last) = trimmed.split_at(pos);
            let last = last.trim();
            let plur = if last.ends_with('s') {
                last.to_string()
            } else {
                format!("{last}s")
            };
            format!("{} {}", head.trim(), plur)
        }
        None => {
            if trimmed.ends_with('s') {
                trimmed.to_string()
            } else {
                format!("{trimmed}s")
            }
        }
    }
}

fn strip_plural(w: &str) -> String {
    if w.len() > 3 && w.ends_with('s') {
        w[..w.len() - 1].to_string()
    } else {
        w.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item_parse::{ModKind, ParsedMod};

    // Mini-catalog mirroring the exact labels grepped from the real probe
    // response on 2026-11-10 (trade2-stats-poe2host.json).
    const MINI: &str = r##"{
      "result": [
        { "id": "explicit", "label": "Explicit", "entries": [
          { "id": "explicit.stat_a1", "text": "# to maximum Energy Shield", "type": "explicit" },
          { "id": "explicit.stat_a2", "text": "#% increased Energy Shield", "type": "explicit" },
          { "id": "explicit.stat_a3", "text": "#% to Cold Resistance", "type": "explicit" },
          { "id": "explicit.stat_a4", "text": "#% to Fire Resistance", "type": "explicit" },
          { "id": "explicit.stat_a5", "text": "#% faster start of Energy Shield Recharge", "type": "explicit" }
        ]},
        { "id": "implicit", "label": "Implicit", "entries": [
          { "id": "implicit.stat_i1", "text": "#% increased Stun Threshold", "type": "implicit" },
          { "id": "implicit.stat_i2", "text": "Has # Charm Slot", "type": "implicit" }
        ]},
        { "id": "rune", "label": "Rune", "entries": [
          { "id": "rune.stat_r1", "text": "#% increased Armour, Evasion and Energy Shield", "type": "rune" }
        ]},
        { "id": "desecrated", "label": "Desecrated", "entries": [
          { "id": "desecrated.stat_d1", "text": "# to maximum Energy Shield", "type": "desecrated" }
        ]}
      ]
    }"##;

    fn cat() -> Catalog {
        Catalog::parse(MINI).expect("mini catalog must parse")
    }

    fn mkm(text: &str, kind: ModKind, tags: Vec<&str>) -> ParsedMod {
        ParsedMod {
            text: text.to_string(),
            value: None,
            min: None,
            max: None,
            kind,
            tier: None,
            tags: tags.into_iter().map(|s| s.to_string()).collect(),
            braced: true,
        }
    }

    #[test]
    fn normalizes_numbers_to_placeholders() {
        assert_eq!(
            normalize_mod_text("+92(91-96) to maximum Energy Shield"),
            "# to maximum Energy Shield"
        );
        assert_eq!(
            normalize_mod_text("89(80-91)% increased Energy Shield"),
            "#% increased Energy Shield"
        );
        assert_eq!(normalize_mod_text("Has 2(1-3) Charm Slots"), "Has # Charm Slots");
        assert_eq!(
            normalize_mod_text("36% increased Armour, Evasion and Energy Shield"),
            "#% increased Armour, Evasion and Energy Shield"
        );
        assert_eq!(normalize_mod_text("# to maximum Energy Shield"), "# to maximum Energy Shield");
    }

    #[test]
    fn maps_explicit_mods() {
        let c = cat();
        let m = mkm("+92(91-96) to maximum Energy Shield", ModKind::Prefix, vec![]);
        let e = c.find_match(&m).expect("flat ES must map");
        assert_eq!(e.id, "explicit.stat_a1");

        let m = mkm("89(80-91)% increased Energy Shield", ModKind::Prefix, vec![]);
        let e = c.find_match(&m).expect("pct ES must map");
        assert_eq!(e.id, "explicit.stat_a2");

        let m = mkm("+16(16-20)% to Cold Resistance", ModKind::Suffix, vec![]);
        let e = c.find_match(&m).expect("cold res must map");
        assert_eq!(e.id, "explicit.stat_a3");
    }

    #[test]
    fn family_disambiguates_identical_labels() {
        let c = cat();
        // Same label text in explicit.* and desecrated.*: a desecrated mod
        // now maps to EXPLICIT — the source-agnostic search (live probe 2026-11-16; see family_for).
        let m = mkm("+29(26-30) to maximum Energy Shield", ModKind::Other, vec!["desecrated"]);
        let e = c.find_match(&m).expect("desecrated flat ES must map");
        assert!(e.id.starts_with("explicit."), "got {}", e.id);
        assert_eq!(family_for(&m), "explicit");

        let m = mkm("+92(91-96) to maximum Energy Shield", ModKind::Prefix, vec![]);
        assert_eq!(family_for(&m), "explicit");
    }

    #[test]
    fn maps_implicit_and_handles_plural() {
        let c = cat();
        // Game says "Slots", catalog says "Slot".
        let m = mkm("Has 2(1-3) Charm Slots", ModKind::Implicit, vec![]);
        let e = c.find_match(&m).expect("charm slots must map despite plural");
        assert_eq!(e.id, "implicit.stat_i2");

        let m = mkm("29(20-30)% increased Stun Threshold", ModKind::Implicit, vec![]);
        let e = c.find_match(&m).expect("stun threshold must map");
        assert_eq!(e.id, "implicit.stat_i1");
    }

    #[test]
    fn maps_rune_via_rune_family() {
        let c = cat();
        let m = mkm("36% increased Armour, Evasion and Energy Shield", ModKind::Rune, vec!["rune"]);
        assert_eq!(family_for(&m), "rune");
        let e = c.find_match(&m).expect("rune must map");
        assert_eq!(e.id, "rune.stat_r1");
    }

    #[test]
    fn shape_check_flags_empty_catalog() {
        let mut c = cat();
        c.entries.clear();
        let w = catalog_shape_warnings(&c);
        assert_eq!(w.len(), 1, "empty catalog must warn exactly once: {w:?}");
        assert!(w[0].contains("EMPTY"), "warning must name the problem: {w:?}");
    }

    #[test]
    fn shape_check_mini_has_core_families_but_flags_size() {
        let w = catalog_shape_warnings(&cat());
        assert!(
            w.iter().all(|x| !x.contains("ZERO entries")),
            "MINI covers explicit/implicit/rune; none may be reported missing: {w:?}"
        );
        assert!(
            w.iter().any(|x| x.contains("suspiciously small")),
            "tiny catalog must trip the size floor: {w:?}"
        );
    }
    #[test]
    fn unmatched_mod_returns_none() {
        let c = cat();
        let m = mkm("When you kill a Rare monster, you gain its Modifiers for 60 seconds",
                    ModKind::Unique, vec![]);
        assert!(c.find_match(&m).is_none());
    }
}

// ------------------------------------------ league-survival hardening ----
// Canonical cache path + age helper, shared by
// --refresh-static and the startup drift check. Multiple impl blocks on
// one type are legal Rust; this keeps the original 2b code untouched.

impl Catalog {
    /// Canonical cache path for the stats catalog.
    pub fn cache_path() -> std::path::PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        std::path::PathBuf::from(format!(
            "{home}/.cache/exiled-overlay/trade-stats.json"
        ))
    }

    /// Age of the cached catalog in seconds (None = missing or unstattable).
    pub fn cache_age_secs() -> Option<u64> {
        let meta = std::fs::metadata(Self::cache_path()).ok()?;
        meta.modified().ok()?.elapsed().ok().map(|d| d.as_secs())
    }
}

#[cfg(test)]
mod local_stat_tests {
    use super::*;

    /// Every mod in every real capture whose stat has a "(Local)" copy:
    /// "fixture | mod | local/global". Printed by the survey test.
    fn survey() -> Vec<String> {
        let cat = Catalog::load_default().expect("stats catalog");
        let mut out = Vec::new();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/test-items");
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()).collect();
        files.sort();
        for f in files {
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let Some(item) = crate::item_parse::parse_item_text(&text) else { continue };
            for m in &item.mods {
                let Some((plain, _)) = cat.find_match_signed(m) else { continue };
                if cat.local_twin(plain).is_none() {
                    continue;
                }
                let (chosen, _) = cat.find_for_item(&item, m).unwrap();
                let how = if chosen.text.contains("(Local)") { "local" } else { "global" };
                out.push(format!("{} | {} | {} | {how}", f.file_name().unwrap().to_string_lossy(), item.item_class, m.text));
            }
        }
        out
    }

    // Real captures: a mod is searched as its "(Local)" stat exactly when
    // it changes a number the item shows (a real rare dagger, 2026-12-26).
    #[test]
    fn local_mods_on_weapons_and_armour_global_elsewhere() {
        let got = survey();
        for want in [
            // a real rare dagger: "no results" before this fix.
            "dagger-rare-local-attack-speed.txt | Daggers | 8(8-10)% increased Attack Speed | local",
            "bow.txt | Bows | +76(73-97) to Accuracy Rating | local",
            "shield-rare.txt | Shields | +136(128-149) to Armour | local",
            "buckler-rare.txt | Bucklers | 29(25-30)% increased Block chance | local",
            "focus-rare.txt | Foci | +10(10-17) to maximum Energy Shield | local",
            "helmet-rare.txt | Helmets | +66(61-73) to maximum Energy Shield | local",
            "twice-corrupted-corsair.txt | Body Armours | 33(33-38)% increased Evasion Rating | local",
            "gloves-rare-before-runeforge.txt | Gloves | +106(88-116) to Evasion Rating | local",
            // No number of the item's own changes: global.
            "gloves-rare-before-runeforge.txt | Gloves | +350(347-450) to Accuracy Rating | global",
            "belt-rare.txt | Belts | +17(12-22) to Armour | global",
            "jewel-rare-emerald.txt | Jewels | 13(10-20)% increased Evasion Rating | global",
        ] {
            assert!(got.iter().any(|l| l == want), "missing: {want}\n{}", got.join("\n"));
        }
        // Stats with no "(Local)" copy are never changed by this.
        let cat = Catalog::load_default().unwrap();
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/test-items/dagger-rare-local-attack-speed.txt")).unwrap();
        let item = crate::item_parse::parse_item_text(&text).unwrap();
        for m in &item.mods {
            let plain = cat.find_match_signed(m).map(|(e, _)| e.id.clone());
            let chosen = cat.find_for_item(&item, m).map(|(e, _)| e.id.clone());
            if !m.text.contains("Attack Speed") {
                assert_eq!(plain, chosen, "{}", m.text);
            }
        }
    }
}
