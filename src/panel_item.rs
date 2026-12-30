//! Pure-logic layer for the interactive panel.
//! NO GTK here — testable logic only. The panel (panel.rs) uses it.
//!
//! Three jobs:
//!   1. ItemUi: ParsedItem + matched stat ids -> per-mod rows for the checkbox UI.
//!   2. Relax ladder: zero-result search specs -> progressively looser retries.
//!   3. Listing processor: raw trade listings -> comp shelf (divine-normalized,
//!      same-seller collapsed, up to 10 rows, each with its listing age).

use crate::item_parse::{damage_average, property_number, rune_socket_count, ModKind, ParsedItem};
use crate::stat_map::Catalog;
use crate::trade::{Listing, PropFilter, StatFilter};

// ------------------------------------------------------------------ ItemUi --

/// One displayable mod row in the panel.
#[derive(Debug, Clone)]
pub struct ModRow {
    /// Original mod text (rolled values intact) — the visible label.
    pub text: String,
    /// Matched trade stat id, if the mapper found one.
    pub stat_id: Option<String>,
    pub kind: ModKind,
    /// The rolled value (first number), if any — seeds the stepper center.
    pub value: Option<f64>,
    /// Base range "(min-max)", if present — shown as a hint next to the steppers.
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Checked state — Continuation Spec Amendment 2026-11-15: rows default
    /// OFF; the player ticks the mods that matter, then presses Search.
    pub enabled: bool,
    /// Stepper values: None = UNSET ("has this mod at all").
    pub min_filter: Option<f64>,
    pub max_filter: Option<f64>,
    /// Set on item-property rows (DPS, APS, crit, reload, armour/evasion/ES).
    /// These have no stat id: they travel as trade2 equipment_filters.
    pub prop: Option<PropKey>,
    /// Disabled AND not drawn — the Physical DPS row on a mostly-elemental
    /// weapon (EE2's "hide_phys_dps" rule). Never serialized.
    pub hidden: bool,
    /// A "reduced" line searched as its "increased" twin with the sign
    /// flipped (`Catalog::find_match_signed`). The row keeps the player's
    /// own numbers ("at least 27% reduced"); only what's sent is flipped.
    pub negated: bool,
}

impl ModRow {
    /// Which heading the row sits under on the panel (and in History):
    /// Item, Totals, Implicit, Prefixes, Suffixes, Mods, Runes &
    /// corruption, Gem effects.
    pub fn group(&self) -> &'static str {
        if self.prop.is_some() {
            "Item"
        } else if self.stat_id.as_deref().is_some_and(|id| id.starts_with("pseudo.")) {
            "Totals"
        } else {
            match self.kind {
                ModKind::Implicit => "Implicit",
                ModKind::Prefix => "Prefixes",
                ModKind::Suffix => "Suffixes",
                ModKind::Rune | ModKind::Corruption => "Runes & corruption",
                ModKind::Info => "Gem effects",
                _ => "Mods",
            }
        }
    }

    /// The (min, max) to send for this row's (min, max) as the player sees
    /// them. A flipped "reduced" row: "at least 27% reduced" is the trade
    /// site's "increased ≤ −27", so the bounds swap sides and change sign.
    pub fn sent_bounds(&self, min: Option<f64>, max: Option<f64>) -> (Option<f64>, Option<f64>) {
        if self.negated {
            (max.map(|v| -v), min.map(|v| -v))
        } else {
            (min, max)
        }
    }

    /// Step size for +/- steppers: sensible granularity vs the rolled value.
    /// Small decimal properties (APS, reload time) step finer, or a 1.40
    /// APS weapon would jump in half-second leaps.
    pub fn step(&self) -> f64 {
        match self.prop.and_then(PropKey::fine_step) {
            Some(s) => s,
            None => Self::step_for(self.value),
        }
    }

    /// Granularity for a rolled value — single source of truth, shared
    /// with the loose seed.
    pub fn step_for(value: Option<f64>) -> f64 {
        match value {
            Some(v) if v.abs() >= 100.0 => 10.0,
            Some(v) if v.abs() >= 10.0 => 1.0,
            Some(_) => 0.5,
            None => 1.0,
        }
    }

    /// Short label for a bound: "any" when unset.
    pub fn fmt_bound(b: Option<f64>) -> String {
        match b {
            Some(v) => {
                if v.fract() == 0.0 {
                    format!("{}", v as i64)
                } else {
                    // Up to two decimals (1.25 APS), trailing zeros trimmed.
                    format!("{v:.2}").trim_end_matches('0').to_string()
                }
            }
            None => "any".to_string(),
        }
    }
}

/// Default checkbox state for a row — Continuation Spec Amendment
/// (2026-11-15), EE2 panel semantics: explicit mods default OFF, and every
/// other currently-rendered class (implicits, uniques) starts dark with
/// them. The amendment's ON-list — defence intrinsics (armour/evasion/ES),
/// weapon-DPS rows, ele-res/life pseudo aggregates — names row classes this
/// panel does not render yet; when those land,
/// their seats flip ON HERE. Net effect: the initial keybind-triggered
/// search prices the BASE ITEM only.
fn default_enabled(_kind: &ModKind) -> bool {
    false
}

/// A mapped, roll-bearing row's min filter seeds
/// 10% below the actual roll, floordown to stepper granularity — loose
/// comps on tick, tighten deliberately; the mod text still shows the true
/// roll, so the UI never lies. Max stays deliberate-set-only (cliff
/// design rule intact). Normal-rarity items ("exceptional" crafting bases)
/// stay presence-only: the base is the value — Design choice
/// 2026-11-15, EE2's percent=100-for-whites expressed as our
/// omit-when-empty wire convention.
fn loose_min_seed(rarity: &str, m: &crate::item_parse::ParsedMod, mapped: bool) -> Option<f64> {
    if !mapped || m.kind.never_a_filter() {
        return None;
    }
    if rarity.eq_ignore_ascii_case("normal") {
        return None;
    }
    loose_seed_value(rarity, m.value?)
}

// ------------------------------------------------------- property rows --

/// Which item property a row filters on. Each maps to a trade2
/// equipment_filters key — probe-verified 2026-11-16 against
/// /api/trade2/data/filters. The
/// stats catalog has NO entries for these; they are not stats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropKey {
    Dps,
    Pdps,
    Edps,
    Aps,
    Crit,
    ReloadTime,
    Armour,
    Evasion,
    EnergyShield,
    /// "Runic Ward: 31" (Runeforged bases). Shown, default OFF (design rule:
    /// Block/Runic Ward OFF). Probe-verified key "ward" (trade2-filters.json).
    Ward,
    /// "Block chance: 25%" (shields, bucklers). Shown, default OFF. Probe-verified key "block" (trade2-filters.json).
    Block,
    /// Sceptres (Design choice 2026-11-18): a sceptre's Spirit is what
    /// buyers pay for. No mix of mods priced one sanely without it (live
    /// tests on a 201-Spirit sceptre).
    Spirit,
    /// Waystones (2026-11-18): the top lines, filtered in map_filters.
    MapIir,
    MapPackSize,
    MapDropChance,
    MapRareMonsters,
    MapEffectiveness,
    MapRevives,
    Sockets,
    /// Skill gems (Design choices 2026-11-16): total level (corruption's
    /// +1 included — the copy's "Level: 14 (augmented)"), quality, and
    /// support-socket count ("Sockets: G G G"). Exact minimums.
    /// Quality is also a row on white gear above 20% (see property_rows).
    GemLevel,
    Quality,
    GemSockets,
}

impl PropKey {
    /// The trade2 equipment_filters key.
    pub fn filter_id(self) -> &'static str {
        match self {
            PropKey::Dps => "dps",
            PropKey::Pdps => "pdps",
            PropKey::Edps => "edps",
            PropKey::Aps => "aps",
            PropKey::Crit => "crit",
            PropKey::ReloadTime => "reload_time",
            PropKey::Armour => "ar",
            PropKey::Evasion => "ev",
            PropKey::EnergyShield => "es",
            PropKey::Ward => "ward",
            PropKey::Block => "block",
            // Probe-verified key (trade2-filters.json); a live search with
            // it returned sceptres filtered by Spirit (2026-11-18).
            PropKey::Spirit => "spirit",
            PropKey::MapIir => "map_iir",
            PropKey::MapPackSize => "map_packsize",
            PropKey::MapDropChance => "map_bonus",
            PropKey::MapRareMonsters => "map_rare_monsters",
            // GGG labels map_magic_monsters "Monster Effectiveness".
            PropKey::MapEffectiveness => "map_magic_monsters",
            PropKey::MapRevives => "map_revives",
            // "Total Augment Sockets": empty AND filled sockets — what
            // "Sockets: S S S S" means. Live probe 2026-11-16: rune_sockets
            // ("Augmentable", which EE2 sent) missed a 4-socket coat that
            // this key found.
            PropKey::Sockets => "total_augment_sockets",
            PropKey::GemLevel => "gem_level",
            PropKey::Quality => "quality",
            PropKey::GemSockets => "gem_sockets",
        }
    }

    /// Reload time is the one property where smaller is better: its loose
    /// seed is a MAX 10% above the roll instead of a min 10% below.
    pub fn lower_is_better(self) -> bool {
        matches!(self, PropKey::ReloadTime)
    }

    fn fine_step(self) -> Option<f64> {
        match self {
            PropKey::Aps | PropKey::ReloadTime => Some(0.05),
            PropKey::Sockets | PropKey::GemLevel | PropKey::Quality | PropKey::GemSockets => Some(1.0),
            PropKey::MapIir | PropKey::MapPackSize | PropKey::MapDropChance | PropKey::MapRareMonsters
            | PropKey::MapEffectiveness | PropKey::MapRevives => Some(1.0),
            _ => None,
        }
    }
}

/// EE2's isPdpsImportant matrix, lifted verbatim. EE2 spells categories in
/// camelCase; the game prints plural item classes — see ee2_category.
pub const PDPS_IMPORTANT: &[&str] = &[
    "OneHandedAxe",
    "TwoHandedAxe",
    "OneHandedSword",
    "TwoHandedSword",
    "OneHandedMace",
    "TwoHandedMace",
    "Bow",
    "Warstaff",
    "Crossbow",
    "Spear",
    "Flail",
];

/// Our additions to the PDPS-important list — classes EE2's matrix
/// leaves out but we treat as physical weapons (Talisman 2026-11-16;
/// Dagger and Trap 2026-12-11, 1.0 launch day). Kept apart so
/// PDPS_IMPORTANT stays a verbatim copy of the EE2 source.
pub const PDPS_IMPORTANT_EXTRA: &[&str] = &["Talisman", "Dagger", "Trap"];

/// Translate the game's "Item Class:" text into EE2's category name.
/// Note the one non-obvious seat: EE2's "Warstaff" is the Quarterstaff
/// (the trade site's own category id is weapon.warstaff, text
/// "Quarterstaff" — probe 2026-11-16). Classes EE2 has no weapon category
/// for return None. Like category_option, the axe/mace spellings are
/// best-effort until a real paste confirms them; PoE2 1.0 may rename.
pub fn ee2_category(item_class: &str) -> Option<&'static str> {
    match item_class {
        "One Hand Axes" => Some("OneHandedAxe"),
        "Two Hand Axes" => Some("TwoHandedAxe"),
        "One Hand Swords" => Some("OneHandedSword"),
        "Two Hand Swords" => Some("TwoHandedSword"),
        "One Hand Maces" => Some("OneHandedMace"),
        "Two Hand Maces" => Some("TwoHandedMace"),
        "Bows" => Some("Bow"),
        "Quarterstaves" => Some("Warstaff"),
        "Crossbows" => Some("Crossbow"),
        "Spears" => Some("Spear"),
        "Flails" => Some("Flail"),
        "Wands" => Some("Wand"),
        "Sceptres" => Some("Sceptre"),
        "Staves" => Some("Staff"),
        "Talismans" => Some("Talisman"),
        "Daggers" => Some("Dagger"),
        "Traps" => Some("Trap"),
        _ => None,
    }
}

/// Is physical DPS what the market prices this weapon class on?
pub fn is_pdps_important(item_class: &str) -> bool {
    ee2_category(item_class)
        .is_some_and(|c| PDPS_IMPORTANT.contains(&c) || PDPS_IMPORTANT_EXTRA.contains(&c))
}

/// Elemental damage property spellings (one line per element, or a
/// combined "Elemental Damage:" line).
const ELE_DAMAGE_KEYS: &[&str] =
    &["Elemental Damage", "Fire Damage", "Cold Damage", "Lightning Damage"];

/// Sum of local "N% increased Physical Damage" lines (affixes + runes).
/// On a weapon these are local, and they share a pool with quality.
fn local_phys_increase(item: &ParsedItem) -> f64 {
    item.mods
        .iter()
        .filter(|m| m.text.ends_with("% increased Physical Damage"))
        .filter_map(|m| m.value)
        .sum()
}

fn round_to(v: f64, places: i32) -> f64 {
    let f = 10f64.powi(places);
    (v * f).round() / f
}

/// Weapon DPS as the market compares it: physical damage re-computed as
/// if the weapon had 20% quality (or kept, if it already has more).
/// Weapon quality is "increased physical damage" added to the same pool
/// as the local increases, so:
///   phys_q20 = phys_now × (100 + incr + 20) / (100 + incr + quality)
/// Elemental damage is untouched by quality. Chaos damage is deliberately
/// left out of the total: if the site's DPS counts chaos, leaving it out
/// only makes our seed looser — the safe direction.
/// Returns (total, physical, elemental), rounded to one decimal.
pub fn weapon_dps_q20(item: &ParsedItem) -> Option<(f64, f64, f64)> {
    let aps = item.property("Attacks per Second").and_then(property_number)?;
    let phys = item.property("Physical Damage").and_then(damage_average);
    let ele: Option<f64> = ELE_DAMAGE_KEYS
        .iter()
        .filter_map(|k| item.property(k).and_then(damage_average))
        .reduce(|a, b| a + b);
    if phys.is_none() && ele.is_none() {
        return None;
    }
    let quality = item.property("Quality").and_then(property_number).unwrap_or(0.0);
    let incr = local_phys_increase(item);
    let factor = (100.0 + incr + quality.max(20.0)) / (100.0 + incr + quality);
    let pdps = phys.unwrap_or(0.0) * aps * factor;
    let edps = ele.unwrap_or(0.0) * aps;
    Some((round_to(pdps + edps, 1), round_to(pdps, 1), round_to(edps, 1)))
}

/// Loose seed for a property row: the ratified flat 10% off the roll,
/// floored (or, for reload time, ceilinged) to stepper granularity.
/// Returns (min, max). Normal-rarity bases stay presence-only, same
/// Design choice as mod rows: the base IS the value.
fn prop_seed(rarity: &str, key: PropKey, v: f64) -> (Option<f64>, Option<f64>) {
    // Gem rows seed at the exact value: level 20 vs 21, 20% vs 23% quality
    // and 4 vs 5 sockets are price cliffs, never loosened.
    if matches!(key, PropKey::GemLevel | PropKey::Quality | PropKey::GemSockets) {
        return (Some(v), None);
    }
    if rarity.eq_ignore_ascii_case("normal") {
        return (None, None);
    }
    let step = key.fine_step().unwrap_or_else(|| ModRow::step_for(Some(v)));
    // The tiny epsilon keeps float noise (24.9999…) from costing a step.
    if key.lower_is_better() {
        (None, Some(round_to((v * 1.1 / step - 1e-9).ceil() * step, 2)))
    } else {
        (Some(round_to((v * 0.9 / step + 1e-9).floor() * step, 2)), None)
    }
}

fn prop_row(rarity: &str, key: PropKey, text: String, v: f64, enabled: bool, hidden: bool) -> ModRow {
    let (min_filter, max_filter) = prop_seed(rarity, key, v);
    ModRow {
        text,
        stat_id: None,
        kind: ModKind::Other,
        value: Some(v),
        min: None,
        max: None,
        enabled,
        min_filter,
        max_filter,
        prop: Some(key),
        hidden,
        negated: false,
    }
}

/// Property rows for an item, shown above its mods. Ratified defaults
/// (2026-11-15 amendment):
///   * Total / Elemental / Physical DPS (at q20): ON, PDPS-important
///     weapon classes only; not shown for any other class.
///   * Physical DPS additionally disabled + hidden when pdps/dps < 0.67.
///   * Attacks per Second, Critical Hit Chance, Reload Time: always OFF.
///   * Armour / Evasion / Energy Shield: ON.
/// Weapon rows require an "Attacks per Second" line, so a skill gem's
/// "Critical Hit Chance:" never grows a filter row.
fn property_rows(item: &ParsedItem) -> Vec<ModRow> {
    let rarity = item.rarity.as_str();
    let mut rows = Vec::new();
    let aps = item.property("Attacks per Second").and_then(property_number);

    if aps.is_some() && is_pdps_important(&item.item_class) {
        if let Some((dps, pdps, edps)) = weapon_dps_q20(item) {
            let fmt = |v: f64| ModRow::fmt_bound(Some(v));
            if dps > 0.0 {
                rows.push(prop_row(rarity, PropKey::Dps, format!("Total DPS (q20): {}", fmt(dps)), dps, true, false));
            }
            if pdps > 0.0 {
                let hide = pdps / dps < 0.67;
                rows.push(prop_row(rarity, PropKey::Pdps, format!("Physical DPS (q20): {}", fmt(pdps)), pdps, !hide, hide));
            }
            if edps > 0.0 {
                rows.push(prop_row(rarity, PropKey::Edps, format!("Elemental DPS: {}", fmt(edps)), edps, true, false));
            }
        }
    }

    if let Some(v) = aps {
        rows.push(prop_row(rarity, PropKey::Aps, format!("Attacks per Second: {v:.2}"), v, false, false));
        if let Some(v) = item.property("Critical Hit Chance").and_then(property_number) {
            rows.push(prop_row(rarity, PropKey::Crit, format!("Critical Hit Chance: {v:.2}%"), v, false, false));
        }
        if let Some(v) = item.property("Reload Time").and_then(property_number) {
            rows.push(prop_row(rarity, PropKey::ReloadTime, format!("Reload Time: {v:.2}"), v, false, false));
        }
    }

    for (prop_key, key, label) in [
        ("Armour", PropKey::Armour, "Armour"),
        ("Evasion Rating", PropKey::Evasion, "Evasion Rating"),
        ("Evasion", PropKey::Evasion, "Evasion Rating"),
        ("Energy Shield", PropKey::EnergyShield, "Energy Shield"),
    ] {
        if rows.iter().any(|r| r.prop == Some(key)) {
            continue; // "Evasion Rating" and legacy "Evasion" never both
        }
        if let Some(v) = item.property(prop_key).and_then(property_number) {
            rows.push(prop_row(rarity, key, format!("{label}: {}", ModRow::fmt_bound(Some(v))), v, true, false));
        }
    }
    // Runic Ward: a row the user can tick, OFF by default.
    if let Some(v) = item.property("Runic Ward").and_then(property_number) {
        rows.push(prop_row(rarity, PropKey::Ward, format!("Runic Ward: {}", ModRow::fmt_bound(Some(v))), v, false, false));
    }
    // Block chance: likewise a row, OFF by default.
    if let Some(v) = item.property("Block chance").and_then(property_number) {
        rows.push(prop_row(rarity, PropKey::Block, format!("Block chance: {}%", ModRow::fmt_bound(Some(v))), v, false, false));
    }

    // Waystones (2026-11-18): the top lines are the waystone's own numbers
    // and GGG filters each one (map_filters). Tier rides in the exact base
    // ("Waystone (Tier 15)"). ON: Item Rarity, Pack Size, Waystone Drop
    // Chance, the "juice" buyers shop for. OFF: Monster Rarity, Monster
    // Effectiveness and Revives, which cut both ways (harder vs richer).
    if item.item_class == "Waystones" {
        for (prop_key, key, on) in [
            ("Item Rarity", PropKey::MapIir, true),
            ("Pack Size", PropKey::MapPackSize, true),
            ("Waystone Drop Chance", PropKey::MapDropChance, true),
            ("Monster Rarity", PropKey::MapRareMonsters, false),
            ("Monster Effectiveness", PropKey::MapEffectiveness, false),
            ("Revives Available", PropKey::MapRevives, false),
        ] {
            if let Some(raw) = item.property(prop_key) {
                if let Some(v) = property_number(raw) {
                    let shown = raw.replace(" (augmented)", "");
                    rows.push(prop_row(rarity, key, format!("{prop_key}: {shown}"), v, on, false));
                }
            }
        }
    }

    // Spirit (sceptres): ON, seeded like the defence rows. It is not a
    // "body" row, so a corruption-socket sceptre keeps it ticked, the way
    // weapons keep their DPS rows.
    if let Some(v) = item.property("Spirit").and_then(property_number) {
        rows.push(prop_row(rarity, PropKey::Spirit, format!("Spirit: {}", ModRow::fmt_bound(Some(v))), v, true, false));
    }

    // White bases above 20% quality (2026-12-16): the extra
    // quality is what makes an Exceptional base worth buying, so it's ON at
    // the exact number. At 20% or below anyone can add it: no row.
    if rarity.eq_ignore_ascii_case("normal") {
        if let Some(q) = item.property("Quality").and_then(property_number).filter(|q| *q > 20.0) {
            rows.push(prop_row(rarity, PropKey::Quality, format!("Quality: {q}%"), q, true, false));
        }
    }

    // Sockets (Design choices 2026-11-16): weighted by class — see
    // socket_tiers. Above "normal" the row is ON; at or below it, OFF.
    // Unknown classes: ON when corrupted. Min = the exact count (whole
    // numbers; no loose seed; whites keep it too). No upper limit is
    // assumed anywhere: a twice-corrupted Exceptional with 5 sockets is
    // possible in theory and must just work.
    let sockets = item.property("Sockets").map(rune_socket_count).unwrap_or(0);
    if sockets > 0 {
        let n = sockets as f64;
        let on = match socket_tiers(&item.item_class) {
            Some(t) => sockets > t.normal,
            None => item.corrupted,
        };
        let mut row = prop_row(rarity, PropKey::Sockets, format!("Sockets: {sockets}"), n, on, false);
        row.min_filter = Some(n);
        row.max_filter = None;
        rows.push(row);
    }
    rows
}

/// Elemental resistance mod wordings and how many elements each one
/// counts toward the trade site's "+#% total Elemental Resistance"
/// pseudo stat. Exact endings only, so "Maximum Fire Resistance" and
/// conditional versions ("… per Power Charge", "… while on Low Life")
/// never count. Chaos is not elemental: "Fire and Chaos" counts once.
/// Wordings taken from the cached stats catalog (2026-11-16).
const ELE_RES_WORDINGS: &[(&str, f64)] = &[
    ("% to Fire Resistance", 1.0),
    ("% to Cold Resistance", 1.0),
    ("% to Lightning Resistance", 1.0),
    ("% to all Elemental Resistances", 3.0),
    ("% to Fire and Cold Resistances", 2.0),
    ("% to Fire and Lightning Resistances", 2.0),
    ("% to Cold and Lightning Resistances", 2.0),
    ("% to Fire and Chaos Resistances", 1.0),
    ("% to Cold and Chaos Resistances", 1.0),
    ("% to Lightning and Chaos Resistances", 1.0),
];

/// Total elemental resistance across every mod on the item (implicits,
/// runes and corruption add-ons included — the trade site's pseudo total
/// counts the whole item). None when the item has none.
pub fn ele_res_total(item: &ParsedItem) -> Option<f64> {
    let mut total = 0.0;
    let mut found = false;
    for m in &item.mods {
        let Some(v) = m.value else { continue };
        if let Some((_, n)) = ELE_RES_WORDINGS.iter().find(|(w, _)| m.text.ends_with(w)) {
            total += v * n;
            found = true;
        }
    }
    found.then_some(total)
}

/// Item types where total life starts ticked (2026-11-18,
/// value-mod list): armour pieces, shields, bucklers, belts, rings and
/// amulets. Weapons are left out: life is not what a weapon is bought for.
/// Shields come in three classes since GGG split them (Crest Shields:
/// real paste 2026-12-29, test-items/shield-crest-rare.txt; Tower Shields
/// and Targes are spelled after GGG's trade categories, unconfirmed until
/// a paste lands). The old "Shields" stays for older copies.
const LIFE_CLASSES: &[&str] = &[
    "Body Armours", "Helmets", "Gloves", "Boots", "Shields", "Bucklers",
    "Crest Shields", "Tower Shields", "Targes",
    "Belts", "Rings", "Amulets",
];

/// Strength wordings and how GGG's "+# total maximum Life" counts them:
/// 2 life per point. Live probe 2026-11-18 (rare rings whose total life
/// was exactly 100): "+62 to maximum Life, +19 to Strength" and "+40 to
/// maximum Life, +30 to Strength" both counted as 100. The Strength
/// hybrids are assumed to count the same (not probed). "+ to all
/// Attributes" is deliberately NOT counted (2026-11-18): it is
/// rare (Stellar Amulet +5-7, an amulet tier up to +24, uniques), and
/// leaving it out only makes the search a little looser, within the 10%
/// the seed already loosens by.
const STRENGTH_WORDINGS: &[&str] = &[
    " to Strength",
    " to Strength and Dexterity",
    " to Strength and Intelligence",
];

/// Total life the way the trade site counts it: every flat "+# to maximum
/// Life" plus 2 per point of Strength, across all mods (implicits and
/// runes included). None unless the item has at least one real life mod:
/// a Strength-only ring is not turned into a life search.
pub fn life_total(item: &ParsedItem) -> Option<f64> {
    let mut flat = 0.0;
    let mut strength = 0.0;
    for m in &item.mods {
        let Some(v) = m.value else { continue };
        if !m.text.starts_with('+') {
            continue;
        }
        if m.text.ends_with(" to maximum Life") {
            flat += v;
        } else if STRENGTH_WORDINGS.iter().any(|w| m.text.ends_with(w)) {
            strength += v;
        }
    }
    (flat > 0.0).then_some(flat + 2.0 * strength)
}

// ------------------------------------------------------ value-mod list --
//
// Design choice 2026-11-18 ("help the user get a better price faster"):
// a short, chosen list of the mods that carry a type's price.
// If a rare or magic item HAS one, it starts ticked at its usual loose
// seed (10% under). Chosen by WHAT the mod is, never by its tier (the
// 2026-11-16 rule "tier is not value" stands). Explicit mods only:
// ring/amulet implicits stay OFF (2026-11-16). Uniques keep their
// name search untouched. Life is the total-life row (LIFE_CLASSES), not
// here. Ids are the trade site's explicit stat ids (cached catalog,
// 2026-11-18); every crafted/desecrated/fractured source maps to them.

const ATTACK_SPEED: &str = "explicit.stat_681332047"; // #% increased Attack Speed (global)
const MOVEMENT_SPEED: &str = "explicit.stat_2250533757";
const SPELL_DAMAGE: &str = "explicit.stat_2974417149";
const CAST_SPEED: &str = "explicit.stat_2891184298";
// "+# to Spirit" exists under two ids in the catalog; either counts.
const SPIRIT: &[&str] = &["explicit.stat_2704225257", "explicit.stat_3981240776"];

/// "+# to Level of all … Skills", by kind (the per-skill unique versions,
/// "+# to Level of all Barrage Skills", are left out on purpose).
const LEVELS_ALL: &str = "explicit.stat_4283407333";
const LEVELS_SPELL: &[&str] = &[
    "explicit.stat_124131830",  // Spell
    "explicit.stat_591105508",  // Fire Spell
    "explicit.stat_2254480358", // Cold Spell
    "explicit.stat_1545858329", // Lightning Spell
    "explicit.stat_4226189338", // Chaos Spell
    "explicit.stat_1600707273", // Physical Spell
];
const LEVELS_ELEMENT: &[&str] = &[
    "explicit.stat_599749213",  // Fire
    "explicit.stat_1078455967", // Cold
    "explicit.stat_1147690586", // Lightning
    "explicit.stat_67169579",   // Chaos
    "explicit.stat_2901213448", // Elemental
];
const LEVELS_MELEE: &str = "explicit.stat_9187492";
const LEVELS_PROJECTILE: &str = "explicit.stat_1202301673";
const LEVELS_ATTACK: &str = "explicit.stat_3035140377";
const LEVELS_MINION: &str = "explicit.stat_2162097452";
const LEVELS_CURSE: &str = "explicit.stat_805298720";
const LEVELS_MARK: &str = "explicit.stat_1992191903";

/// Martial weapon classes (paste-verified ones plus the dormant placeholder
/// arms, so they work the day GGG ships them).
const MARTIAL_CLASSES: &[&str] = &[
    "Bows", "Crossbows", "Quarterstaves", "One Hand Maces", "Two Hand Maces",
    "Spears", "Talismans", "Flails", "One Hand Axes", "Two Hand Axes",
    "One Hand Swords", "Two Hand Swords", "Daggers",
];

/// Is this stat id a value mod for this item class?
pub fn is_value_mod(item_class: &str, id: &str) -> bool {
    let spell_levels = || id == LEVELS_ALL || LEVELS_SPELL.contains(&id) || LEVELS_ELEMENT.contains(&id);
    let martial_levels = || {
        id == LEVELS_ALL || id == LEVELS_MELEE || id == LEVELS_PROJECTILE || id == LEVELS_ATTACK
            || LEVELS_ELEMENT.contains(&id)
    };
    match item_class {
        "Body Armours" => SPIRIT.contains(&id),
        "Gloves" | "Rings" => id == ATTACK_SPEED,
        "Boots" => id == MOVEMENT_SPEED,
        "Amulets" => {
            SPIRIT.contains(&id) || spell_levels() || martial_levels()
                || id == LEVELS_MINION || id == LEVELS_CURSE || id == LEVELS_MARK
        }
        "Quivers" => id == LEVELS_PROJECTILE || id == LEVELS_ATTACK || id == ATTACK_SPEED,
        "Wands" | "Staves" => spell_levels() || id == SPELL_DAMAGE || id == CAST_SPEED,
        "Foci" => spell_levels() || id == CAST_SPEED,
        "Sceptres" => id == LEVELS_MINION,
        c if MARTIAL_CLASSES.contains(&c) => martial_levels(),
        _ => false,
    }
}

/// Tick the value mods a rare or magic item carries (see is_value_mod).
fn tick_value_mods(item: &ParsedItem, rows: &mut [ModRow]) {
    let rarity = item.rarity.to_ascii_lowercase();
    if rarity != "rare" && rarity != "magic" {
        return;
    }
    // A "reduced" twin (e.g. reduced movement speed) is never a value mod.
    for r in rows.iter_mut().filter(|r| r.prop.is_none() && !r.negated) {
        if r.stat_id.as_deref().is_some_and(|id| is_value_mod(&item.item_class, id)) {
            r.enabled = true;
        }
    }
}

/// Summary ("pseudo") rows. Ratified defaults (2026-11-15 amendment):
/// total elemental resistance ON. It is a real trade stat
/// (pseudo.pseudo_total_elemental_resistance), so it rides in the stats
/// array like any mod row; the individual resistance mods stay OFF.
/// Life total (also ratified ON) is not built yet.
fn pseudo_rows(item: &ParsedItem) -> Vec<ModRow> {
    let mut rows = Vec::new();
    // Charms (2026-11-18, "just search the name, let the user pick
    // the mods"): a charm's resistance line belongs to its base and the
    // trade site does not index it as a stat, so a total-resistance row
    // could never match (live pass: a unique charm fell two ladder rungs,
    // two wasted searches). No pseudo row for charms.
    if item.item_class == "Charms" {
        return rows;
    }
    // Total life (ratified ON 2026-11-15; built 2026-11-18): flat life +
    // 2 x Strength, matching pseudo.pseudo_total_life. The individual life
    // mods stay OFF, like the individual resistances.
    if LIFE_CLASSES.contains(&item.item_class.as_str()) {
        if let Some(total) = life_total(item) {
            let shown = ModRow::fmt_bound(Some(total));
            rows.push(ModRow {
                text: format!("+{shown} total maximum Life"),
                stat_id: Some("pseudo.pseudo_total_life".into()),
                kind: ModKind::Other,
                value: Some(total),
                min: None,
                max: None,
                enabled: true,
                min_filter: loose_seed_value(&item.rarity, total),
                max_filter: None,
                prop: None,
                hidden: false,
                negated: false,
            });
        }
    }
    if let Some(total) = ele_res_total(item).filter(|t| *t > 0.0) {
        rows.push(ModRow {
            text: format!("+{}% total Elemental Resistance", ModRow::fmt_bound(Some(total))),
            stat_id: Some("pseudo.pseudo_total_elemental_resistance".into()),
            kind: ModKind::Other,
            value: Some(total),
            min: None,
            max: None,
            enabled: true,
            min_filter: loose_seed_value(&item.rarity, total),
            max_filter: None,
            prop: None,
            hidden: false,
            negated: false,
        });
    }
    rows
}

/// Two mods feeding the same trade stat (a flat-life prefix plus the life
/// half of a hybrid prefix: "+176 to maximum Life" and "+39 to maximum
/// Life") become ONE row whose value is their sum. The trade site does
/// exactly this: it shows one combined line per stat and filters on the
/// total — live probe 2026-11-16: a "+226 Life" coat built from 175-189 and
/// 42-49 rolls passed a "life >= 200" search no single line could.
/// Design choice: add them first, THEN take the loose 10% off.
/// Rows without a roll, or never-a-filter rows, are left alone.
fn merge_same_stat(rarity: &str, rows: Vec<ModRow>) -> Vec<ModRow> {
    // Flipped ("reduced") rows never sum with plain ones.
    let mergeable = |r: &ModRow| r.stat_id.is_some() && r.value.is_some() && !r.kind.never_a_filter() && !r.negated;
    let mut out: Vec<ModRow> = Vec::with_capacity(rows.len());
    let mut parts: Vec<Vec<f64>> = Vec::with_capacity(rows.len());
    for r in rows {
        let hit = mergeable(&r)
            .then(|| out.iter().position(|e| mergeable(e) && e.stat_id == r.stat_id))
            .flatten();
        match hit {
            Some(i) => {
                let e = &mut out[i];
                e.value = Some(e.value.unwrap_or(0.0) + r.value.unwrap_or(0.0));
                e.min = e.min.zip(r.min).map(|(a, b)| a + b);
                e.max = e.max.zip(r.max).map(|(a, b)| a + b);
                parts[i].push(r.value.unwrap_or(0.0));
            }
            None => {
                parts.push(r.value.into_iter().collect());
                out.push(r);
            }
        }
    }
    for (r, p) in out.iter_mut().zip(parts) {
        if p.len() > 1 {
            let total = r.value.unwrap_or(0.0);
            r.text = combined_text(&r.text, total, r.min.zip(r.max), &p);
            r.min_filter = loose_seed_value(rarity, total);
        }
    }
    out
}

/// Rewrite the first number (and its "(min-max)" range) of a mod line with
/// the combined value, and say which rolls were added:
/// "+176(175-189) to maximum Life" -> "+215(208-230) to maximum Life (176 + 39)".
fn combined_text(text: &str, total: f64, range: Option<(f64, f64)>, parts: &[f64]) -> String {
    let fmt = |v: f64| ModRow::fmt_bound(Some(v));
    let bytes: Vec<char> = text.chars().collect();
    let Some(start) = bytes.iter().position(|c| c.is_ascii_digit()) else { return text.to_string() };
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == '.') {
        end += 1;
    }
    // Swallow an immediately following "(a-b)" range.
    if bytes.get(end) == Some(&'(') {
        if let Some(close) = bytes[end..].iter().position(|c| *c == ')') {
            end += close + 1;
        }
    }
    let head: String = bytes[..start].iter().collect();
    let tail: String = bytes[end..].iter().collect();
    let range = range.map(|(a, b)| format!("({}-{})", fmt(a), fmt(b))).unwrap_or_default();
    let sum: Vec<String> = parts.iter().map(|v| fmt(*v)).collect();
    format!("{head}{}{range}{tail} ({})", fmt(total), sum.join(" + "))
}

/// The loose 10% seed for a bare value (same rule as loose_min_seed).
fn loose_seed_value(rarity: &str, v: f64) -> Option<f64> {
    if rarity.eq_ignore_ascii_case("normal") {
        return None;
    }
    let step = ModRow::step_for(Some(v));
    Some((v * 0.9 / step).floor() * step)
}

/// How a class's socket count is weighted (Design choices 2026-11-16).
/// Three levels:
///   * count <= `normal`              → ignored (row OFF);
///   * normal < count <= `uncorrupted_max` → a premium: row ON, the other
///     rows untouched ("a two-socket glove with decent rolls is as good as
///     a very well rolled one-socket version");
///   * count > `uncorrupted_max`      → only corruption gets there: the
///     sockets carry the search (see sockets_carry_search).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocketTiers {
    pub normal: usize,
    pub uncorrupted_max: usize,
}

/// Per-class socket tiers. `uncorrupted_max` is market evidence — live
/// counts of UNCORRUPTED rares, 2026-11-16: no listing
/// anywhere exceeded it. `normal` comes from playing the game: body
/// armours roll 2 (Exceptional bases 3); the small slots roll 1, and 2
/// stays a premium even late in a league when 2-socket supply grows.
/// Two-handers (2026-11-16): uncorrupted rares reach 3 and never
/// 4 (quarterstaves, bows, crossbows, talismans, two-hand maces — all
/// paste-verified spellings), so 2 normal / 3 premium / 4+ corruption.
/// Their DPS rows stay ON when sockets carry the search (only defences
/// and resistance step aside). Classes not listed — Staves, foci and
/// bucklers (game spellings unconfirmed), rings and amulets (sockets come
/// with the base) — keep the old rule.
pub fn socket_tiers(item_class: &str) -> Option<SocketTiers> {
    let t = |normal, uncorrupted_max| Some(SocketTiers { normal, uncorrupted_max });
    match item_class {
        "Body Armours" => t(2, 3),
        "Helmets" | "Gloves" | "Boots" => t(1, 2),
        "Wands" | "Sceptres" | "Spears" | "Shields" | "One Hand Maces" => t(1, 2),
        // The three shield classes since GGG's split: the old shield counts.
        "Crest Shields" | "Tower Shields" | "Targes" => t(1, 2),
        "Quarterstaves" | "Bows" | "Crossbows" | "Talismans" | "Two Hand Maces" => t(2, 3),
        // Jewellery: the one socket comes with the base (Grasping Ring,
        // Corona Amulet) and corruption never adds another (probe: 0
        // listed with 2+). "For the rings it's the implicits that are
        // important" (2026-11-16) — sockets are never a filter.
        "Rings" | "Amulets" => t(1, 1),
        _ => None,
    }
}

/// True when the item has more sockets than any uncorrupted item of its
/// class (known tiers only) — only corruption gets there. Design choice
/// 2026-11-16, from a real purchase: a twice-corrupted 4-socket coat
/// bought at 100 ex, next listed 300 ex — for such items the sockets ARE
/// the price.
pub fn has_extra_sockets(item: &ParsedItem) -> bool {
    let sockets = item.property("Sockets").map(rune_socket_count).unwrap_or(0);
    socket_tiers(&item.item_class).is_some_and(|t| sockets > t.uncorrupted_max)
}

/// When sockets carry the price, the other default-ON rows that describe
/// the item's body (armour/evasion/ES, total elemental resistance) start
/// OFF, so the comparison is "same sockets, any body armour". Live probe:
/// sockets-only listed 54 / 109 / 163 / 381 ex (the real market); with
/// evasion + resistance also ticked the floor jumped to ~544 ex.
fn sockets_carry_search(item: &ParsedItem, rows: &mut [ModRow]) {
    if !has_extra_sockets(item) {
        return;
    }
    for r in rows.iter_mut() {
        let body_prop = matches!(r.prop, Some(PropKey::Armour | PropKey::Evasion | PropKey::EnergyShield));
        // Total life steps aside too (2026-11-18): it describes the body,
        // like total resistance.
        let ele_res = matches!(r.stat_id.as_deref(),
            Some("pseudo.pseudo_total_elemental_resistance" | "pseudo.pseudo_total_life"));
        if body_prop || ele_res {
            r.enabled = false;
        }
    }
}

/// Everything the panel needs to render one item's filter UI.
#[derive(Debug, Clone)]
pub struct ItemUi {
    pub name: String,
    pub base_type: String,
    pub rarity: String,
    pub item_class: String,
    pub rows: Vec<ModRow>,
    /// What a loot filter can ask about the item (its theme's name label).
    pub facts: crate::theme::ItemFacts,
}

/// A skill gem's effect lines, read straight from the copy's own layout
/// — self-healing: no wording list, so any effect the game prints shows,
/// including ones nobody has seen yet (2026-11-16). Layout of
/// every real gem paste: …, "Requires:" block, "Sockets:" block, ONE
/// description block, then the effect block(s), then footer blocks.
/// Effects = every block after the description, minus footer blocks
/// (game instructions and the corruption marker).
pub fn gem_effect_lines(item: &ParsedItem) -> Vec<String> {
    let starts = |sec: &Vec<String>, p: &str| sec.first().is_some_and(|l| l.starts_with(p));
    let anchor = item
        .sections
        .iter()
        .rposition(|s| starts(s, "Sockets:"))
        .or_else(|| item.sections.iter().rposition(|s| starts(s, "Requires")));
    let Some(anchor) = anchor else { return Vec::new() };
    let footer = |l: &str| {
        l.starts_with("Skills can be managed")
            || l.starts_with("Place ") // "Place into…" (supports), "Place one or more…" (meta gems)
            || l.starts_with("Right click")
            || l.starts_with("Right Click")
            || l == "Corrupted"
            || l == "Twice Corrupted"
    };
    // Meta gems split their effects under one-line headings ("Buff",
    // "Curses" — real Blasphemy paste): a lone short line with no number
    // and no full stop is a heading, not an effect.
    let heading = |s: &Vec<String>| {
        s.len() == 1
            && s[0].split_whitespace().count() <= 3
            && !s[0].chars().any(|c| c.is_ascii_digit() || c == '.' || c == '%')
    };
    item.sections
        .iter()
        .skip(anchor + 2) // skip the anchor block and the description block
        .filter(|s| !s.iter().any(|l| footer(l)) && !heading(s))
        .flatten()
        .cloned()
        .collect()
}

impl ItemUi {
    /// A skill gem (Design choices 2026-11-16; real pastes:
    /// test-items/flicker-strike-*.txt, high/lower-level-skill-gem.txt).
    /// Priced by name + Gem Level + Quality + Gem Sockets, every row ON with
    /// an exact minimum — at every level ("in the first month of the league
    /// it has value"; replaces EE2's hide-below-19). Corrupted sends no
    /// filter (Any): corruption's outcomes — level ±1, sockets ±1, quality
    /// up or down — already show in those numbers. Effect lines are shown
    /// as information only, never filters, never "unmapped" (F4).
    pub fn skill_gem(item: &ParsedItem) -> ItemUi {
        let r = item.rarity.as_str();
        let mut rows = Vec::new();
        if let Some(lv) = item.property("Level").and_then(property_number) {
            rows.push(prop_row(r, PropKey::GemLevel, format!("Gem Level: {lv}"), lv, true, false));
        }
        if let Some(q) = item.property("Quality").and_then(property_number).filter(|q| *q > 0.0) {
            rows.push(prop_row(r, PropKey::Quality, format!("Quality: {q}%"), q, true, false));
        }
        let sockets = item.property("Sockets").map(|v| v.split_whitespace().count()).unwrap_or(0);
        if sockets > 0 {
            let n = sockets as f64;
            rows.push(prop_row(r, PropKey::GemSockets, format!("Gem Sockets: {sockets}"), n, true, false));
        }
        for text in gem_effect_lines(item) {
            rows.push(ModRow {
                value: crate::item_parse::property_number(&text),
                text,
                stat_id: None,
                kind: ModKind::Info,
                min: None,
                max: None,
                enabled: false,
                min_filter: None,
                max_filter: None,
                prop: None,
                hidden: false,
                negated: false,
            });
        }
        ItemUi {
            name: item.base_type.clone(),
            base_type: item.base_type.clone(),
            rarity: item.rarity.clone(),
            item_class: item.item_class.clone(),
            rows,
            facts: crate::theme::ItemFacts::from_parsed(item),
        }
    }

    /// An item searched by its exact name only, with no filter rows
    /// (ordinary support gems).
    pub fn name_only(name: &str, rarity: &str, item_class: &str) -> ItemUi {
        ItemUi {
            name: name.to_string(),
            base_type: name.to_string(),
            rarity: rarity.to_string(),
            item_class: item_class.to_string(),
            rows: Vec::new(),
            facts: crate::theme::ItemFacts {
                class: item_class.to_string(),
                base: name.to_string(),
                rarity: rarity.to_string(),
                stack: 1,
                ..Default::default()
            },
        }
    }

    /// Parse the item + map every mod to its stat id (bounds unset by default).
    pub fn build(item: &ParsedItem, catalog: &Catalog) -> ItemUi {
        // Every gem except supports (which have their own route) gets the
        // gem setup — by rarity, not class name, so spirit gems (Blasphemy,
        // a screenshot, 2026-11-16) and any future gem class work.
        if item.rarity.eq_ignore_ascii_case("gem") && item.item_class != "Support Gems" {
            return ItemUi::skill_gem(item);
        }
        // Property rows first (DPS, defences), then summary (pseudo) rows,
        // then the mods.
        let mut rows = property_rows(item);
        rows.extend(pseudo_rows(item));
        sockets_carry_search(item, &mut rows);
        let mod_rows: Vec<ModRow> = item
            .mods
            .iter()
            .map(|m| {
                // Information lines (a base's own level-less granted skill)
                // are shown, never matched to a filter.
                let found = if m.kind == ModKind::Info { None } else { catalog.find_for_item(item, m) };
                let negated = found.is_some_and(|(_, neg)| neg);
                let stat_id = found.map(|(e, _)| e.id.clone());
                let mut seed = loose_min_seed(item.rarity.as_str(), m, stat_id.is_some());
                let mut enabled = default_enabled(&m.kind);
                // Granted skill ("Grants Skill: Level 19 Defiance Banner"):
                // ON by default — the skill is what sets these items apart
                // ("some skills are more sought after"). Its level comes
                // with the base (tracks item level), not a random roll, so
                // it is seeded 10% lower on EVERY rarity, whites included.
                // Design choice 2026-11-16.
                if is_granted_skill(stat_id.as_deref()) {
                    enabled = true;
                    seed = m.value.map(|v| (v * 0.9).floor());
                }
                ModRow {
                    text: m.text.clone(),
                    stat_id,
                    kind: m.kind.clone(),
                    value: m.value,
                    min: m.min,
                    max: m.max,
                    enabled,
                    min_filter: seed,
                    max_filter: None,
                    prop: None,
                    hidden: false,
                    negated,
                }
            })
            .collect();
        // Grouped for the panel (2026-11-18): implicits, then
        // prefixes, then suffixes, then other mods, runes/corruption and
        // gem effects. A stable sort: inside a group the item's own order
        // stays. (Prefix/suffix come from the game's advanced copy, which
        // the overlay receives; a plain copy leaves them all under "Mods".)
        let mut mod_rows = merge_same_stat(item.rarity.as_str(), mod_rows);
        mod_rows.sort_by_key(|r| kind_rank(&r.kind));
        rows.extend(mod_rows);
        tick_value_mods(item, &mut rows);
        ItemUi {
            name: item.name.clone(),
            base_type: item.base_type.clone(),
            rarity: item.rarity.clone(),
            item_class: item.item_class.clone(),
            rows,
            facts: crate::theme::ItemFacts::from_parsed(item),
        }
    }

    /// How many rows have a checked, mapped stat (usable filters).
    /// Rows with no mapped trade stat id — the degraded-mode metric.
    /// Design rule: partial pricing must be LOUD, never silent.
    /// Property rows are mapped by construction (equipment_filters key).
    pub fn unmapped(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.stat_id.is_none() && r.prop.is_none() && r.kind != ModKind::Info)
            .count()
    }

    /// Is there anything to search for? Any ticked filter, or just the
    /// base (nothing ticked = the plain base, "base type only").
    pub fn can_search(&self) -> bool {
        self.mapped_enabled() > 0 || !self.base_type.trim().is_empty()
    }

    /// Checked rows that can become a search filter: a mapped stat, or a
    /// visible property row. Runes never count.
    pub fn mapped_enabled(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.enabled && !r.kind.never_a_filter())
            .filter(|r| r.stat_id.is_some() || (r.prop.is_some() && !r.hidden))
            .count()
    }

    /// One item can carry two mods mapping to the same trade
    /// stat id (three evasion prefixes, Corsair-style). Sending the id
    /// twice is a malformed payload — keep the row with the higher min.
    /// A set min outranks presence-only (None = looser floor).
    pub(crate) fn dedupe_stats(stats: Vec<StatFilter>) -> Vec<StatFilter> {
        let mut out: Vec<StatFilter> = Vec::with_capacity(stats.len());
        for s in stats {
            match out.iter_mut().find(|e| e.id == s.id) {
                Some(existing) => {
                    let take = match (existing.min, s.min) {
                        (_, None) => false,
                        (None, Some(_)) => true,
                        (Some(a), Some(b)) => b > a,
                    };
                    if take {
                        *existing = s;
                    }
                }
                None => out.push(s),
            }
        }
        out
    }

    /// Build the user-filters stats payload from current UI state.
    pub fn user_spec_stats(&self) -> Vec<StatFilter> {
        // Property rows are excluded explicitly (same pattern as runes):
        // they ride in user_spec_props, never in the stats array.
        let rows: Vec<StatFilter> = self.rows
            .iter()
            .filter(|r| r.enabled && r.stat_id.is_some() && r.prop.is_none() && !r.kind.never_a_filter())
            .map(|r| {
                let (min, max) = r.sent_bounds(r.min_filter, r.max_filter);
                StatFilter { id: r.stat_id.clone().unwrap_or_default(), enabled: true, min, max }
            })
            .collect();
        Self::dedupe_stats(rows)
    }

    /// Build the property-filters payload (equipment_filters) from current
    /// UI state: checked, visible property rows carrying a bound.
    pub fn user_spec_props(&self) -> Vec<PropFilter> {
        self.rows
            .iter()
            .filter(|r| r.enabled && !r.hidden)
            .filter_map(|r| {
                let key = r.prop?;
                (r.min_filter.is_some() || r.max_filter.is_some()).then(|| PropFilter {
                    id: key.filter_id(),
                    min: r.min_filter,
                    max: r.max_filter,
                })
            })
            .collect()
    }
}

// ------------------------------------------------------------- relax ladder --

/// Which rung of the relaxation ladder a search originated from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelaxRung {
    /// Your filters exactly as configured in the UI.
    UserFilters,
    /// Bounds dropped; checked mods still required.
    BoundsDropped,
    /// Base type (+name for uniques) only. Last rung before honest "no results".
    BaseTypeOnly,
}

impl RelaxRung {
    pub fn label(self) -> &'static str {
        match self {
            RelaxRung::UserFilters => "your filters",
            RelaxRung::BoundsDropped => "bounds relaxed",
            RelaxRung::BaseTypeOnly => "base type only",
        }
    }

    /// The next rung down, or None when the ladder is exhausted.
    pub fn relax(self) -> Option<RelaxRung> {
        match self {
            RelaxRung::UserFilters => Some(RelaxRung::BoundsDropped),
            RelaxRung::BoundsDropped => Some(RelaxRung::BaseTypeOnly),
            RelaxRung::BaseTypeOnly => None,
        }
    }
}

/// Stats payload for a given rung (league/name/type pinned by the caller).
pub fn stats_at_rung(ui: &ItemUi, rung: RelaxRung) -> Vec<StatFilter> {
    match rung {
        RelaxRung::UserFilters => ui.user_spec_stats(),
        RelaxRung::BoundsDropped => ui
            .rows
            .iter()
            .filter(|r| r.enabled && r.stat_id.is_some() && r.prop.is_none() && !r.kind.never_a_filter())
            .map(|r| StatFilter {
                id: r.stat_id.clone().unwrap_or_default(),
                enabled: true,
                min: None,
                max: None,
            })
            .collect(),
        RelaxRung::BaseTypeOnly => vec![],
    }
}

/// Display order of mod kinds on the panel.
pub fn kind_rank(k: &ModKind) -> u8 {
    match k {
        ModKind::Implicit => 0,
        ModKind::Prefix => 1,
        ModKind::Suffix => 2,
        ModKind::Unique | ModKind::Other => 3,
        ModKind::Rune | ModKind::Corruption => 4,
        ModKind::Info => 5,
    }
}

/// A row whose trade stat is a granted skill (the catalog's skill.* list).
fn is_granted_skill(stat_id: Option<&str>) -> bool {
    stat_id.is_some_and(|s| s.starts_with("skill."))
}

/// Ring and amulet bases whose implicit is a MECHANIC, not a stat: a
/// socket that works as gloves/helmet, a granted skill, Abyssal Wasting. Comparing them with
/// "any ring" undersells them (probe 2026-11-16: rare Grasping Rings
/// start at 1 div). Rares of these bases keep their exact base type.
/// Affix-limit bases (Dusk/Gloam/Penumbra/Tenebrous/Twisted/Distorted)
/// are deliberately NOT here: Design choice 2026-11-16 — late-game,
/// let the user decide; they search their category like any rare.
/// Unset Ring (extra skill-gem slot) is NOT here either: "common, not
/// well sought out, niche" (2026-11-16) — a normal ring.
/// Breach / Refined Breach Rings are NOT here: their higher maximum
/// quality only raises the displayed mod values, which the user's seeds
/// already start from — price the outcome, not the origin (2026-11-16).
const EXACT_BASE_JEWELLERY: &[&str] = &[
    "Grasping Ring",
    "Abyssal Signet",
    "Corona Amulet",
    "Lament Amulet",
    "Portent Amulet",
    "Absent Amulet",
];

/// Weapon bases that are really a different weapon (Design choice
/// 2026-11-18). The Trarthan Cannon is a crossbow that "Cannot load or
/// fire Ammunition": a grenade launcher bought by grenade players, a
/// separate market from bolt crossbows. A rare one is priced against
/// better and worse launchers, not "any crossbow". poe2db (2026-11-18):
/// it is the only crossbow base with that line. Real copy:
/// test-items/crossbow-rare-trarthan-cannon.txt.
const EXACT_BASE_WEAPONS: &[&str] = &["Trarthan Cannon"];

// Time-Lost jewels (Design choice 2026-11-18, revised the same day): a
// rare one is priced against ALL Time-Lost jewels, any colour — "the bonus
// could benefit anyone" (life leech on a Sapphire can be huge for a Blood
// Mage). GGG's search has no "any Time-Lost" filter and takes one base name
// at a time, so they search the "jewel" category like every rare jewel.
// That still finds only Time-Lost jewels once a mod is ticked: their
// "… in Radius also grant …" mods are separate trade stats that ordinary
// jewels never roll (checked 2026-11-18 on the real copies). So there is
// deliberately NO exact-base exception here.

/// What a search is scoped to: (exact base type, category). Since 2026-11-16, rares are priced against their CATEGORY ("any
/// body armour"), not one base: a rare's value is its rolls and sockets,
/// and an exact-base search found 1 comp where the category found the
/// market (EE2 does
/// the same). Exceptions, all keep the exact base type:
///   * uniques, white and magic items — the base IS the value there;
///   * a class with no known category arm — never search blind;
///   * the last ladder rung ("base type only") — with every filter gone,
///     "any rare body armour" would be a meaningless comparison.
pub fn search_scope(ui: &ItemUi, rung: RelaxRung) -> (Option<String>, Option<String>) {
    let rare = ui.rarity.eq_ignore_ascii_case("rare")
        && !EXACT_BASE_JEWELLERY.contains(&ui.base_type.as_str())
        && !EXACT_BASE_WEAPONS.contains(&ui.base_type.as_str());
    match category_for(&ui.item_class) {
        Some(cat) if rare && rung != RelaxRung::BaseTypeOnly => (None, Some(cat)),
        _ => (Some(ui.base_type.clone()), None),
    }
}

/// Which listings an item is priced on: white items on instant buyout only
/// (`trade::INSTANT_STATUS`), everything else on both kinds.
pub fn search_status(ui: &ItemUi) -> &'static str {
    if ui.rarity.eq_ignore_ascii_case("normal") { crate::trade::INSTANT_STATUS } else { crate::trade::SEARCH_STATUS }
}

/// Property-filter payload for a given rung. A property filter IS its
/// bound (no bound = no filter), so once bounds drop, properties go too.
pub fn props_at_rung(ui: &ItemUi, rung: RelaxRung) -> Vec<PropFilter> {
    match rung {
        RelaxRung::UserFilters => ui.user_spec_props(),
        RelaxRung::BoundsDropped | RelaxRung::BaseTypeOnly => vec![],
    }
}

/// The next rung to try after a zero-result search. When only property
/// rows were checked, "bounds dropped" would send exactly the base-type
/// search — skip straight to it rather than spend a request twice.
pub fn next_rung(ui: &ItemUi, rung: RelaxRung) -> Option<RelaxRung> {
    match rung.relax()? {
        RelaxRung::BoundsDropped
            if stats_at_rung(ui, RelaxRung::BoundsDropped).is_empty() =>
        {
            Some(RelaxRung::BaseTypeOnly)
        }
        next => Some(next),
    }
}

// -------------------------------------------------------- listing processor --

/// Currency->divine conversion rates for listing normalization.
/// KEY IS LOWERCASE currency name as it appears in trade listings, e.g. "divine";
/// value = how many of that currency equal ONE divine (e.g. exalted: ~200.0).
/// "divine" maps to 1.0. Unknown currencies stay un-normalized (raw amount sorts).
#[derive(Debug, Clone, Default)]
pub struct Rates {
    pub per_divine: std::collections::HashMap<String, f64>,
}

impl Rates {
    /// Returns how many units of `currency` equal one divine, when known.
    pub fn divisor(&self, currency: &str) -> Option<f64> {
        self.per_divine.get(&currency.to_lowercase()).copied()
    }
}

/// One processed comp-shelf row.
#[derive(Debug, Clone)]
pub struct CompRow {
    pub amount: f64,
    pub currency: String,
    pub listing_type: String,
    /// Normalized value in divine, when the rate is known.
    pub divine: Option<f64>,
    /// The same value in exalted, shown when it's too small for divines.
    pub exalted: Option<f64>,
    /// When the shown listing went up (UTC seconds), for "listed 3 h ago".
    pub listed_utc: Option<i64>,
    /// How many same-seller listings this row absorbs (cheapest kept, ×N badge).
    pub seller_count: u32,
}

/// Process raw listings into the comp shelf:
///   * parse price parts; skip no-price rows
///   * divine-normalize when the rate is known (mixed denominations live-confirmed)
///   * collapse same-seller duplicates onto their cheapest listing (×N badge)
///   * sort ascending by divine when known, raw amount otherwise
///   * cap at 10 (2026-11-18, was the ratified 5-8 band). One
///     fetch brings 10 listings (GGG's most per fetch), so this costs no
///     extra request; one seller's duplicates folding together can leave
///     fewer than 10 rows.
/// Most result rows shown (one fetch's worth).
pub const MAX_ROWS: usize = 10;

pub fn process_listings(listings: &[Listing], rates: &Rates) -> Vec<CompRow> {
    let mut rows: Vec<CompRow> = Vec::new();
    // Seller names are used ONLY here, to fold one seller's listings into
    // one row, and dropped with this list: never shown, logged or saved
    // (2026-11-18: we don't care who, and no doxxing).
    let mut sellers: Vec<String> = Vec::new();
    for l in listings {
        let Some((amount, currency, listing_type)) = l.price_parts() else { continue };
        let divine = rates.divisor(&currency).map(|per| amount / per);
        let exalted = divine.zip(rates.divisor("exalted")).map(|(d, per)| d * per);
        // Same seller already on the shelf? Absorb; keep whichever is cheaper.
        if let Some(existing) = sellers.iter().position(|s| *s == l.seller()).map(|i| &mut rows[i]) {
            existing.seller_count += 1;
            if better(divine, existing.divine) {
                existing.amount = amount;
                existing.currency = currency;
                existing.listing_type = listing_type;
                existing.divine = divine;
                existing.exalted = exalted;
                existing.listed_utc = l.listed_utc();
            }
            continue;
        }
        sellers.push(l.seller());
        rows.push(CompRow {
            amount,
            currency,
            listing_type,
            divine,
            exalted,
            listed_utc: l.listed_utc(),
            seller_count: 1,
        });
    }
    rows.sort_by(|a, b| {
        a.divine
            .unwrap_or(a.amount)
            .partial_cmp(&b.divine.unwrap_or(b.amount))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows.truncate(MAX_ROWS);
    rows
}

/// A replaces B when A has a divine value and B doesn't, or both do and A is lower.
fn better(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a < b,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

/// Deep link to the trade site from a search id — the Open-on-Trade button target.
/// (The search id is gzip+base64url of the query; usable directly, no extra API call.)
pub fn trade_url(league: &str, search_id: &str) -> String {
    format!("https://www.pathofexile.com/trade2/search/{}/{}", crate::trade::url_part(league), crate::trade::url_part(search_id))
}

// ------------------------------------------------------------------- tests --

#[cfg(test)]
mod tests {
    use super::*;

    /// Found 2026-12-21: a white Heavy Belt with nothing
    /// ticked must search the plain base, as the panel promises. It was
    /// refused with "no mapped mods to search".
    #[test]
    fn nothing_ticked_searches_the_plain_base() {
        let item = crate::item_parse::parse_item_text("Item Class: Belts\nRarity: Normal\nHeavy Belt\n--------\nItem Level: 79\n").unwrap();
        let ui = ItemUi { rows: Vec::new(), ..ItemUi::name_only(&item.base_type, &item.rarity, &item.item_class) };
        assert_eq!(ui.mapped_enabled(), 0);
        assert!(ui.can_search());
        let rung = RelaxRung::BaseTypeOnly;
        let (item_type, category) = search_scope(&ui, rung);
        let q = crate::trade::build_query(&crate::trade::SearchSpec {
            status: search_status(&ui),
            league: "L".into(),
            name: None,
            item_type,
            category,
            rarity: rarity_filter(&ui.rarity),
            stats: stats_at_rung(&ui, rung),
            props: props_at_rung(&ui, rung),
        });
        assert_eq!(q["query"]["type"], "Heavy Belt");
        // White items: instant buyout only; the others keep both kinds.
        assert_eq!(q["query"]["status"]["option"], "securable");
        for r in ["Magic", "Rare", "Unique", "Gem"] {
            assert_eq!(search_status(&ItemUi::name_only("X", r, "Belts")), "available", "{r}");
        }
        assert_eq!(q["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"], "normal");
        assert!(q["query"]["stats"][0]["filters"].as_array().unwrap().is_empty());
        // No base name at all: nothing to look for.
        assert!(!ItemUi::name_only("", "Normal", "Belts").can_search());
    }

    fn row(text: &str, sid: Option<&str>, min_filter: Option<f64>) -> ModRow {
        ModRow {
            text: text.to_string(),
            stat_id: sid.map(|s| s.to_string()),
            kind: ModKind::Other,
            value: Some(92.0),
            min: Some(91.0),
            max: Some(96.0),
            enabled: true,
            min_filter,
            max_filter: None,
            prop: None,
            hidden: false,
            negated: false,
        }
    }

    fn ui_with(rows: Vec<ModRow>) -> ItemUi {
        ItemUi {
            name: "Phoenix Suit".into(),
            base_type: "Vile Robe".into(),
            rarity: "Rare".into(),
            item_class: "Body Armour".into(),
            rows,
            facts: Default::default(),
        }
    }

    #[test]
    fn category_option_map_locked_for_patch_day() {
        // Category ids probe-verified against /api/trade2/data/filters
        // (2026-11-16); armour.chest also specimen-verified (2e). Item-class
        // spellings beyond Body Armours/Quarterstaves are best-effort. Fixed
        // 2026-11-16: quarterstaff/sword ids were wrong; axes/maces added.
        // This test is the LOCK:
        // when 1.0 lands, patch the map DELIBERATELY and update this table
        // in the same commit — cargo test fails loudly if an arm disappears
        // or a category ID typo slips in. Unknown classes must stay None
        // (fallback: rarity + base type only, per design rule).
        let locked = [
            ("Body Armours", "armour.chest"),
            ("Helmets", "armour.helmet"),
            ("Gloves", "armour.gloves"),
            ("Boots", "armour.boots"),
            ("Shields", "armour.shield"),
            ("Crest Shields", "armour.crestshield"),
            ("Tower Shields", "armour.towershield"),
            ("Targes", "armour.targe"),
            ("Belts", "accessory.belt"),
            ("Amulets", "accessory.amulet"),
            ("Rings", "accessory.ring"),
            ("Bows", "weapon.bow"),
            ("Crossbows", "weapon.crossbow"),
            ("Quarterstaves", "weapon.warstaff"),
            ("Wands", "weapon.wand"),
            ("Sceptres", "weapon.sceptre"),
            ("Flails", "weapon.flail"),
            ("Spears", "weapon.spear"),
            ("One Hand Swords", "weapon.onesword"),
            ("Two Hand Swords", "weapon.twosword"),
            ("One Hand Axes", "weapon.oneaxe"),
            ("Two Hand Axes", "weapon.twoaxe"),
            ("One Hand Maces", "weapon.onemace"),
            ("Two Hand Maces", "weapon.twomace"),
            // Paste-verified 2026-12-11 (1.0 launch day).
            ("Daggers", "weapon.dagger"),
            ("Traps", "weapon.trap"),
            // Paste-verified 2026-11-16.
            ("Talismans", "weapon.talisman"),
            ("Quivers", "armour.quiver"),
            // Paste-verified 2026-11-17.
            ("Staves", "weapon.staff"),
            ("Foci", "armour.focus"),
            ("Bucklers", "armour.buckler"),
            ("Jewels", "jewel"),
            ("Life Flasks", "flask.life"),
            ("Mana Flasks", "flask.mana"),
            ("Charms", "flask.charm"),
            ("Relics", "sanctum.relic"),
        ];
        for (class, want) in locked {
            assert_eq!(category_option(class), Some(want), "arm for '{class}'");
        }
        assert_eq!(
            category_option("Not An Item Class"),
            None,
            "unknown classes must fall back to None — never garbage"
        );
        // Deliberately no arm: exact base keeps the waystone tier and the
        // tablet's kind (2026-11-18).
        assert_eq!(category_option("Waystones"), None);
        assert_eq!(category_option("Tablet"), None);
    }    #[test]
    fn ladder_descends_and_exhausts() {
        assert_eq!(RelaxRung::UserFilters.relax(), Some(RelaxRung::BoundsDropped));
        assert_eq!(RelaxRung::BoundsDropped.relax(), Some(RelaxRung::BaseTypeOnly));
        assert_eq!(RelaxRung::BaseTypeOnly.relax(), None);
    }

    #[test]
    fn bounds_dropped_clears_values() {
        let ui = ui_with(vec![row(
            "+92(91-96) to maximum Energy Shield",
            Some("explicit.stat_3299347043"),
            Some(95.0),
        )]);
        let s = stats_at_rung(&ui, RelaxRung::BoundsDropped);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].min, None);
        assert_eq!(s[0].max, None);
        let base = stats_at_rung(&ui, RelaxRung::BaseTypeOnly);
        assert!(base.is_empty());
    }

    // Rune mods are player choices, never comps —
    // they must never reach ANY serializer. Companion to the predicate graft:
    // this proves a rune row (even enabled + mapped) produces no filter.
    #[test]
    fn rune_mods_never_serialize_as_filters() {
        let rune_row = ModRow {
            kind: crate::item_parse::ModKind::Rune,
            stat_id: Some("rune.stat_3523867985".into()),
            ..row("Grants Skill: Armagemageddon Test Rune", Some("rune.stat_3523867985"), None)
        };
        let ui = ui_with(vec![
            row("+12 to Evasion Rating", Some("explicit.stat_1"), None),
            rune_row,
        ]);
        // API serializer: only the explicit row survives.
        let stats = ui.user_spec_stats();
        assert_eq!(stats.len(), 1, "rune row must not become a user_spec filter");
        assert_eq!(stats[0].id, "explicit.stat_1");
        // Ladder rung 2 (bounds dropped): rune still excluded.
        let dropped = stats_at_rung(&ui, RelaxRung::BoundsDropped);
        assert_eq!(dropped.len(), 1, "rune row must not survive ladder relaxation");
        assert_eq!(dropped[0].id, "explicit.stat_1");
    }

    #[test]
    fn user_spec_honors_bounds_and_checks() {
        let mut r = row("+92(91-96) to maximum Energy Shield", Some("explicit.stat_3299347043"), Some(95.0));
        r.enabled = false;
        let ui = ui_with(vec![r]);
        assert_eq!(ui.user_spec_stats().len(), 0);
        assert_eq!(ui.mapped_enabled(), 0);
    }
}

// ---------------------------------------------------- trade2 site deep link --

/// Map item class -> trade2 category option. Every category id here is
/// probe-verified against GGG's own list (/api/trade2/data/filters,
/// 2026-11-16); armour.chest is also
/// specimen-verified (2e). The LEFT side — the game's "Item Class:" text —
/// is confirmed by real pastes only for Body Armours and Quarterstaves; the
/// axe/mace spellings in particular are best-effort until a paste lands.
/// Unknown classes fall back to rarity + base type only.
fn category_option(item_class: &str) -> Option<&'static str> {
    match item_class {
        "Body Armours" => Some("armour.chest"),
        "Helmets" => Some("armour.helmet"),
        "Gloves" => Some("armour.gloves"),
        "Boots" => Some("armour.boots"),
        "Shields" => Some("armour.shield"),
        // GGG split shields into three classes, each its own trade category
        // (trade2 filters list, 2026-12-29). "Crest Shields" is paste-
        // verified; the other two spellings follow the category names.
        "Crest Shields" => Some("armour.crestshield"),
        "Tower Shields" => Some("armour.towershield"),
        "Targes" => Some("armour.targe"),
        "Belts" => Some("accessory.belt"),
        "Amulets" => Some("accessory.amulet"),
        "Rings" => Some("accessory.ring"),
        "Bows" => Some("weapon.bow"),
        "Crossbows" => Some("weapon.crossbow"),
        "Quarterstaves" => Some("weapon.warstaff"),
        "Wands" => Some("weapon.wand"),
        "Sceptres" => Some("weapon.sceptre"),
        "Flails" => Some("weapon.flail"),
        "Spears" => Some("weapon.spear"),
        // Paste-verified 2026-11-16 (test-items/mace.txt, two-hand-mace.txt,
        // talisman.txt, blue-quiver.txt): these classes drop in-game.
        "One Hand Maces" => Some("weapon.onemace"),
        "Two Hand Maces" => Some("weapon.twomace"),
        "Talismans" => Some("weapon.talisman"),
        "Quivers" => Some("armour.quiver"),
        // Paste-verified 2026-11-17. Rare
        // staves, foci, bucklers and jewels now search "any of this kind".
        // Flasks, charms and relics drop magic or unique only, so for them
        // the arm just adds the category to the Open-on-Trade link.
        // Waystones and Tablets deliberately have NO arm: "any waystone"
        // loses the tier, and "any tablet" mixes tablets that do different
        // things; their exact base is the right comparison.
        "Staves" => Some("weapon.staff"),
        "Foci" => Some("armour.focus"),
        "Bucklers" => Some("armour.buckler"),
        "Jewels" => Some("jewel"),
        "Life Flasks" => Some("flask.life"),
        "Mana Flasks" => Some("flask.mana"),
        "Charms" => Some("flask.charm"),
        "Relics" => Some("sanctum.relic"),
        // Spelling guessed, obtainability unconfirmed (leave as-is).
        "One Hand Axes" => Some("weapon.oneaxe"),
        "Two Hand Axes" => Some("weapon.twoaxe"),
        // Paste-verified 2026-12-11, 1.0 launch day (dagger-normal.txt).
        "Daggers" => Some("weapon.dagger"),
        // New class in 1.0: paste-verified 2026-12-11 (trap-rare.txt); id from
        // GGG's list that day (test-data/trade-filters-1.0.json).
        "Traps" => Some("weapon.trap"),
        // Placeholder classes (swords) — unreachable in-game, no
        // field verification possible until GGG ships the class; do not
        // remove. The site already lists their category ids; these arms
        // sit dormant and activate whenever the class becomes obtainable
        // (no known date — not confirmed for 1.0). Dormant is EXPECTED.
        // Class spellings are guesses.
        "One Hand Swords" => Some("weapon.onesword"),
        "Two Hand Swords" => Some("weapon.twosword"),
        _ => None,
    }
}

/// Classes with no category on purpose: their exact base carries the
/// waystone's tier and the tablet's kind (2026-11-18).
const NO_CATEGORY: &[&str] = &["Waystones", "Tablet"];

/// The category a class is searched in: our own table first, then — for a
/// class GGG added after this version was built — GGG's own saved list
/// (it works, but is not fine-tuned). None = exact base.
pub fn category_for(item_class: &str) -> Option<String> {
    if let Some(c) = category_option(item_class) {
        return Some(c.to_string());
    }
    if NO_CATEGORY.contains(&item_class) {
        return None;
    }
    match_new_class(item_class, &crate::lists::saved_types())
}

/// A rare of a class neither our table nor GGG's saved list knows: worth
/// asking GGG for a fresh list.
pub fn class_is_unknown(ui: &ItemUi) -> bool {
    ui.rarity.eq_ignore_ascii_case("rare")
        && !NO_CATEGORY.contains(&ui.item_class.as_str())
        && category_for(&ui.item_class).is_none()
}

/// Match the game's plural class ("Traps") to GGG's singular category
/// ("Trap"). Never a guess: the names must agree, exactly one category may
/// match, and only worn or wielded gear counts (gems, maps and currency
/// are priced by name).
fn match_new_class(item_class: &str, types: &[(String, String)]) -> Option<String> {
    let class = item_class.trim().to_lowercase();
    let mut names = vec![class.clone()];
    for (plural, singulars) in [("s", &[""][..]), ("es", &[""]), ("ies", &["y"]), ("ves", &["f", "fe", "ff"])] {
        if let Some(stem) = class.strip_suffix(plural) {
            names.extend(singulars.iter().map(|s| format!("{stem}{s}")));
        }
    }
    let mut hits = types.iter().filter(|(id, text)| {
        ["weapon.", "armour.", "accessory."].iter().any(|p| id.starts_with(p)) && names.contains(&text.to_lowercase())
    });
    match (hits.next(), hits.next()) {
        (Some((id, _)), None) => Some(id.clone()),
        _ => None,
    }
}

/// gzip + base64url-encode a query payload — the site-hash recipe the
/// trade2 SPA itself uses (specimen-verified 2e).
fn gzip_b64url(payload: &serde_json::Value) -> String {
    use std::io::Write as _;
    let json = payload.to_string();
    let mut enc =
        flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(json.as_bytes())
        .expect("in-memory gzip write cannot fail");
    let gz = enc.finish().expect("in-memory gzip finish cannot fail");
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(gz)
}

/// Build the pre-populated trade2 site URL from the user's CURRENT filter
/// state (checkboxes + bounds). Pipeline calls this BEFORE the relax ladder
/// descends: the link always ships what the user chose; the ladder only
/// shapes the API search. Envelope keys are specimen-verified (2e decodes):
/// status.online, top-level "type", stats[0].type="and" with value objects,
/// type_filters carrying rarity (+ category where mapped).
pub fn site_url(league: &str, ui: &ItemUi) -> String {
    site_url_for(league, ui, search_status(ui))
}

/// The same link for a given kind of listing (`site_url` picks the item's
/// usual one; a white item with too few instant buyouts uses both kinds).
pub fn site_url_for(league: &str, ui: &ItemUi, status: &str) -> String {
    // Per-stat toggles on the site (refine-search kickoff; EE2's envelope
    // is the wire spec): EVERY
    // mapped mod ships, unticked ones as `"disabled": true` with their
    // values prefilled — the trade site shows them greyed, one click to
    // switch on. A disabled filter filters nothing, so the link still
    // searches exactly what the user chose. Property rows (DPS, defences)
    // stay ticked-only: their disabled form on the site is unprobed.
    let stat_filters: Vec<serde_json::Value> = ui
        .rows.iter()
        .filter(|r| r.stat_id.is_some() && r.prop.is_none() && !r.kind.never_a_filter())
        .map(|r| {
            // Link convention (2e specimen): min = the user's tightened stepper
            // if set, else the item's ACTUAL ROLL. The overlay's own search keeps
            // its looser unset-by-default semantics; the link arrives tight.
            // Roll-less mods stay presence-only ("has this mod at all").
            let (min_seed, max_set) = r.sent_bounds(r.min_filter.or(r.value), r.max_filter);
            let mut val = serde_json::Map::new();
            if let Some(min) = min_seed {
                val.insert("min".to_string(), serde_json::json!(min));
            }
            if let Some(max) = max_set {
                val.insert("max".to_string(), serde_json::json!(max));
            }
            let mut f = serde_json::json!({ "id": r.stat_id.clone().unwrap_or_default() });
            if !val.is_empty() {
                f["value"] = serde_json::Value::Object(val);
            }
            if !r.enabled {
                f["disabled"] = serde_json::json!(true);
            }
            f
        })
        .collect();

    let mut type_filters = serde_json::Map::new();
    if let Some(r) = rarity_filter(&ui.rarity) {
        type_filters.insert("rarity".to_string(), serde_json::json!({ "option": r }));
    }
    if let Some(cat) = category_for(&ui.item_class) {
        type_filters.insert(
            "category".to_string(),
            serde_json::json!({ "option": cat }),
        );
    }

    // Property rows use the same min-seed design rule, mirrored for reload
    // time: the better-direction bound = the user's stepper if set, else
    // the actual roll; the other bound only when deliberately set.
    let site_props: Vec<PropFilter> = ui
        .rows.iter()
        .filter(|r| r.enabled && !r.hidden)
        .filter_map(|r| {
            let key = r.prop?;
            let (min, max) = if key.lower_is_better() {
                (r.min_filter, r.max_filter.or(r.value))
            } else {
                (r.min_filter.or(r.value), r.max_filter)
            };
            Some(PropFilter { id: key.filter_id(), min, max })
        })
        .collect();

    if let Some(serde_json::Value::Object(q)) = crate::trade::filters_in_group(&site_props, "type_filters")
        .and_then(|v| v.get("filters").cloned())
    {
        type_filters.extend(q);
    }
    let mut filters = serde_json::Map::new();
    filters.insert("type_filters".to_string(), serde_json::json!({ "filters": type_filters }));
    if let Some(eq) = crate::trade::equipment_filters(&site_props) {
        filters.insert("equipment_filters".to_string(), eq);
    }
    if let Some(misc) = crate::trade::filters_in_group(&site_props, "misc_filters") {
        filters.insert("misc_filters".to_string(), misc);
    }
    if let Some(map) = crate::trade::filters_in_group(&site_props, "map_filters") {
        filters.insert("map_filters".to_string(), map);
    }

    let mut payload = serde_json::json!({
        "status": { "option": status },
        "type": ui.base_type,
        "stats": [ { "type": "and", "filters": stat_filters } ],
        "filters": filters
    });

    // Rares: category, not exact base — same scope as the API search's
    // "your filters" rung (search_scope).
    if let (None, Some(_)) = search_scope(ui, RelaxRung::UserFilters) {
        if let Some(obj) = payload.as_object_mut() {
            obj.remove("type");
        }
    }

    // Unique-name rule, transplanted from trade.rs build_query: uniques are
    // name-gated on the trade site; rares never are (random rare names mean
    // nothing to the market). The deep link now mirrors the API query
    // semantics one-for-one. Ledger debt: unique-name key in site links — paid.
    if ui.rarity.eq_ignore_ascii_case("unique") {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("name".to_string(), serde_json::json!(ui.name));
        }
    }
    let hash = gzip_b64url(&payload);
    let league_slug = crate::trade::url_part(league);
    format!("https://www.pathofexile.com/trade2/search/poe2/{league_slug}/{hash}")
}

/// The trade rarity filter for an item's rarity line. Gems have no rarity
/// option on the trade site (its options: normal, magic, rare, unique…),
/// so "Gem" sends none — the gem's name already pins the search.
pub fn rarity_filter(rarity: &str) -> Option<String> {
    let r = rarity.to_lowercase();
    (r != "gem" && !r.is_empty()).then_some(r)
}

/// Trade-site link that searches one exact item name and nothing else —
/// for currency poe.ninja can't price. Same envelope as site_url: status
/// `SEARCH_STATUS`, top-level "type", gzip + base64url.
pub fn type_only_url(league: &str, item_type: &str) -> String {
    let payload = serde_json::json!({
        "status": { "option": crate::trade::SEARCH_STATUS },
        "type": item_type,
        "stats": [ { "type": "and", "filters": [] } ],
    });
    let hash = gzip_b64url(&payload);
    let league_slug = crate::trade::url_part(league);
    format!("https://www.pathofexile.com/trade2/search/poe2/{league_slug}/{hash}")
}

#[cfg(test)]
mod type_only_url_tests {
    use super::*;

    #[test]
    fn searches_the_exact_name_only() {
        let url = type_only_url("Forbidden Rites", "Ancient Liquid Envy");
        assert!(url.starts_with("https://www.pathofexile.com/trade2/search/poe2/Forbidden%20Rites/"));
        let hash = url.rsplit('/').next().unwrap();
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
        let mut json = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut json).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["type"], "Ancient Liquid Envy");
        assert_eq!(v["status"]["option"], crate::trade::SEARCH_STATUS);
    }
}

#[cfg(test)]
mod site_link_tests {
    use super::*;

    #[test]
    fn url_shape_and_envelope_round_trip() {
        let ui = ItemUi {
            name: "Phoenix Suit".into(),
            base_type: "Vile Robe".into(),
            rarity: "Rare".into(),
            item_class: "Body Armours".into(),
            rows: vec![],
            facts: Default::default(),
        };
        let url = site_url("Standard", &ui);
        assert!(url.starts_with(
            "https://www.pathofexile.com/trade2/search/poe2/Standard/"
        ));

        // Decode our own hash back: gzip bytes are not byte-stable across
        // encoders, so the golden test is decode-and-compare, not byte-equal.
        let hash = url.rsplit('/').next().unwrap();
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(hash)
            .expect("our own hash must be valid base64url");
        let mut rdr = flate2::read::GzDecoder::new(&bytes[..]);
        let mut json = String::new();
        std::io::Read::read_to_string(&mut rdr, &mut json)
            .expect("our own hash must be valid gzip");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();

        assert_eq!(v["status"]["option"], "available");
        // A rare searches its category, not the exact base (2026-11-16).
        assert!(v.get("type").is_none(), "rare deep link carries no exact base");
        assert_eq!(v["stats"][0]["type"], "and");
        assert_eq!(
            v["filters"]["type_filters"]["filters"]["rarity"]["option"],
            "rare"
        );
        assert_eq!(
            v["filters"]["type_filters"]["filters"]["category"]["option"],
            "armour.chest"
        );
    }

    #[test]
    fn an_odd_league_name_stays_one_part_of_the_link() {
        let ui = ItemUi {
            name: "Test".into(),
            base_type: "Vile Robe".into(),
            rarity: "Rare".into(),
            item_class: "Body Armours".into(),
            rows: vec![],
            facts: Default::default(),
        };
        for url in [site_url("A/B?C#D", &ui), type_only_url("A/B?C#D", "Divine Orb")] {
            assert!(url.starts_with("https://www.pathofexile.com/trade2/search/poe2/A%2FB%3FC%23D/"), "{url}");
            let parsed = reqwest::Url::parse(&url).unwrap();
            assert_eq!(parsed.path_segments().unwrap().count(), 5, "{url}");
            assert_eq!((parsed.query(), parsed.fragment()), (None, None));
        }
    }

    #[test]
    fn league_with_spaces_gets_url_encoded() {
        let ui = ItemUi {
            name: "Test".into(),
            base_type: "Vile Robe".into(),
            rarity: "Rare".into(),
            item_class: "Unknown Thing".into(),
            rows: vec![],
            facts: Default::default(),
        };
        let url = site_url("Keepers of the Flame", &ui);
        assert!(url.contains("/trade2/search/poe2/Keepers%20of%20the%20Flame/"));
        // Unknown class: no category filter, fallback envelope still valid.
        let hash = url.rsplit('/').next().unwrap();
        use base64::Engine as _;
        let bytes =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
        let mut rdr = flate2::read::GzDecoder::new(&bytes[..]);
        let mut json = String::new();
        std::io::Read::read_to_string(&mut rdr, &mut json).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(v["filters"]["type_filters"]["filters"].get("category").is_none());
    }
}

#[cfg(test)]
mod strike1_defaults_tests {
    use super::*;
    use crate::item_parse::{ParsedMod, ModKind};

    fn roll_mod(v: f64) -> ParsedMod {
        ParsedMod {
            text: format!("+{v} to Test Stat"),
            value: Some(v),
            min: None,
            max: None,
            kind: ModKind::Prefix,
            tier: None,
            tags: Vec::new(),
            braced: true,
        }
    }

    #[test]
    fn defaults_dark_and_seed_loose() {
        // Amendment 2026-11-15: every rendered row class starts dark.
        for kind in [ModKind::Prefix, ModKind::Suffix, ModKind::Implicit, ModKind::Unique, ModKind::Other] {
            assert!(!default_enabled(&kind), "{kind:?} must default OFF");
        }

        // 1d: min seeds 10% below roll, floored to stepper granularity.
        assert_eq!(loose_min_seed("Rare", &roll_mod(31.6), true), Some(28.0));
        assert_eq!(loose_min_seed("Rare", &roll_mod(2385.0), true), Some(2140.0));
        assert_eq!(loose_min_seed("Rare", &roll_mod(92.0), true), Some(82.0));

        // Whites ("exceptional bases"): presence-only, Design choice.
        assert_eq!(loose_min_seed("Normal", &roll_mod(2385.0), true), None);

        // Unmapped rows never seed; runes never seed.
        assert_eq!(loose_min_seed("Rare", &roll_mod(31.6), false), None);
        let mut rune = roll_mod(50.0);
        rune.kind = ModKind::Rune;
        assert_eq!(loose_min_seed("Rare", &rune, true), None);
    }
}

#[cfg(test)]
mod strike1f_dedupe_tests {
    use super::*;

    fn sf(id: &str, min: Option<f64>) -> StatFilter {
        StatFilter { id: id.into(), enabled: true, min, max: None }
    }

    #[test]
    fn duplicate_ids_keep_higher_min() {
        let out = super::ItemUi::dedupe_stats(vec![sf("a", Some(10.0)), sf("a", Some(127.0)), sf("b", Some(3.0))]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].min, Some(127.0));
        assert_eq!(out[1].id, "b");
    }

    #[test]
    fn set_min_outranks_presence_only() {
        let out = super::ItemUi::dedupe_stats(vec![sf("a", None), sf("a", Some(5.0))]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].min, Some(5.0));
    }
}

#[cfg(test)]
mod weapon_dps_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    // Real in-game paste (test-items/weapon.txt), inline per fixture style.
    const RUNE_CHANT: &str = "\
Item Class: Quarterstaves
Rarity: Rare
Rune Chant
Razor Quarterstaff
--------
Quality: +20% (augmented)
Physical Damage: 344-574 (augmented)
Lightning Damage: 3-208 (lightning)
Critical Hit Chance: 13.66% (augmented)
Attacks per Second: 1.40
--------
Requires: Level 77, 127 Dex, 50 Int
--------
Sockets: S S 
--------
Item Level: 81
--------
{ Corruption Enhancement - Damage, Elemental, Lightning, Attack }
Adds 2(1-3) to 59(41-61) Lightning Damage
--------
40% increased Physical Damage (rune)
--------
{ Prefix Modifier \"Flaring\" (Tier: 1) - Damage, Physical, Attack }
Adds 50(37-55) to 84(63-94) Physical Damage
{ Prefix Modifier \"Shocking\" (Tier: 4) - Damage, Elemental, Lightning, Attack }
Adds 1(1-8) to 149(128-162) Lightning Damage
{ Desecrated Prefix Modifier \"Vicious\" (Tier: 5) - Damage, Physical, Attack }
109(85-109)% increased Physical Damage
{ Suffix Modifier \"of Battle\" (Tier: 2) - Attack }
+4 to Level of all Melee Skills
{ Suffix Modifier \"of the Phantom\" (Tier: 1) - Attribute }
+32(31-33) to Dexterity
{ Crafted Suffix Modifier \"of Calamity\" (Tier: 3) - Attack, Critical }
+3.66(3.11-3.8)% to Critical Hit Chance
--------
Corrupted
";

    fn item(text: &str) -> ParsedItem {
        parse_item_text(text).expect("paste parses")
    }

    fn ui_of(it: &ParsedItem, extra: Vec<ModRow>) -> ItemUi {
        let mut rows = property_rows(it);
        rows.extend(extra);
        ItemUi {
            name: it.name.clone(),
            base_type: it.base_type.clone(),
            rarity: it.rarity.clone(),
            item_class: it.item_class.clone(),
            rows,
            facts: Default::default(),
        }
    }

    fn row_for(ui: &ItemUi, key: PropKey) -> Option<&ModRow> {
        ui.rows.iter().find(|r| r.prop == Some(key))
    }

    fn stat_row(id: &str) -> ModRow {
        ModRow {
            text: "+32(31-33) to Dexterity".into(),
            stat_id: Some(id.into()),
            kind: ModKind::Suffix,
            value: Some(32.0),
            min: Some(31.0),
            max: Some(33.0),
            enabled: true,
            min_filter: Some(28.0),
            max_filter: None,
            prop: None,
            hidden: false,
            negated: false,
        }
    }

    fn decode_site(url: &str) -> serde_json::Value {
        let hash = url.rsplit('/').next().unwrap();
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
        let mut rdr = flate2::read::GzDecoder::new(&bytes[..]);
        let mut json = String::new();
        std::io::Read::read_to_string(&mut rdr, &mut json).unwrap();
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn class_translation_matches_locked_category_table() {
        // Every class in the locked category_option table (patch-day lock
        // test above), with its expected PDPS verdict. Asserting
        // category_option too ties the two tables together: if a class
        // leaves the locked table, this test fails with it.
        let locked = [
            ("Body Armours", false),
            ("Helmets", false),
            ("Gloves", false),
            ("Boots", false),
            ("Shields", false),
            ("Crest Shields", false),
            ("Tower Shields", false),
            ("Targes", false),
            ("Belts", false),
            ("Amulets", false),
            ("Rings", false),
            ("Bows", true),
            ("Crossbows", true),
            ("Quarterstaves", true),
            ("Wands", false),
            ("Sceptres", false),
            ("Flails", true),
            ("Spears", true),
            ("One Hand Swords", true),
            ("Two Hand Swords", true),
            ("Talismans", true), // our additions, not in EE2's matrix
            ("Daggers", true),
            ("Traps", true),
            ("Quivers", false),
        ];
        for (class, pdps) in locked {
            assert!(category_option(class).is_some(), "'{class}' left the locked table");
            assert_eq!(is_pdps_important(class), pdps, "PDPS verdict for '{class}'");
        }
        assert_eq!(ee2_category("One Hand Swords"), Some("OneHandedSword"));
        assert_eq!(ee2_category("Quarterstaves"), Some("Warstaff"));
        assert_eq!(ee2_category("Body Armours"), None);

        // Axes and maces are matrix seats the locked table doesn't carry yet.
        for class in ["One Hand Axes", "Two Hand Axes", "One Hand Maces", "Two Hand Maces"] {
            assert!(is_pdps_important(class), "'{class}'");
        }
        // No orphan seat: every matrix name is reachable from some class.
        let classes = [
            "One Hand Axes", "Two Hand Axes", "One Hand Swords", "Two Hand Swords",
            "One Hand Maces", "Two Hand Maces", "Bows", "Quarterstaves",
            "Crossbows", "Spears", "Flails",
        ];
        for seat in PDPS_IMPORTANT {
            assert!(
                classes.iter().any(|c| ee2_category(c) == Some(*seat)),
                "matrix seat {seat} has no game class"
            );
        }
        assert!(!is_pdps_important("Not An Item Class"));
    }

    #[test]
    fn rune_chant_dps_at_q20() {
        // By hand, twice (scar #7):
        //   phys avg (344+574)/2 = 459; ×1.40 APS = 642.6; already q20 → ×1
        //   light avg (3+208)/2 = 105.5; ×1.40 = 147.7
        //   total 642.6 + 147.7 = 790.3; pdps/dps = 0.813 ≥ 0.67 → shown
        assert_eq!(weapon_dps_q20(&item(RUNE_CHANT)), Some((790.3, 642.6, 147.7)));

        // Same weapon at 10% quality: local increase 40 (rune) + 109 = 149.
        //   factor (100+149+20)/(100+149+10) = 269/259
        //   642.6 × 269 / 259 = 667.41 → 667.4; total 667.4 + 147.7 = 815.1
        let q10 = RUNE_CHANT.replace("Quality: +20% (augmented)", "Quality: +10% (augmented)");
        assert_eq!(weapon_dps_q20(&item(&q10)), Some((815.1, 667.4, 147.7)));
    }

    #[test]
    fn rune_chant_rows_defaults_and_seeds() {
        let it = item(RUNE_CHANT);
        let ui = ui_of(&it, vec![]);

        // DPS rows ON, seeded 10% under the roll, floored to the step:
        //   790.3 × 0.9 = 711.27 → 710; 642.6 × 0.9 = 578.34 → 570;
        //   147.7 × 0.9 = 132.93 → 130
        let dps = row_for(&ui, PropKey::Dps).expect("total dps row");
        assert!(dps.enabled && !dps.hidden);
        assert_eq!((dps.min_filter, dps.max_filter), (Some(710.0), None));
        let pdps = row_for(&ui, PropKey::Pdps).expect("phys dps row");
        assert!(pdps.enabled && !pdps.hidden);
        assert_eq!(pdps.min_filter, Some(570.0));
        let edps = row_for(&ui, PropKey::Edps).expect("ele dps row");
        assert!(edps.enabled);
        assert_eq!(edps.min_filter, Some(130.0));

        // APS and crit always default OFF. 1.40 × 0.9 = 1.26 → 1.25 (0.05
        // steps); 13.66 × 0.9 = 12.29 → 12.
        let aps = row_for(&ui, PropKey::Aps).expect("aps row");
        assert!(!aps.enabled);
        assert_eq!(aps.min_filter, Some(1.25));
        let crit = row_for(&ui, PropKey::Crit).expect("crit row");
        assert!(!crit.enabled);
        assert_eq!(crit.min_filter, Some(12.0));

        // Property rows count as mapped, never as "unmapped".
        assert_eq!(ui.unmapped(), 0);
        // 3 DPS rows. Its 2 sockets are normal for a two-hander (socket
        // tiers, 2026-11-16), so Sockets starts OFF though corrupted.
        assert_eq!(ui.mapped_enabled(), 3);
        assert_eq!(ModRow::fmt_bound(Some(1.25)), "1.25");
    }

    #[test]
    fn property_rows_thread_through_every_consumer() {
        let it = item(RUNE_CHANT);
        let ui = ui_of(&it, vec![stat_row("explicit.stat_3261801346")]);

        // Stats payloads (user spec + both relaxed rungs): the stat row only.
        let stats = ui.user_spec_stats();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].id, "explicit.stat_3261801346");
        let dropped = stats_at_rung(&ui, RelaxRung::BoundsDropped);
        assert_eq!(dropped.len(), 1);
        assert!(stats_at_rung(&ui, RelaxRung::BaseTypeOnly).is_empty());

        // Property payload: the three ON DPS rows, in equipment_filters ids.
        let props = ui.user_spec_props();
        assert_eq!(
            props,
            vec![
                PropFilter { id: "dps", min: Some(710.0), max: None },
                PropFilter { id: "pdps", min: Some(570.0), max: None },
                PropFilter { id: "edps", min: Some(130.0), max: None },
                // "Sockets: S S" is normal for a two-hander: not sent.
            ]
        );
        assert_eq!(props_at_rung(&ui, RelaxRung::UserFilters), props);
        assert!(props_at_rung(&ui, RelaxRung::BoundsDropped).is_empty());
        assert!(props_at_rung(&ui, RelaxRung::BaseTypeOnly).is_empty());
        // 1 stat + 3 DPS rows (2 sockets = normal for a two-hander).
        assert_eq!(ui.mapped_enabled(), 4);

        // Deep link: properties in equipment_filters, never in stats.
        let v = decode_site(&site_url("Standard", &ui));
        let eq = &v["filters"]["equipment_filters"]["filters"];
        assert_eq!(eq["dps"]["min"], 710.0);
        assert_eq!(eq["pdps"]["min"], 570.0);
        assert_eq!(eq["edps"]["min"], 130.0);
        assert!(eq.get("aps").is_none(), "unticked APS must stay off the link");
        assert_eq!(v["stats"][0]["filters"].as_array().unwrap().len(), 1);
        assert_eq!(v["filters"]["type_filters"]["filters"]["rarity"]["option"], "rare");
    }

    #[test]
    fn property_only_search_skips_duplicate_rung() {
        // Only DPS rows ticked: "bounds dropped" would equal "base type
        // only", so the ladder jumps straight there (one request, not two).
        let ui = ui_of(&item(RUNE_CHANT), vec![]);
        assert_eq!(next_rung(&ui, RelaxRung::UserFilters), Some(RelaxRung::BaseTypeOnly));
        // With a real stat row ticked, the full ladder stays.
        let ui = ui_of(&item(RUNE_CHANT), vec![stat_row("explicit.stat_1")]);
        assert_eq!(next_rung(&ui, RelaxRung::UserFilters), Some(RelaxRung::BoundsDropped));
        assert_eq!(next_rung(&ui, RelaxRung::BoundsDropped), Some(RelaxRung::BaseTypeOnly));
        assert_eq!(next_rung(&ui, RelaxRung::BaseTypeOnly), None);
    }

    #[test]
    fn elemental_weapon_hides_phys_row() {
        // Same staff with its phys stripped to 10-20: pdps 15 × 1.4 = 21,
        // dps 21 + 147.7 = 168.7, ratio 0.12 < 0.67 → phys hidden + off.
        let text = RUNE_CHANT.replace("Physical Damage: 344-574", "Physical Damage: 10-20");
        let ui = ui_of(&item(&text), vec![]);
        let pdps = row_for(&ui, PropKey::Pdps).expect("phys row exists, hidden");
        assert!(pdps.hidden && !pdps.enabled);
        assert!(ui.user_spec_props().iter().all(|p| p.id != "pdps"));
        let v = decode_site(&site_url("Standard", &ui));
        assert!(v["filters"]["equipment_filters"]["filters"].get("pdps").is_none());
        assert_eq!(ui.mapped_enabled(), 2, "total + elemental (2 sockets = normal two-hander)");
    }

    #[test]
    fn non_pdps_class_gets_no_dps_rows() {
        let text = RUNE_CHANT.replace("Item Class: Quarterstaves", "Item Class: Sceptres");
        let ui = ui_of(&item(&text), vec![]);
        for key in [PropKey::Dps, PropKey::Pdps, PropKey::Edps] {
            assert!(row_for(&ui, key).is_none(), "{key:?} must not show");
        }
        // Attack properties still listed, still OFF.
        assert!(row_for(&ui, PropKey::Aps).is_some_and(|r| !r.enabled));
        assert_eq!(ui.mapped_enabled(), 1, "only the corrupted sockets row");
    }

    #[test]
    fn reload_time_seeds_upward() {
        let text = RUNE_CHANT
            .replace("Item Class: Quarterstaves", "Item Class: Crossbows")
            .replace("Attacks per Second: 1.40", "Attacks per Second: 1.40\nReload Time: 0.80");
        let mut ui = ui_of(&item(&text), vec![]);
        // Lower is better: loose seed is a MAX 10% above the roll.
        //   0.80 × 1.1 = 0.88 → ceil to 0.05 steps = 0.90; no min.
        let i = ui.rows.iter().position(|r| r.prop == Some(PropKey::ReloadTime)).expect("reload row");
        assert!(!ui.rows[i].enabled, "reload defaults OFF");
        assert_eq!((ui.rows[i].min_filter, ui.rows[i].max_filter), (None, Some(0.9)));

        ui.rows[i].enabled = true;
        assert!(ui.user_spec_props().contains(&PropFilter { id: "reload_time", min: None, max: Some(0.9) }));
        let v = decode_site(&site_url("Standard", &ui));
        let rt = &v["filters"]["equipment_filters"]["filters"]["reload_time"];
        assert_eq!(rt["max"], 0.9);
        assert!(rt.get("min").is_none());
    }

    #[test]
    fn real_crossbow_reload_line_is_read() {
        // Real in-game copy (2026-11-16, re-confirmed 2026-11-17): the line
        // reads "Reload Time: 1.10" with no unit, exactly as guessed.
        let text = std::fs::read_to_string("test-items/crossbow-rare.txt").unwrap();
        let ui = ui_of(&item(&text), vec![]);
        let r = row_for(&ui, PropKey::ReloadTime).expect("reload row");
        assert!(!r.enabled, "reload defaults OFF");
        // 1.10 × 1.1 = 1.21 → up to the next 0.05 step = 1.25, as a max.
        assert_eq!((r.min_filter, r.max_filter), (None, Some(1.25)));
    }

    #[test]
    fn defence_rows_default_on() {
        // Real Corsair Coat property block.
        let corsair = "\
Item Class: Body Armours
Rarity: Rare
Armageddon Ward
Corsair Coat
--------
Quality: +20% (augmented)
Evasion Rating: 2385 (augmented)
--------
Item Level: 84
";
        let ui = ui_of(&item(corsair), vec![]);
        assert_eq!(ui.rows.len(), 1, "evasion only: no weapon rows on armour");
        let ev = row_for(&ui, PropKey::Evasion).expect("evasion row");
        assert!(ev.enabled);
        assert_eq!(ev.min_filter, Some(2140.0)); // 2385 × 0.9 = 2146.5 → 2140
        assert_eq!(ev.text, "Evasion Rating: 2385");
        assert_eq!(ui.user_spec_props(), vec![PropFilter { id: "ev", min: Some(2140.0), max: None }]);

        // White base: presence-only — no bound, so nothing sent to the API,
        // while the deep link still carries the actual roll (min-seed rule).
        let white = corsair.replace("Rarity: Rare", "Rarity: Normal");
        let ui = ui_of(&item(&white), vec![]);
        assert!(ui.user_spec_props().is_empty());
        let v = decode_site(&site_url("Standard", &ui));
        assert_eq!(v["filters"]["equipment_filters"]["filters"]["ev"]["min"], 2385.0);
    }

    #[test]
    fn gem_crit_line_grows_no_row() {
        // Skill gems print "Critical Hit Chance:" but no "Attacks per
        // Second:" — no weapon rows. (Since 2026-11-16 a gem gets only its
        // Gem Level / Quality / Gem Sockets rows: here, just the level.)
        let gem = "\
Item Class: Skill Gems
Rarity: Gem
Spark
--------
Level: 19
Critical Hit Chance: 9.00%
--------
";
        let ui = ItemUi::skill_gem(&item(gem));
        assert_eq!(ui.user_spec_props(), vec![PropFilter { id: "gem_level", min: Some(19.0), max: None }]);
    }
}

#[cfg(test)]
mod talisman_dps_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    // Real in-game paste (test-items/talisman.txt, capture session 2026-11-16).
    const RAGE_PELT: &str = "\
Item Class: Talismans
Rarity: Rare
Rage Pelt
Cruel Talisman
--------
Physical Damage: 163-265 (augmented)
Fire Damage: 42-69 (fire)
Critical Hit Chance: 8.00%
Attacks per Second: 1.25
--------
Requires: Level 63, 72 Str, 51 Int
--------
Item Level: 75
--------
{ Prefix Modifier \"Annealed\" (Tier: 4) - Damage, Physical, Attack }
Adds 27(19-29) to 42(33-49) Physical Damage
{ Prefix Modifier \"Wicked\" (Tier: 6) - Damage, Physical, Attack }
83(65-84)% increased Physical Damage
{ Prefix Modifier \"Scorching\" (Tier: 5) - Damage, Elemental, Fire, Attack }
Adds 42(39-53) to 69(59-80) Fire Damage
{ Suffix Modifier \"of the Gladiator\" (Tier: 2) }
Causes 67(61-70)% increased Stun Buildup
{ Suffix Modifier \"of the Desperate\" (Tier: 1) - Mana, Physical, Attack }
Leeches 8.14(8-8.9)% of Physical Damage as Mana
{ Suffix Modifier \"of Osmosis\" (Tier: 7) - Mana }
Gain 5(4-5) Mana per enemy killed
";

    #[test]
    fn talisman_gets_dps_rows_on() {
        // Design choice 2026-11-16: talismans are physical weapons.
        assert!(is_pdps_important("Talismans"));
        assert!(!PDPS_IMPORTANT.contains(&"Talisman"), "EE2 copy stays verbatim");
        assert_eq!(category_option("Talismans"), Some("weapon.talisman"));

        // By hand, twice: no Quality line = q0; local increase 83.
        //   phys (163+265)/2 = 214 × 1.25 = 267.5 × (100+83+20)/(100+83)
        //   = 267.5 × 203/183 = 296.73 → 296.7
        //   fire (42+69)/2 = 55.5 × 1.25 = 69.375 → 69.4
        //   total 296.73 + 69.375 = 366.10 → 366.1; phys share 0.81 → shown
        let it = parse_item_text(RAGE_PELT).expect("parses");
        assert_eq!(weapon_dps_q20(&it), Some((366.1, 296.7, 69.4)));

        // Seeds: 366.1×0.9 = 329.49 → 320; 296.7×0.9 = 267.03 → 260;
        //        69.4×0.9 = 62.46 → 62.
        let rows = property_rows(&it);
        let get = |k: PropKey| rows.iter().find(|r| r.prop == Some(k)).expect("row");
        for (k, seed) in [(PropKey::Dps, 320.0), (PropKey::Pdps, 260.0), (PropKey::Edps, 62.0)] {
            let r = get(k);
            assert!(r.enabled && !r.hidden, "{k:?} ON and visible");
            assert_eq!(r.min_filter, Some(seed), "{k:?} seed");
        }
    }
}

#[cfg(test)]
mod corruption_and_sockets_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    fn fixture(name: &str) -> ParsedItem {
        let text = std::fs::read_to_string(format!("test-items/{name}.txt")).expect("fixture");
        parse_item_text(&text).expect("parses")
    }

    fn ui_of(it: &ParsedItem) -> ItemUi {
        ItemUi {
            name: it.name.clone(),
            base_type: it.base_type.clone(),
            rarity: it.rarity.clone(),
            item_class: it.item_class.clone(),
            rows: property_rows(it),
            facts: Default::default(),
        }
    }

    // Full real Corsair Coat paste (Corrupted, "Sockets: S S S"), inline.
    const CORSAIR: &str = "\
Item Class: Body Armours
Rarity: Rare
Armageddon Ward
Corsair Coat
--------
Quality: +20% (augmented)
Evasion Rating: 2385 (augmented)
--------
Requires: Level 80, 121 Dex
--------
Sockets: S S S 
--------
Item Level: 84
--------
60% increased Armour, Evasion and Energy Shield (rune)
--------
{ Implicit Modifier - Speed }
5% increased Movement Speed
--------
{ Suffix Modifier \"of Magma\" (Tier: 2) - Elemental, Fire, Resistance }
+38(36-40)% to Fire Resistance
--------
Corrupted
";

    #[test]
    fn corrupted_corsair_sends_sockets_like_ee2() {
        let it = parse_item_text(CORSAIR).expect("parses");
        assert!(it.corrupted);
        assert!(!it.mods.iter().any(|m| m.text == "Corrupted"), "flag, not a mod");
        let ui = ui_of(&it);
        let sockets = ui.rows.iter().find(|r| r.prop == Some(PropKey::Sockets)).expect("row");
        // 3 sockets on a body armour: above normal (2), within the
        // uncorrupted max (3, Exceptional) — a premium: row ON, but the
        // sockets do not carry the search.
        assert!(sockets.enabled, "3 sockets on a chest = premium -> ON");
        assert_eq!((sockets.text.as_str(), sockets.min_filter), ("Sockets: 3", Some(3.0)));
        assert!(!has_extra_sockets(&it));
        assert!(ui.user_spec_props().contains(&PropFilter { id: "total_augment_sockets", min: Some(3.0), max: None }));
        let v = {
            let url = site_url("Standard", &ui);
            let hash = url.rsplit('/').next().unwrap();
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
            let mut rdr = flate2::read::GzDecoder::new(&bytes[..]);
            let mut json = String::new();
            std::io::Read::read_to_string(&mut rdr, &mut json).unwrap();
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        assert_eq!(v["filters"]["equipment_filters"]["filters"]["total_augment_sockets"]["min"], 3.0);
        // Its body rows stay ON: this coat's value is its rolls.
        assert!(ui.rows.iter().any(|r| r.prop == Some(PropKey::Evasion) && r.enabled));
    }

    #[test]
    fn uncorrupted_sockets_start_off_and_whites_keep_count() {
        // Real uncorrupted rare wand, "Sockets: S".
        let ui = ui_of(&fixture("wand-rare"));
        let s = ui.rows.iter().find(|r| r.prop == Some(PropKey::Sockets)).expect("row");
        assert!(!s.enabled, "uncorrupted -> OFF (anyone can add sockets)");
        assert_eq!(s.min_filter, Some(1.0));
        // A WHITE base keeps its exact count (no presence-only rule); a
        // 4-socket one is over the body-armour cap, so ON.
        let white = CORSAIR.replace("Rarity: Rare", "Rarity: Normal").replace("Sockets: S S S", "Sockets: S S S S");
        let ui = ui_of(&parse_item_text(&white).unwrap());
        let s = ui.rows.iter().find(|r| r.prop == Some(PropKey::Sockets)).unwrap();
        assert_eq!((s.enabled, s.min_filter), (true, Some(4.0)));
    }

    #[test]
    fn gem_sockets_are_not_augment_sockets() {
        // Real gem paste: "Sockets: G G G G G".
        let ui = ui_of(&fixture("high-level-skill-gem"));
        assert!(ui.rows.iter().all(|r| r.prop != Some(PropKey::Sockets)));
        assert_eq!(rune_socket_count("G G G G G"), 0);
        assert_eq!(rune_socket_count("S S S "), 3);
    }

    #[test]
    fn corruption_enhancement_never_serializes() {
        // Real Rune Chant: "{ Corruption Enhancement - … }" over
        // "Adds 2(1-3) to 59(41-61) Lightning Damage".
        let it = fixture("weapon");
        let cm = it.mods.iter().find(|m| m.kind == ModKind::Corruption).expect("corruption mod");
        assert!(cm.text.starts_with("Adds 2(1-3) to 59"));
        // Even ticked and mapped, it reaches no serializer and seeds nothing.
        let row = ModRow {
            text: cm.text.clone(),
            stat_id: Some("enchant.stat_3336890334".into()),
            kind: ModKind::Corruption,
            value: cm.value,
            min: cm.min,
            max: cm.max,
            enabled: true,
            min_filter: None,
            max_filter: None,
            prop: None,
            hidden: false,
            negated: false,
        };
        assert_eq!(loose_min_seed("Rare", cm, true), None);
        let ui = ItemUi { rows: vec![row], ..ui_of(&it) };
        assert!(ui.user_spec_stats().is_empty());
        assert!(stats_at_rung(&ui, RelaxRung::BoundsDropped).is_empty());
        assert_eq!(ui.mapped_enabled(), 0);
        let url = site_url("Standard", &ui);
        let hash = url.rsplit('/').next().unwrap();
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
        let mut rdr = flate2::read::GzDecoder::new(&bytes[..]);
        let mut json = String::new();
        std::io::Read::read_to_string(&mut rdr, &mut json).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(v["stats"][0]["filters"].as_array().unwrap().is_empty(), "deep link must not carry it");
    }
}

#[cfg(test)]
mod twice_corrupted_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    // Real in-game Ctrl+C paste (test-items/twice-corrupted-corsair.txt).
    const VICTORY_CLOAK: &str = "\
Item Class: Body Armours
Rarity: Rare
Victory Cloak
Corsair Coat
--------
Quality: +20% (augmented)
Evasion Rating: 1658 (augmented)
--------
Requires: Level 80, 121 Dex
--------
Sockets: S S S S 
--------
Item Level: 81
--------
{ Corruption Enhancement - Chaos, Resistance }
+13(13-19)% to Chaos Resistance
--------
72% increased Armour, Evasion and Energy Shield (rune)
--------
{ Implicit Modifier - Speed }
5% increased Movement Speed
--------
{ Prefix Modifier \"Vigorous\" (Tier: 3) - Life }
+176(175-189) to maximum Life
{ Prefix Modifier \"Adroit\" (Tier: 3) - Evasion }
+223(208-234) to Evasion Rating
{ Prefix Modifier \"Ibex's\" (Tier: 2) - Life, Evasion }
33(33-38)% increased Evasion Rating
+39(33-41) to maximum Life
{ Suffix Modifier \"of Immortality\" (Tier: 2) - Life }
29.8(29.1-33) Life Regeneration per second
{ Suffix Modifier \"of the Cure\" (Tier: 3) - Chaos, Ailment }
50(50-46)% reduced Poison Duration on you
{ Suffix Modifier \"of the Tempest\" (Tier: 4) - Elemental, Lightning, Resistance }
+29(26-30)% to Lightning Resistance
--------
Twice Corrupted
";

    #[test]
    fn twice_corrupted_counts_as_corrupted() {
        let it = parse_item_text(VICTORY_CLOAK).expect("parses");
        assert!(it.corrupted, "Twice Corrupted must set the corrupted flag");
        assert!(!it.mods.iter().any(|m| m.text.contains("Corrupted")), "flag, not a mod");
        // 4 sockets on a twice-corrupted coat: Sockets row ON, min 4.
        let rows = property_rows(&it);
        let s = rows.iter().find(|r| r.prop == Some(PropKey::Sockets)).expect("sockets row");
        assert_eq!((s.enabled, s.min_filter, s.text.as_str()), (true, Some(4.0), "Sockets: 4"));
        // The corruption add-on stays display-only.
        assert!(it.mods.iter().any(|m| m.kind == ModKind::Corruption && m.text.contains("Chaos Resistance")));
    }
}

#[cfg(test)]
mod same_stat_merge_tests {
    use super::*;

    fn mrow(text: &str, sid: &str, v: f64, lo: f64, hi: f64) -> ModRow {
        ModRow {
            text: text.into(),
            stat_id: Some(sid.into()),
            kind: ModKind::Prefix,
            value: Some(v),
            min: Some(lo),
            max: Some(hi),
            enabled: false,
            min_filter: loose_seed_value("Rare", v),
            max_filter: None,
            prop: None,
            hidden: false,
            negated: false,
        }
    }

    #[test]
    fn victory_cloak_life_adds_then_seeds() {
        // Real twice-corrupted Corsair: +176(175-189) and +39(33-41) life.
        let rows = vec![
            mrow("+176(175-189) to maximum Life", "explicit.stat_3299347043", 176.0, 175.0, 189.0),
            mrow("+223(208-234) to Evasion Rating", "explicit.stat_2144192055", 223.0, 208.0, 234.0),
            mrow("+39(33-41) to maximum Life", "explicit.stat_3299347043", 39.0, 33.0, 41.0),
        ];
        let out = merge_same_stat("Rare", rows);
        assert_eq!(out.len(), 2, "two life rows become one");
        let life = &out[0];
        // By hand, twice: 176 + 39 = 215; range 175+33 = 208, 189+41 = 230.
        // Seed: 215 × 0.9 = 193.5 → floor to 10-steps = 190 (was 150 from
        // the 176 line alone).
        assert_eq!(life.value, Some(215.0));
        assert_eq!((life.min, life.max), (Some(208.0), Some(230.0)));
        assert_eq!(life.min_filter, Some(190.0));
        assert_eq!(life.text, "+215(208-230) to maximum Life (176 + 39)");
        // The evasion row is untouched and keeps its place.
        assert_eq!(out[1].text, "+223(208-234) to Evasion Rating");
        assert_eq!(out[1].min_filter, Some(200.0));
    }

    #[test]
    fn decimals_presence_only_and_runes_stay_apart() {
        // Decimal rolls add cleanly (life regen style).
        let out = merge_same_stat("Rare", vec![
            mrow("29.8(29.1-33) Life Regeneration per second", "explicit.r", 29.8, 29.1, 33.0),
            mrow("4.5(4-5) Life Regeneration per second", "explicit.r", 4.5, 4.0, 5.0),
        ]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "34.3(33.1-38) Life Regeneration per second (29.8 + 4.5)");
        // 34.3 × 0.9 = 30.87 → 1-steps = 30
        assert_eq!(out[0].min_filter, Some(30.0));

        // Rows without a roll and rune rows never merge.
        let mut bare = mrow("Has a thing", "explicit.x", 0.0, 0.0, 0.0);
        bare.value = None;
        let mut rune = mrow("+10 to maximum Life", "explicit.stat_3299347043", 10.0, 10.0, 10.0);
        rune.kind = ModKind::Rune;
        let out = merge_same_stat("Rare", vec![
            bare.clone(), bare,
            mrow("+50(45-55) to maximum Life", "explicit.stat_3299347043", 50.0, 45.0, 55.0),
            rune,
        ]);
        assert_eq!(out.len(), 4);

        // Whites stay presence-only even when combined.
        let out = merge_same_stat("Normal", vec![
            mrow("+1 to Thing", "explicit.t", 1.0, 1.0, 1.0),
            mrow("+2 to Thing", "explicit.t", 2.0, 2.0, 2.0),
        ]);
        assert_eq!(out[0].min_filter, None);
    }
}

#[cfg(test)]
mod search_scope_tests {
    use super::*;

    fn ui(rarity: &str, class: &str) -> ItemUi {
        ItemUi {
            name: "Victory Cloak".into(),
            base_type: "Corsair Coat".into(),
            rarity: rarity.into(),
            item_class: class.into(),
            rows: vec![],
            facts: Default::default(),
        }
    }

    #[test]
    fn rares_search_category_except_last_rung() {
        let rare = ui("Rare", "Body Armours");
        let cat = (None, Some("armour.chest".to_string()));
        assert_eq!(search_scope(&rare, RelaxRung::UserFilters), cat);
        assert_eq!(search_scope(&rare, RelaxRung::BoundsDropped), cat);
        assert_eq!(search_scope(&rare, RelaxRung::BaseTypeOnly), (Some("Corsair Coat".into()), None));
    }

    #[test]
    fn base_matters_classes_keep_exact_base() {
        let exact = (Some("Corsair Coat".to_string()), None);
        for r in ["Unique", "Normal", "Magic"] {
            assert_eq!(search_scope(&ui(r, "Body Armours"), RelaxRung::UserFilters), exact, "{r}");
        }
        // Unknown class: never search blind.
        assert_eq!(search_scope(&ui("Rare", "Mystery Things"), RelaxRung::UserFilters), exact);
    }

    #[test]
    fn deep_link_mirrors_the_scope() {
        let decode = |url: String| -> serde_json::Value {
            let hash = url.rsplit('/').next().unwrap().to_string();
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
            let mut rdr = flate2::read::GzDecoder::new(&bytes[..]);
            let mut json = String::new();
            std::io::Read::read_to_string(&mut rdr, &mut json).unwrap();
            serde_json::from_str(&json).unwrap()
        };
        let v = decode(site_url("Standard", &ui("Rare", "Body Armours")));
        assert!(v.get("type").is_none());
        assert_eq!(v["filters"]["type_filters"]["filters"]["category"]["option"], "armour.chest");
        let v = decode(site_url("Standard", &ui("Unique", "Body Armours")));
        assert_eq!(v["type"], "Corsair Coat");
        assert_eq!(v["name"], "Victory Cloak");
    }
}

#[cfg(test)]
mod ele_res_pseudo_tests {
    use super::*;
    use crate::item_parse::{parse_item_text, ParsedMod};

    fn m(text: &str, v: f64) -> ParsedMod {
        ParsedMod { text: text.into(), value: Some(v), min: None, max: None,
                    kind: ModKind::Suffix, tier: None, tags: vec![], braced: true }
    }

    fn item_with(mods: Vec<ParsedMod>) -> ParsedItem {
        let mut it = parse_item_text("Item Class: Rings\nRarity: Rare\nX\nRuby Ring\n--------\nItem Level: 80\n").unwrap();
        it.mods = mods;
        it
    }

    #[test]
    fn counts_each_element_once_and_skips_lookalikes() {
        // all-ele ×3, fire+cold ×2, fire+chaos ×1, cold ×1, a negative.
        //   10×3 + 15×2 + 12×1 + 20 − 5 = 30 + 30 + 12 + 20 − 5 = 87
        let it = item_with(vec![
            m("+10% to all Elemental Resistances", 10.0),
            m("+15(12-16)% to Fire and Cold Resistances", 15.0),
            m("+12% to Fire and Chaos Resistances", 12.0),
            m("+20% to Cold Resistance", 20.0),
            m("-5% to Lightning Resistance", -5.0),
            // Never counted:
            m("+1% to Maximum Fire Resistance", 1.0),
            m("+13% to Chaos Resistance", 13.0),
            m("+4% to all Elemental Resistances per Power Charge", 4.0),
            m("+9% to Fire Resistance while on Low Life", 9.0),
        ]);
        assert_eq!(ele_res_total(&it), Some(87.0));
        assert_eq!(ele_res_total(&item_with(vec![m("+13% to Chaos Resistance", 13.0)])), None);
    }

    #[test]
    fn real_fixtures_get_an_on_row() {
        let load = |f: &str| parse_item_text(&std::fs::read_to_string(format!("test-items/{f}.txt")).unwrap()).unwrap();
        // Original Corsair: +38 fire → row ON, seed 38 × 0.9 = 34.2 → 34.
        let rows = pseudo_rows(&load("armageddon-ward-corsair"));
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(r.text, "+38% total Elemental Resistance");
        assert_eq!(r.stat_id.as_deref(), Some("pseudo.pseudo_total_elemental_resistance"));
        assert!(r.enabled);
        assert_eq!(r.min_filter, Some(34.0));
        // Twice-corrupted: +29 lightning counts; the corruption +13 CHAOS
        // res does not. 29 × 0.9 = 26.1 → 26.
        let tc = pseudo_rows(&load("twice-corrupted-corsair"));
        let r = tc.iter().find(|r| r.stat_id.as_deref() == Some("pseudo.pseudo_total_elemental_resistance")).unwrap();
        assert_eq!((r.value, r.min_filter), (Some(29.0), Some(26.0)));
        // An item with no elemental res gets no row.
        assert!(pseudo_rows(&load("talisman")).is_empty());
        // It reaches the stats payload as a real stat filter.
        let ui = ItemUi { name: "x".into(), base_type: "x".into(), rarity: "Rare".into(),
                          item_class: "Body Armours".into(), rows, facts: Default::default() };
        assert_eq!(ui.user_spec_stats()[0].id, "pseudo.pseudo_total_elemental_resistance");
    }
}

#[cfg(test)]
mod sockets_carry_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    fn default_rows(f: &str) -> (ParsedItem, Vec<ModRow>) {
        let t = String::from_utf8_lossy(&std::fs::read(format!("test-items/{f}.txt")).unwrap()).into_owned();
        let it = parse_item_text(&t).unwrap();
        let mut rows = property_rows(&it);
        rows.extend(pseudo_rows(&it));
        sockets_carry_search(&it, &mut rows);
        (it, rows)
    }

    fn on(rows: &[ModRow], pred: impl Fn(&ModRow) -> bool) -> Option<bool> {
        rows.iter().find(|r| pred(r)).map(|r| r.enabled)
    }

    #[test]
    fn four_socket_coat_prices_on_sockets_alone() {
        // Real twice-corrupted Corsair: 4 sockets > body-armour cap 3.
        let (it, rows) = default_rows("twice-corrupted-corsair");
        assert!(has_extra_sockets(&it));
        assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Sockets)), Some(true));
        assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Evasion)), Some(false));
        assert_eq!(on(&rows, |r| r.stat_id.as_deref() == Some("pseudo.pseudo_total_elemental_resistance")), Some(false));
        let ticked: Vec<_> = rows.iter().filter(|r| r.enabled).map(|r| r.text.as_str()).collect();
        assert_eq!(ticked, vec!["Sockets: 4"]);
    }

    #[test]
    fn three_socket_coat_keeps_its_body_rows() {
        // Real original Corsair: 3 sockets = premium tier, not extra.
        let (_, rows) = default_rows("armageddon-ward-corsair");
        assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Sockets)), Some(true));
        assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Evasion)), Some(true));
        assert_eq!(on(&rows, |r| r.stat_id.as_deref() == Some("pseudo.pseudo_total_elemental_resistance")), Some(true));
    }

    #[test]
    fn unknown_cap_weapon_keeps_dps_and_corrupted_rule() {
        // Real corrupted Rune Chant quarterstaff (2 sockets): 2 is normal
        // for a two-hander, so Sockets starts OFF (corrupted or not), DPS ON.
        let (it, rows) = default_rows("weapon");
        assert!(!has_extra_sockets(&it));
        assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Sockets)), Some(false));
        assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Dps)), Some(true));
        assert_eq!(socket_tiers("Quarterstaves"), Some(SocketTiers { normal: 2, uncorrupted_max: 3 }));
        // Untiered classes keep the corrupted rule.
        assert_eq!(socket_tiers("Staves"), None);
        assert_eq!(socket_tiers("Rings"), Some(SocketTiers { normal: 1, uncorrupted_max: 1 }));
    }

    /// Swap the fixture's class and socket line, keeping everything else.
    fn variant(f: &str, class: &str, sockets: usize) -> (ParsedItem, Vec<ModRow>) {
        let t = String::from_utf8_lossy(&std::fs::read(format!("test-items/{f}.txt")).unwrap()).into_owned();
        let line = |l: &str| l.starts_with("Sockets:");
        let s: Vec<String> = t.lines().map(|l| {
            if line(l) { format!("Sockets: {}", vec!["S"; sockets].join(" ")) }
            else if l.starts_with("Item Class:") { format!("Item Class: {class}") }
            else { l.to_string() }
        }).collect();
        let it = parse_item_text(&s.join("\n")).unwrap();
        let mut rows = property_rows(&it);
        rows.extend(pseudo_rows(&it));
        sockets_carry_search(&it, &mut rows);
        (it, rows)
    }

    #[test]
    fn small_slots_weigh_one_two_three() {
        // Gloves (1 normal, 2 a premium, 3 only by corruption).
        for (n, sockets_on, extra) in [(1, false, false), (2, true, false), (3, true, true)] {
            let (it, rows) = variant("twice-corrupted-corsair", "Gloves", n);
            assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Sockets)), Some(sockets_on), "{n} sockets");
            assert_eq!(has_extra_sockets(&it), extra, "{n} sockets");
            // Premium keeps the body rows; corruption-only drops them.
            assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Evasion)), Some(!extra), "{n} sockets");
        }
    }

    #[test]
    fn two_handers_weigh_two_three_four_and_keep_dps() {
        for (n, sockets_on, extra) in [(2, false, false), (3, true, false), (4, true, true)] {
            let (it, rows) = variant("weapon", "Quarterstaves", n);
            assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Sockets)), Some(sockets_on), "{n} sockets");
            assert_eq!(has_extra_sockets(&it), extra, "{n} sockets");
            // DPS is a weapon's value: it stays ON even when sockets carry.
            assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Dps)), Some(true), "{n} sockets");
        }
    }

    #[test]
    fn five_socket_exceptional_just_works() {
        // Twice-corrupted Exceptional body armour: never seen, but possible.
        let (it, rows) = variant("twice-corrupted-corsair", "Body Armours", 5);
        assert!(has_extra_sockets(&it));
        let s = rows.iter().find(|r| r.prop == Some(PropKey::Sockets)).unwrap();
        assert_eq!((s.enabled, s.min_filter, s.text.as_str()), (true, Some(5.0), "Sockets: 5"));
        // Two-socket chest: normal, ignored.
        let (_, rows) = variant("twice-corrupted-corsair", "Body Armours", 2);
        assert_eq!(on(&rows, |r| r.prop == Some(PropKey::Sockets)), Some(false));
    }
}

#[cfg(test)]
mod special_jewellery_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    fn ui_of(f: &str) -> ItemUi {
        let t = std::fs::read_to_string(format!("test-items/{f}.txt")).unwrap();
        let cat = crate::stat_map::Catalog::load_default().expect("stats catalog");
        ItemUi::build(&parse_item_text(&t).unwrap(), &cat)
    }

    /// Traps, a class new in 1.0: a rare one searches "any trap", every
    /// mod is recognised, and its level-less granted skill is no filter.
    #[test]
    fn a_real_rare_trap_searches_any_trap() {
        let ui = ui_of("trap-rare");
        assert_eq!(ui.item_class, "Traps");
        assert_eq!(search_scope(&ui, RelaxRung::UserFilters), (None, Some("weapon.trap".into())));
        assert_eq!(ui.rows.iter().filter(|r| r.kind != ModKind::Info && r.prop.is_none() && r.stat_id.is_none()).count(), 0);
        // DPS rows on. By hand: phys 16 × 1.8 = 28.8
        // × (100+45+20)/145 = 32.8; lightning 4.5 × 1.8 = 8.1; total 40.9.
        let t = std::fs::read_to_string("test-items/trap-rare.txt").unwrap();
        assert_eq!(weapon_dps_q20(&parse_item_text(&t).unwrap()), Some((40.9, 32.8, 8.1)));
        for r in ui.rows.iter().filter(|r| r.prop.is_some()) {
            let dps = matches!(r.prop, Some(PropKey::Dps | PropKey::Pdps | PropKey::Edps));
            assert_eq!(r.enabled, dps, "{:?}: attack speed, crit and sockets start unticked", r.prop);
        }
    }

    /// A class GGG adds later finds its category from GGG's own list, as
    /// Traps would have; anything unclear stays on its exact base.
    #[test]
    fn a_class_we_have_never_seen_finds_its_category() {
        let body = std::fs::read_to_string("test-data/trade-filters-1.0.json").unwrap();
        let types = crate::lists::parse_types(&body).unwrap();
        for (class, want) in [
            ("Traps", Some("weapon.trap")),
            ("Claws", Some("weapon.claw")),
            ("Staves", Some("weapon.staff")),
            ("Gloves", Some("armour.gloves")),
            // Priced by name, never by category.
            ("Skill Gems", None),
            ("Waystones", None),
            // No such category, and no "Any …" heading by accident.
            ("Moon Gauntlets", None),
            ("Weapons", None),
            ("", None),
        ] {
            assert_eq!(match_new_class(class, &types).as_deref(), want, "'{class}'");
        }
        // Two categories with the same name: unclear, so no match.
        let twice = [("weapon.a".to_string(), "Trap".to_string()), ("weapon.b".to_string(), "Trap".to_string())];
        assert_eq!(match_new_class("Traps", &twice), None);
        // Our own category table always wins over the list.
        assert_eq!(category_for("Waystones"), None);
        assert_eq!(category_for("Quarterstaves").as_deref(), Some("weapon.warstaff"));
    }

    /// The first real dagger (1.0 launch day): a white one searches its
    /// exact base; a rare one, with the same class line, searches daggers.
    #[test]
    fn a_real_dagger_paste_reaches_the_dagger_category() {
        let mut ui = ui_of("dagger-normal");
        assert_eq!(ui.item_class, "Daggers");
        assert_eq!(search_scope(&ui, RelaxRung::UserFilters), (Some("Glass Shank".into()), None));
        ui.rarity = "Rare".into();
        assert_eq!(search_scope(&ui, RelaxRung::UserFilters), (None, Some("weapon.dagger".into())));
    }

    /// White bases with quality. The names are GGG's own (live listings);
    /// the copy's layout follows our other
    /// real copies until one of these is captured in game.
    #[test]
    fn white_bases_with_quality_search_their_real_base() {
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        let build = |name: &str, rarity: &str, quality: &str| {
            let t = format!("Item Class: Body Armours\nRarity: {rarity}\n{name}\n--------\n{quality}Energy Shield: 180\n--------\nSockets: S S S \n--------\nItem Level: 82\n");
            ItemUi::build(&parse_item_text(&t).unwrap(), &cat)
        };
        let quality = |ui: &ItemUi| ui.user_spec_props().iter().find(|p| p.id == "quality").map(|p| p.min);

        let special = build("Exceptional Arcane Raiment", "Normal", "Quality: +27% (augmented)\n");
        assert_eq!(search_scope(&special, RelaxRung::UserFilters), (Some("Arcane Raiment".into()), None));
        assert_eq!(quality(&special), Some(Some(27.0)), "ticked, exact, never loosened");
        assert!(special.user_spec_props().iter().any(|p| p.id == "total_augment_sockets" && p.min == Some(3.0)));
        // An extra socket alone also makes a base Exceptional.
        let sockets_only = build("Exceptional Arcane Raiment", "Normal", "");
        assert_eq!((sockets_only.base_type.as_str(), quality(&sockets_only)), ("Arcane Raiment", None));
        // Ordinary quality: the right base, no quality row.
        for q in ["8", "20"] {
            let plain = build("Superior Arcane Raiment", "Normal", &format!("Quality: +{q}% (augmented)\n"));
            assert_eq!((plain.base_type.as_str(), quality(&plain)), ("Arcane Raiment", None), "{q}%");
            assert!(plain.rows.iter().all(|r| r.prop != Some(PropKey::Quality)));
        }
        // Only white bases get the row.
        let magic = build("Arcane Raiment", "Magic", "Quality: +25% (augmented)\n");
        assert_eq!(quality(&magic), None);
    }

    /// GGG also lists some granted skills without a level, under explicit.*
    /// ("Grants Skill: Heart of Ice"). An item's "Level 11 Heart of Ice" must
    /// use the entry that has the level (real capture 2026-12-16).
    #[test]
    fn granted_skill_uses_the_entry_with_the_level() {
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        let raw = std::fs::read("test-items/sceptre-rare-cannot-use.txt").unwrap();
        let item = parse_item_text(&crate::item_text::decode_clipboard(&raw)).unwrap();
        let ui = ItemUi::build(&item, &cat);
        let row = ui.rows.iter().find(|r| r.text.contains("Heart of Ice")).unwrap();
        assert_eq!((row.stat_id.as_deref(), row.enabled, row.min_filter), (Some("skill.heart_of_ice"), true, Some(9.0)));
    }

    #[test]
    fn granted_skill_is_ticked_and_seeded_ten_percent_lower() {
        // Real white Lament Amulet, level 19 Defiance Banner.
        let ui = ui_of("lament-amulet-defiance-banner-19");
        let skill = ui.rows.iter().find(|r| r.text.starts_with("Grants Skill")).unwrap();
        assert_eq!(skill.stat_id.as_deref(), Some("skill.defiance_banner_reservation"));
        assert!(skill.enabled);
        assert_eq!(skill.min_filter, Some(17.0), "19 x 0.9 = 17.1 -> 17, even on a white item");
        // Level 14 Lingering Illusion: 12.6 -> 12.
        let ui = ui_of("lament-amulet-lingering-illusion-14");
        let skill = ui.rows.iter().find(|r| r.text.starts_with("Grants Skill")).unwrap();
        assert_eq!((skill.enabled, skill.min_filter), (true, Some(12.0)));
        // The affix-limit implicit stays OFF (2026-11-16).
        let affix = ui.rows.iter().find(|r| r.text.contains("Prefix Modifier")).unwrap();
        assert!(!affix.enabled);
        // It reaches the search payload.
        assert!(ui.user_spec_stats().iter().any(|s| s.id == "skill.lingering_illusion" && s.min == Some(12.0)));
    }

    #[test]
    fn special_bases_keep_their_exact_base_when_rare() {
        let mk = |base: &str, class: &str| ItemUi {
            name: "x".into(), base_type: base.into(), rarity: "Rare".into(), item_class: class.into(), rows: vec![], facts: Default::default() };
        for (base, class) in [("Grasping Ring", "Rings"), ("Lament Amulet", "Amulets"), ("Corona Amulet", "Amulets")] {
            assert_eq!(search_scope(&mk(base, class), RelaxRung::UserFilters), (Some(base.to_string()), None), "{base}");
        }
        // Ordinary and affix-limit bases still search the category.
        for (base, class, cat) in [("Prismatic Ring", "Rings", "accessory.ring"), ("Penumbra Ring", "Rings", "accessory.ring"), ("Unset Ring", "Rings", "accessory.ring"), ("Breach Ring", "Rings", "accessory.ring"), ("Gold Amulet", "Amulets", "accessory.amulet")] {
            assert_eq!(search_scope(&mk(base, class), RelaxRung::UserFilters), (None, Some(cat.to_string())), "{base}");
        }
    }

    #[test]
    fn captured_classes_search_the_right_scope() {
        // Real copies from the 2026-11-17 capture batch.
        let cat = |c: &str| (None, Some(c.to_string()));
        let exact = |b: &str| (Some(b.to_string()), None);
        for (f, want) in [
            // Rares now search "any of this kind".
            ("staff-rare-corrupted", cat("weapon.staff")),
            ("focus-rare", cat("armour.focus")),
            ("buckler-rare", cat("armour.buckler")),
            ("jewel-rare-emerald", cat("jewel")),
            ("jewel-rare-diamond", cat("jewel")),
            // Time-Lost: every Time-Lost jewel, any colour (2026-11-18).
            ("jewel-time-lost-sapphire", cat("jewel")),
            // Magic and unique keep their base, as always.
            ("life-flask-magic", exact("Ultimate Life Flask")),
            ("charm-unique-valakos-roar", exact("Topaz Charm")),
            ("relic-magic-tapestry", exact("Tapestry Relic")),
            // No arm on purpose: the tier and the tablet's kind stay.
            ("waystone-rare-t16-corrupted", exact("Waystone (Tier 16)")),
            ("tablet-rare-irradiated", exact("Irradiated Tablet")),
        ] {
            assert_eq!(search_scope(&ui_of(f), RelaxRung::UserFilters), want, "{f}");
        }
        // Why "any jewel" still means "any Time-Lost" once a mod is ticked:
        // every Time-Lost mod maps to a radius stat, and no ordinary jewel
        // mod does.
        let radius = |r: &ModRow| r.text.contains("in Radius also grant") && r.stat_id.is_some();
        let tl = ui_of("jewel-time-lost-sapphire");
        let tl_mods: Vec<_> = tl.rows.iter().filter(|r| r.stat_id.as_deref().is_some_and(|s| s.starts_with("explicit."))).collect();
        assert_eq!(tl_mods.len(), 4);
        assert!(tl_mods.iter().all(|r| radius(r)));
        for f in ["jewel-rare-emerald", "jewel-rare-diamond"] {
            assert!(!ui_of(f).rows.iter().any(|r| radius(r)), "{f}");
        }
    }

    #[test]
    fn waystone_top_lines_become_map_filter_rows() {
        // Real rare T15 (2026-11-18): Item Rarity +13%, Pack Size +14%,
        // Monster Rarity +41%, Monster Effectiveness +13%, Drop Chance +80%,
        // Revives 0.
        let ui = ui_of("waystone-rare-t15");
        let row = |k| ui.rows.iter().find(|r| r.prop == Some(k)).unwrap_or_else(|| panic!("{k:?}"));
        // ON, seeded 10% under, whole percents.
        assert_eq!((row(PropKey::MapIir).enabled, row(PropKey::MapIir).min_filter), (true, Some(11.0)));
        assert_eq!((row(PropKey::MapPackSize).enabled, row(PropKey::MapPackSize).min_filter), (true, Some(12.0)));
        assert_eq!((row(PropKey::MapDropChance).enabled, row(PropKey::MapDropChance).min_filter), (true, Some(72.0)));
        // OFF: these cut both ways.
        for k in [PropKey::MapRareMonsters, PropKey::MapEffectiveness, PropKey::MapRevives] {
            assert!(!row(k).enabled, "{k:?}");
        }
        assert_eq!(row(PropKey::MapIir).text, "Item Rarity: +13%");
        // No top line is left behind as an "unmapped" mod.
        assert!(!ui.rows.iter().any(|r| r.prop.is_none() && r.text.contains("Pack Size")));
        // Exact base keeps the tier.
        assert_eq!(search_scope(&ui, RelaxRung::UserFilters), (Some("Waystone (Tier 15)".into()), None));

        // The API search carries them in map_filters…
        let spec = crate::trade::SearchSpec {
            status: crate::trade::SEARCH_STATUS,
            league: "Standard".into(), name: None, item_type: Some(ui.base_type.clone()),
            rarity: rarity_filter(&ui.rarity), category: None,
            stats: stats_at_rung(&ui, RelaxRung::UserFilters), props: props_at_rung(&ui, RelaxRung::UserFilters),
        };
        let q = crate::trade::build_query(&spec);
        let mf = &q["query"]["filters"]["map_filters"]["filters"];
        assert_eq!((mf["map_iir"]["min"].as_f64(), mf["map_packsize"]["min"].as_f64(), mf["map_bonus"]["min"].as_f64()), (Some(11.0), Some(12.0), Some(72.0)));
        assert!(q["query"]["filters"].get("equipment_filters").is_none());
        // …and so does the Open-on-Trade link.
        let url = site_url("Standard", &ui);
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(url.rsplit('/').next().unwrap()).unwrap();
        let mut json = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut json).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        // (The link payload has no "query" wrapper; same as the other link tests.)
        assert_eq!(v["filters"]["map_filters"]["filters"]["map_packsize"]["min"].as_f64(), Some(12.0));

        // The other real waystones: magic keeps its tier through the magic
        // name; corrupted rare and the four-mod rare get the same rows.
        let m = ui_of("waystone-magic-t6");
        assert_eq!(m.base_type, "Waystone (Tier 6)");
        assert!(m.rows.iter().any(|r| r.prop == Some(PropKey::MapPackSize) && r.min_filter == Some(8.0)));
        for f in ["waystone-rare-t16-corrupted", "waystone-rare-t15-four-mods"] {
            assert_eq!(ui_of(f).rows.iter().filter(|r| r.prop.is_some() && r.enabled).count(), 3, "{f}");
        }
    }

    #[test]
    fn f10_leftovers_and_flavour_text_on_real_items() {
        let parse = |f: &str| parse_item_text(&std::fs::read_to_string(format!("test-items/{f}.txt")).unwrap()).unwrap();
        // 1. " - Unscalable Value" is trimmed, and the line still maps.
        let ui = ui_of("crossbow-rare-trarthan-cannon");
        let r = ui.rows.iter().find(|r| r.text.starts_with("Cannot load")).unwrap();
        assert_eq!(r.text, "Cannot load or fire Ammunition");
        assert!(r.stat_id.is_some());
        assert!(!ui_of("waystone-rare-t15").rows.iter().any(|r| r.text.contains("Unscalable")));
        // 2. Level-less granted skills are information: never ticked, never
        // "unmapped". Levelled ones keep their ticked row.
        for (f, skill) in [("hybrid-damage-spear", "Spear Throw"), ("shield-rare", "Raise Shield"), ("buckler-rare", "Parry")] {
            let ui = ui_of(f);
            let r = ui.rows.iter().find(|r| r.text.ends_with(skill)).unwrap_or_else(|| panic!("{f}"));
            assert_eq!(r.kind, ModKind::Info, "{f}");
            assert!(!r.enabled && r.stat_id.is_none(), "{f}");
        }
        assert_eq!(ui_of("hybrid-damage-spear").unmapped(), 0);
        let banner = ui_of("lament-amulet-defiance-banner-19");
        assert!(banner.rows.iter().any(|r| r.text.starts_with("Grants Skill: Level 19") && r.enabled));
        // 3. Flavour text is not read as mods (unique Ritual tablet); a
        // gem's unlabelled effect lines still show as information.
        let tablet = parse("tablet-unique-freedom-of-faith");
        assert!(!tablet.mods.iter().any(|m| m.text.contains("darkness")));
        assert_eq!(tablet.mods.len(), 3, "implicit + two unique mods");
        let gem = ui_of("spell-gem-mana-tempest");
        assert!(gem.rows.iter().any(|r| r.kind == ModKind::Info && r.text.starts_with("Cooldown does not recover")));
    }

    #[test]
    fn value_mods_start_ticked_on_real_items() {
        // The value-mod list (2026-11-18), real copies.
        let on = |f: &str| -> Vec<String> {
            ui_of(f).rows.iter()
                .filter(|r| r.enabled && r.prop.is_none() && r.stat_id.as_deref().is_some_and(|s| s.starts_with("explicit.")))
                .map(|r| r.text.clone()).collect()
        };
        assert_eq!(on("boots-rare"), vec!["20% increased Movement Speed"]);
        assert_eq!(on("focus-rare"), vec!["21(21-24)% increased Cast Speed"]);
        assert_eq!(on("hybrid-damage-spear"), vec!["+2 to Level of all Projectile Skills"]);
        assert_eq!(on("weapon"), vec!["+4 to Level of all Melee Skills"]);
        assert_eq!(on("wand-rare").len(), 2, "spell damage + lightning spell levels");
        assert_eq!(on("staff-rare-corrupted").len(), 3, "spell damage, cold spell levels, cast speed");
        // Seeds are the usual loose 10% under: 20% movement speed -> 18.
        let b = ui_of("boots-rare");
        assert_eq!(b.rows.iter().find(|r| r.text.contains("Movement Speed")).unwrap().min_filter, Some(18.0));
        // Uniques keep their name search untouched (real unique wand);
        // no value mods on these real rares.
        assert!(on("low-quality").is_empty());
        for f in ["gloves-rare", "ring", "belt-rare", "jewel-rare-emerald", "waystone-rare-t15"] {
            assert!(on(f).is_empty(), "{f}");
        }
        // The class gate: attack speed counts on gloves, not on boots.
        assert!(is_value_mod("Gloves", ATTACK_SPEED) && !is_value_mod("Boots", ATTACK_SPEED));
        assert!(is_value_mod("Amulets", LEVELS_MINION) && !is_value_mod("Rings", LEVELS_MINION));
    }

    #[test]
    fn total_life_row_matches_the_trade_sites_sum() {
        let life = |ui: &ItemUi| ui.rows.iter().find(|r| r.stat_id.as_deref() == Some("pseudo.pseudo_total_life")).cloned();
        // Real gloves: +25 (hybrid) + +50 = 75, ON, seed 67.5 -> 67.
        let r = life(&ui_of("gloves-rare")).expect("gloves");
        assert_eq!((r.value, r.enabled, r.min_filter), (Some(75.0), true, Some(67.0)));
        assert_eq!(r.text, "+75 total maximum Life");
        // Real ring: +106 life, no Strength.
        assert_eq!(life(&ui_of("ring")).unwrap().value, Some(106.0));
        // Strength counts 2 life per point (live probe 2026-11-18): the real
        // belt has no life mod, so no row even though Strength-free.
        assert!(life(&ui_of("belt-rare")).is_none());
        let it = |mods: &[(&str, f64)]| {
            let mut i = parse_item_text("Item Class: Rings\nRarity: Rare\nX\nGold Ring\n--------\nItem Level: 80\n").unwrap();
            i.mods = mods.iter().map(|(t, v)| crate::item_parse::ParsedMod { text: (*t).into(), value: Some(*v), min: None, max: None,
                kind: crate::item_parse::ModKind::Prefix, tier: None, tags: vec![], braced: true }).collect();
            i
        };
        assert_eq!(life_total(&it(&[("+62 to maximum Life", 62.0), ("+19 to Strength", 19.0)])), Some(100.0));
        assert_eq!(life_total(&it(&[("+40 to maximum Life", 40.0), ("+30 to Strength", 30.0)])), Some(100.0));
        assert_eq!(life_total(&it(&[("+30 to Strength", 30.0)])), None, "Strength alone: no life search");
        // "+ to all Attributes" is left out on purpose (2026-11-18).
        assert_eq!(life_total(&it(&[("+60 to maximum Life", 60.0), ("+24 to all Attributes", 24.0)])), Some(60.0));
        assert_eq!(life_total(&it(&[("Minions have +40 to maximum Life", 40.0)])), None);
        // Real Crest Shield (GGG's shield split, 2026-12-29: "missing
        // total life"): +138 life + 2 x 23 Strength = 184, ON.
        let crest = ui_of("shield-crest-rare");
        let r = life(&crest).expect("crest shield");
        assert_eq!((r.value, r.enabled), (Some(184.0), true));
        assert_eq!(category_option("Crest Shields"), Some("armour.crestshield"));
        assert_eq!(socket_tiers("Crest Shields").map(|t| (t.normal, t.uncorrupted_max)), Some((1, 2)));
        // Weapons never get the row (real talisman / staff).
        assert!(life(&ui_of("talisman")).is_none());
        // Twice-corrupted 4-socket coat: sockets carry, life steps aside.
        let coat = ui_of("twice-corrupted-corsair");
        let r = life(&coat).unwrap();
        assert_eq!(r.value, Some(215.0));
        assert!(!r.enabled, "sockets carry the search");
        // It reaches the search as a real stat.
        // 106 x 0.9 = 95.4, rounded down on the 10-step used above 100 -> 90
        // (same loose-seed rule as every summed row).
        assert!(ui_of("ring").user_spec_stats().iter().any(|s| s.id == "pseudo.pseudo_total_life" && s.min == Some(90.0)));
    }

    #[test]
    fn unique_charm_searches_its_name_with_nothing_ticked() {
        // Real Valako's Roar: the base's "+25% to Lightning Resistance"
        // must not grow a total-resistance row (2026-11-18).
        let ui = ui_of("charm-unique-valakos-roar");
        assert!(!ui.rows.iter().any(|r| r.stat_id.as_deref() == Some("pseudo.pseudo_total_elemental_resistance")));
        assert_eq!(ui.mapped_enabled(), 0, "nothing ticked: name + base search");
        assert_eq!(search_scope(&ui, RelaxRung::UserFilters), (Some("Topaz Charm".into()), None));
    }

    #[test]
    fn sceptre_spirit_row_is_ticked_and_seeded() {
        // Real copies: Wrath Star (Spirit 201, augmented) and Skull
        // Breaker (Spirit 100). Design choice 2026-11-18.
        for (f, spirit, seed) in [("sceptre-rare-spirit-201", 201.0, 180.0), ("sceptre-rare", 100.0, 90.0)] {
            let ui = ui_of(f);
            let r = ui.rows.iter().find(|r| r.prop == Some(PropKey::Spirit)).expect(f);
            assert_eq!(r.value, Some(spirit), "{f}");
            assert!(r.enabled, "{f}: Spirit starts ticked");
            assert_eq!((r.min_filter, r.max_filter), (Some(seed), None), "{f}");
            // It reaches the API search (the deep link shares the same
            // property path as Energy Shield, equipment_filters).
            assert!(props_at_rung(&ui, RelaxRung::UserFilters).iter().any(|p| p.id == "spirit" && p.min == Some(seed)), "{f}");
        }
        // The Spirit line is a property, never a mod.
        let ui = ui_of("sceptre-rare-spirit-201");
        assert!(!ui.rows.iter().any(|r| r.prop.is_none() && r.text.starts_with("Spirit:")));
        // Items without a Spirit line get no row.
        assert!(!ui_of("crossbow-rare").rows.iter().any(|r| r.prop == Some(PropKey::Spirit)));
    }

    #[test]
    fn grenade_launcher_searches_only_launchers() {
        // Real rare Trarthan Cannon (Design choice 2026-11-18): priced
        // against other Cannons, never "any crossbow".
        let ui = ui_of("crossbow-rare-trarthan-cannon");
        for rung in [RelaxRung::UserFilters, RelaxRung::BoundsDropped, RelaxRung::BaseTypeOnly] {
            assert_eq!(search_scope(&ui, rung), (Some("Trarthan Cannon".into()), None), "{rung:?}");
        }
        // Better and worse launchers: the damage rows still carry the search.
        let on = |p| ui.rows.iter().any(|r| r.prop == Some(p) && r.enabled);
        assert!(on(PropKey::Dps) && on(PropKey::Pdps));
        // A normal rare crossbow still searches the whole category.
        let twin = ui_of("crossbow-rare");
        assert_eq!(search_scope(&twin, RelaxRung::UserFilters), (None, Some("weapon.crossbow".into())));
    }

    #[test]
    fn plural_affix_limit_lines_now_match() {
        use crate::item_parse::{ModKind, ParsedMod};
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        for (t, id) in [("+2 Prefix Modifiers allowed", "implicit.stat_3182714256"), ("-2 Suffix Modifiers allowed", "implicit.stat_718638445")] {
            let m = ParsedMod { text: t.into(), value: None, min: None, max: None, kind: ModKind::Implicit, tier: None, tags: vec![], braced: true };
            assert_eq!(cat.find_match(&m).map(|e| e.id.as_str()), Some(id), "{t}");
        }
    }
}

#[cfg(test)]
mod site_disabled_toggle_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    fn decode(url: &str) -> serde_json::Value {
        let hash = url.rsplit('/').next().unwrap();
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
        let mut rdr = flate2::read::GzDecoder::new(&bytes[..]);
        let mut json = String::new();
        std::io::Read::read_to_string(&mut rdr, &mut json).unwrap();
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn unticked_mods_ride_along_disabled() {
        // Real ring paste: every explicit starts OFF, so every mapped mod
        // ships disabled (with its seed); none of them filter.
        let t = std::fs::read_to_string("test-items/ring.txt").unwrap();
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        let mut ui = ItemUi::build(&parse_item_text(&t).unwrap(), &cat);
        let v = decode(&site_url("Standard", &ui));
        let filters = v["stats"][0]["filters"].as_array().unwrap().clone();
        let mapped = ui.rows.iter().filter(|r| r.stat_id.is_some() && r.prop.is_none() && !r.kind.never_a_filter()).count();
        assert_eq!(filters.len(), mapped, "every mapped mod ships");
        // The pseudo total-res row is ON: no disabled flag.
        let res = filters.iter().find(|f| f["id"] == "pseudo.pseudo_total_elemental_resistance").unwrap();
        assert!(res.get("disabled").is_none());
        // A life mod is OFF: shipped disabled, value prefilled.
        // (The individual mod, not the ON "total maximum Life" summary row.)
        let life_id = ui.rows.iter().find(|r| r.text.contains("to maximum Life")).unwrap().stat_id.clone().unwrap();
        let life = filters.iter().find(|f| f["id"] == life_id.as_str()).unwrap();
        assert_eq!(life["disabled"], true);
        assert!(life["value"]["min"].as_f64().is_some());
        // Tick it: the flag goes away.
        for r in ui.rows.iter_mut().filter(|r| r.stat_id.as_deref() == Some(life_id.as_str())) { r.enabled = true; }
        let v = decode(&site_url("Standard", &ui));
        let life = v["stats"][0]["filters"].as_array().unwrap().iter().find(|f| f["id"] == life_id.as_str()).unwrap().clone();
        assert!(life.get("disabled").is_none());
    }
}

#[cfg(test)]
mod skill_gem_tests {
    use super::*;
    use crate::item_parse::parse_item_text;

    fn gem(file: &str) -> ItemUi {
        let t = std::fs::read_to_string(format!("test-items/{file}.txt")).unwrap();
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        ItemUi::build(&parse_item_text(&t).unwrap(), &cat)
    }

    fn prop(id: &'static str, v: f64) -> PropFilter {
        PropFilter { id, min: Some(v), max: None }
    }

    #[test]
    fn level_quality_sockets_exact_and_on() {
        // 20/20 five-socket Whirling Assault (real paste).
        let ui = gem("high-level-skill-gem");
        assert_eq!(ui.base_type, "Whirling Assault");
        assert_eq!(
            ui.user_spec_props(),
            vec![prop("gem_level", 20.0), prop("quality", 20.0), prop("gem_sockets", 5.0)]
        );
        // Effect lines are information only: never filters, never "unmapped".
        // All four, straight from the copy (the parser used to drop "more").
        let fx: Vec<&str> = ui.rows.iter().filter(|r| r.kind == ModKind::Info).map(|r| r.text.as_str()).collect();
        assert_eq!(fx, vec![
            "+1 second to Total Attack Time",
            "20% increased Attack Speed",
            "+1.4 metres to Melee Strike Range",
            "20% more Area of Effect",
        ]);
        assert!(ui.user_spec_stats().is_empty());
        assert_eq!(ui.unmapped(), 0);
    }

    #[test]
    fn any_gem_class_gets_the_gem_setup() {
        // Spirit gems copy under another class; rarity Gem is what counts.
        let t = "Item Class: Spirit Gems\nRarity: Gem\nBlasphemy\n--------\nAura, Persistent\nLevel: 18\n--------\nSockets: G G\n--------\nTurn socketed Curse skills into vile Auras.\n--------\nReserves 60 Spirit per socketed Curse\n--------\nSkills can be managed in the Skills Panel.\n";
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        let ui = ItemUi::build(&parse_item_text(t).unwrap(), &cat);
        assert_eq!(ui.user_spec_props(), vec![prop("gem_level", 18.0), prop("gem_sockets", 2.0)]);
        assert_eq!(ui.unmapped(), 0);
    }

    #[test]
    fn real_spirit_gem_blasphemy() {
        // Real paste (2026-11-16), a meta spirit gem: 18/20, five
        // sockets; effects split under "Buff"/"Curses" headings; the
        // closing line is "Place one or more Skill Gems…".
        let ui = gem("spirit-gem-blasphemy");
        assert_eq!(ui.base_type, "Blasphemy");
        assert_eq!(
            ui.user_spec_props(),
            vec![prop("gem_level", 18.0), prop("quality", 20.0), prop("gem_sockets", 5.0)]
        );
        let fx: Vec<&str> = ui.rows.iter().filter(|r| r.kind == ModKind::Info).map(|r| r.text.as_str()).collect();
        assert_eq!(fx, vec![
            "Socketed Curse Skills apply in an Aura around you",
            "10% increased Reservation Efficiency",
            "Reserves 60 Spirit per socketed Curse",
            "Supported Curses have 42% less Magnitudes",
            "Socketed Skills have +1 metres to base radius",
        ]);
        assert_eq!(ui.unmapped(), 0);
    }

    #[test]
    fn low_level_gems_search_their_level_too() {
        // 2026-11-16: below 19 still searches "the gem at that
        // level" (first-month value) — replaces EE2's hide-below-19.
        let ui = gem("flicker-strike-14");
        assert_eq!(ui.user_spec_props(), vec![prop("gem_level", 14.0), prop("gem_sockets", 3.0)]);
    }

    #[test]
    fn corrupted_gem_uses_its_outcome_and_sends_no_corrupted_filter() {
        // Real corrupted paste: "Level: 14 (augmented)" = 13 from the gem
        // +1 from corruption; it lost a socket (2). The totals are searched;
        // the level-breakdown lines are not shown as effects.
        let ui = gem("flicker-strike-14-corrupted");
        assert_eq!(ui.user_spec_props(), vec![prop("gem_level", 14.0), prop("gem_sockets", 2.0)]);
        assert!(!ui.rows.iter().any(|r| r.text.contains("Level from")));
        // Self-healing effect list: BOTH effect lines, read from the copy.
        let fx: Vec<&str> = ui.rows.iter().filter(|r| r.kind == ModKind::Info).map(|r| r.text.as_str()).collect();
        assert_eq!(fx, vec![
            "Teleports and Strikes 2 additional times per Power Charge, with 285% more Attack Speed",
            "You cannot gain Power Charges while using this Skill",
        ]);
        let spec = crate::trade::SearchSpec {
            status: crate::trade::SEARCH_STATUS,
            league: "Standard".into(),
            name: None,
            item_type: Some(ui.base_type.clone()),
            category: None,
            rarity: rarity_filter(&ui.rarity),
            stats: ui.user_spec_stats(),
            props: ui.user_spec_props(),
        };
        let q = crate::trade::build_query(&spec);
        let f = &q["query"]["filters"];
        assert_eq!(f["misc_filters"]["filters"]["gem_level"]["min"], 14.0);
        assert_eq!(f["misc_filters"]["filters"]["gem_sockets"]["min"], 2.0);
        assert!(f["misc_filters"]["filters"].get("corrupted").is_none(), "Corrupted = Any");
        assert!(f.get("type_filters").is_none(), "no rarity for gems, no quality at 0%");
        assert!(f.get("equipment_filters").is_none());
    }

    #[test]
    fn deep_link_carries_the_gem_filters() {
        let ui = gem("high-level-skill-gem");
        let url = site_url("Standard", &ui);
        let hash = url.rsplit('/').next().unwrap();
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(hash).unwrap();
        let mut json = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut json).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["type"], "Whirling Assault");
        assert_eq!(v["filters"]["misc_filters"]["filters"]["gem_sockets"]["min"], 5.0);
        assert_eq!(v["filters"]["type_filters"]["filters"]["quality"]["min"], 20.0);
        assert!(v["filters"]["type_filters"]["filters"].get("rarity").is_none());
    }
}

#[cfg(test)]
mod no_seller_names_tests {
    use super::*;

    /// 2026-11-18: seller names are never shown or kept. One
    /// seller's listings still fold into one row (×N), cheapest kept.
    #[test]
    fn seller_names_never_leave_the_listing_fold() {
        let l = |acct: &str, amount: f64| -> Listing {
            serde_json::from_str(&format!(
                r#"{{"listing":{{"price":{{"type":"~price","currency":"exalted","amount":{amount}}},"account":{{"name":"{acct}"}}}}}}"#
            ))
            .unwrap()
        };
        // GGG sends listings cheapest first.
        let listings = vec![l("SomeSeller#1234", 3.0), l("Other#9", 4.0), l("SomeSeller#1234", 5.0)];
        let rows = process_listings(&listings, &Rates::default());
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].amount, rows[0].seller_count), (3.0, 2), "folded, cheapest kept");
        // Ten different sellers: all ten rows show.
        let many: Vec<Listing> = (0..12).map(|i| l(&format!("S{i}"), i as f64 + 1.0)).collect();
        assert_eq!(process_listings(&many, &Rates::default()).len(), MAX_ROWS);
        let shown = format!("{rows:?} {}", listings[0].summary());
        assert!(!shown.contains("SomeSeller") && !shown.contains("Other#9"), "{shown}");
    }
}

#[cfg(test)]
mod reduced_mod_tests {
    use super::*;

    /// 2026-11-18: "reduced" mods map, searched as their
    /// "increased" twin with the sign flipped. Live probe: max −18 on explicit.stat_3639275092
    /// returned only gloves with 18%+ REDUCED Attribute Requirements.
    #[test]
    fn reduced_attribute_requirements_search_as_a_negative_maximum() {
        let text = std::fs::read_to_string("test-items/gloves-rare.txt").unwrap();
        let item = crate::item_parse::parse_item_text(&text).unwrap();
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        let mut ui = ItemUi::build(&item, &cat);
        let i = ui.rows.iter().position(|r| r.text.contains("reduced Attribute Requirements")).expect("row");
        let r = &ui.rows[i];
        assert_eq!(r.stat_id.as_deref(), Some("explicit.stat_3639275092"));
        assert!(r.negated);
        assert!(!r.enabled, "explicit mods start unticked");
        assert_eq!(r.min_filter, Some(18.0), "the player sees 'at least 18% reduced' (10% under 20)");
        ui.rows[i].enabled = true;
        let f = ui.user_spec_stats().into_iter().find(|f| f.id == "explicit.stat_3639275092").unwrap();
        assert_eq!((f.min, f.max), (None, Some(-18.0)), "sent as increased ≤ −18");
        // The trade link carries the same filter, flipped: at most −18.
        let url = site_url("Forbidden Rites", &ui);
        let q = {
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(url.rsplit('/').next().unwrap()).unwrap();
            let mut json = String::new();
            std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut json).unwrap();
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        let all: Vec<serde_json::Value> = q["stats"].as_array().into_iter().flatten()
            .flat_map(|g| g["filters"].as_array().cloned().unwrap_or_default()).collect();
        let s = all.iter().find(|f| f["id"] == "explicit.stat_3639275092").unwrap_or_else(|| panic!("{q}")).clone();
        assert_eq!(s["value"]["max"].as_f64(), Some(-18.0));
        assert!(s.get("disabled").is_none(), "ticked, so switched on at the site");
        assert!(s["value"].get("min").is_none());
    }
}

#[cfg(test)]
mod fixture_mapping_report {
    use super::*;

    /// Every real item copy in test-items/: list the lines that don't map
    /// to a trade filter. Reads the files directly (no clipboard), so it's
    /// safe to run while playing. Run with:
    ///   cargo test unmapped_report -- --ignored --nocapture
    #[test]
    #[ignore]
    fn unmapped_report() {
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        let mut files: Vec<_> = std::fs::read_dir("test-items").unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        let (mut items, mut gear, mut lines) = (0, 0, 0);
        for f in files.iter().filter(|p| p.extension().is_some_and(|x| x == "txt")) {
            items += 1;
            let Ok(text) = std::fs::read_to_string(f) else { continue };
            let Some(item) = crate::item_parse::parse_item_text(&text) else { continue };
            let ui = ItemUi::build(&item, &cat);
            if ui.rows.is_empty() {
                continue;
            }
            gear += 1;
            for r in ui.rows.iter().filter(|r| r.stat_id.is_none() && r.prop.is_none() && !r.kind.never_a_filter()) {
                lines += 1;
                println!("UNMAPPED  {}  |  {}", f.file_name().unwrap().to_string_lossy(), r.text);
            }
        }
        println!("== {items} copies, {gear} with filter rows, {lines} unmapped lines");
    }
}

#[cfg(test)]
mod prefix_suffix_order_tests {
    use super::*;

    /// 2026-11-18: prefixes and suffixes in their own groups. On
    /// a real advanced copy the mod rows come out implicit → prefixes →
    /// suffixes, each kind together (the panel heads each group).
    #[test]
    fn mods_come_out_grouped_by_kind() {
        let text = std::fs::read_to_string("test-items/twice-corrupted-corsair.txt").unwrap();
        let item = crate::item_parse::parse_item_text(&text).unwrap();
        let ui = ItemUi::build(&item, &crate::stat_map::Catalog::load_default().unwrap());
        let ranks: Vec<u8> = ui.rows.iter().filter(|r| r.prop.is_none() && !r.stat_id.as_deref().is_some_and(|s| s.starts_with("pseudo."))).map(|r| kind_rank(&r.kind)).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
        assert!(ranks.contains(&1) && ranks.contains(&2), "has both prefixes and suffixes: {ranks:?}");
    }
}

#[cfg(test)]
mod desecrated_rare_tests {
    use super::*;

    /// a real desecrated rare (2026-11-18): "{ Desecrated
    /// Prefix Modifier "Viscountess'" (Tier: 6) }" + Spirit lands with the
    /// prefixes, is ticked (Spirit is a body-armour value mod), and the
    /// reduced-requirements suffix is matched, flipped, unticked.
    #[test]
    fn real_desecrated_spirit_prefix_sits_with_the_prefixes() {
        let text = std::fs::read_to_string("test-items/body-armour-rare-desecrated-spirit.txt").unwrap();
        let item = crate::item_parse::parse_item_text(&text).unwrap();
        let ui = ItemUi::build(&item, &crate::stat_map::Catalog::load_default().unwrap());
        let spirit = ui.rows.iter().find(|r| r.text.contains("to Spirit")).expect("spirit row");
        assert_eq!(spirit.kind, ModKind::Prefix);
        assert!(spirit.stat_id.is_some() && spirit.enabled, "matched and ticked");
        let req = ui.rows.iter().find(|r| r.text.contains("reduced Attribute Requirements")).unwrap();
        assert_eq!(req.kind, ModKind::Suffix);
        assert!(req.negated && !req.enabled);
        assert_eq!(ui.unmapped(), 0, "every line searchable");
        let ranks: Vec<u8> = ui.rows.iter().filter(|r| r.prop.is_none() && !r.stat_id.as_deref().is_some_and(|s| s.starts_with("pseudo."))).map(|r| kind_rank(&r.kind)).collect();
        assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "{ranks:?}");
    }
}

#[cfg(test)]
mod runic_ward_tests {
    use super::*;

    /// Real Runeforged gloves (2026-11-18): "Runic Ward: 31
    /// (augmented)" becomes a Runic Ward row, unticked, seeded 10% under,
    /// sent as equipment filter "ward"; Energy Shield stays ON.
    #[test]
    fn runic_ward_is_a_row_and_starts_unticked() {
        let text = std::fs::read_to_string("test-items/gloves-rare-runeforged.txt").unwrap();
        let item = crate::item_parse::parse_item_text(&text).unwrap();
        let ui = ItemUi::build(&item, &crate::stat_map::Catalog::load_default().unwrap());
        let ward = ui.rows.iter().find(|r| r.prop == Some(PropKey::Ward)).expect("ward row");
        assert_eq!(ward.text, "Runic Ward: 31");
        assert!(!ward.enabled);
        assert_eq!(ward.min_filter, Some(27.0));
        assert_eq!(PropKey::Ward.filter_id(), "ward");
        assert_eq!(crate::trade::filter_group("ward"), "equipment_filters");
        assert!(ui.rows.iter().any(|r| r.prop == Some(PropKey::EnergyShield) && r.enabled));
        assert_eq!(ui.unmapped(), 0);
    }

    /// Real buckler and shield copies: "Block chance: 25%" is a row, OFF.
    #[test]
    fn block_chance_is_a_row_and_starts_unticked() {
        for f in ["buckler-rare", "shield-rare"] {
            let text = std::fs::read_to_string(format!("test-items/{f}.txt")).unwrap();
            let item = crate::item_parse::parse_item_text(&text).unwrap();
            let ui = ItemUi::build(&item, &crate::stat_map::Catalog::load_default().unwrap());
            let b = ui.rows.iter().find(|r| r.prop == Some(PropKey::Block)).unwrap_or_else(|| panic!("{f}: block row"));
            assert!(b.text.starts_with("Block chance: ") && b.text.ends_with('%'), "{}", b.text);
            assert!(!b.enabled, "{f}");
        }
        assert_eq!(PropKey::Block.filter_id(), "block");
    }

    /// a real before/after pair (2026-11-18): the same rare gloves
    /// forged into runic gear. Forging changes the base name ("Runeforged
    /// Barbed Bracers"), lowers Evasion (269 → 254), adds "Runic Ward: 35";
    /// the mods stay. Both price the same way: category search, the same
    /// mod rows, the defence row seeded from its new number; the after
    /// copy gains an unticked Runic Ward row.
    #[test]
    fn forging_adds_ward_and_keeps_the_mods() {
        let cat = crate::stat_map::Catalog::load_default().unwrap();
        let build = |f: &str| {
            let text = std::fs::read_to_string(format!("test-items/{f}.txt")).unwrap();
            ItemUi::build(&crate::item_parse::parse_item_text(&text).unwrap(), &cat)
        };
        let (before, after) = (build("gloves-rare-before-runeforge"), build("gloves-rare-after-runeforge"));
        assert_eq!(after.base_type, "Runeforged Barbed Bracers");
        assert_eq!((before.unmapped(), after.unmapped()), (0, 0));
        let mods = |u: &ItemUi| u.rows.iter().filter(|r| r.prop.is_none()).map(|r| r.text.clone()).collect::<Vec<_>>();
        assert_eq!(mods(&before), mods(&after), "same mod rows");
        assert!(!before.rows.iter().any(|r| r.prop == Some(PropKey::Ward)));
        let ward = after.rows.iter().find(|r| r.prop == Some(PropKey::Ward)).unwrap();
        assert!(!ward.enabled && ward.text == "Runic Ward: 35");
        let ev = after.rows.iter().find(|r| r.prop == Some(PropKey::Evasion)).unwrap();
        assert_eq!(ev.text, "Evasion Rating: 254");
        assert_eq!(search_scope(&before, RelaxRung::UserFilters), search_scope(&after, RelaxRung::UserFilters), "rares: same category search");
        assert_eq!(crate::trade::filter_group("block"), "equipment_filters");
    }
}
