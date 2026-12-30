// item_parse.rs — Full item-text parser for exiled-overlay.
//
// Parses the clipboard text PoE2 emits on Ctrl+C-hover into a structured item.
// Tested against two real captured samples: a rare Vile Robe ("Phoenix Suit")
// and the unique Heavy Belt "Headhunter" (captured 2026-11-10).
//
// Rules learned from the real samples:
//   * Blocks are separated by lines of 8 dashes.
//   * Header block: "Item Class:", "Rarity:", then name lines.
//       - 1 name line  -> name == base type (currency, gems)
//       - 2 name lines -> name, base type (rare/unique gear)
//   * Property lines start with known keys: Quality:, Energy Shield:,
//     Requires:, Sockets:, Item Level:, Stack Size:, Level:, etc.
//   * Modifier lines are introduced by a brace line:
//       { Prefix Modifier "Resplendent" (Tier: 1) — Energy Shield }
//       { Desecrated Prefix Modifier "Divine" (Tier: 1) — Energy Shield }
//       { Suffix Modifier "of Magma" (Tier: 2) — Elemental, Fire, Resistance }
//       { Implicit Modifier }
//       { Implicit Modifier — Charm }
//       { Unique Modifier — Attribute }
//   * A brace line applies to the NEXT content line (PoE2 puts them directly
//     above each mod). Bare mod lines with no brace exist too (e.g. the
//     desecrated robe's "41(39-42)% increased Energy Shield" companion line,
//     and runes: "36% increased Armour, Evasion and Energy Shield (rune)").
//   * Rolled values look like "+92(91-96) to maximum Energy Shield":
//       first number = rolled value, optional "(min-max)" = base range.

#[derive(Debug, Clone, PartialEq)]
pub enum ModKind {
    Prefix,
    Suffix,
    Implicit,
    Unique,
    Rune,
    /// A "{ Corruption Enhancement - … }" line (real paste: the Rune Chant
    /// staff). Design choice 2026-11-16: corrupted is ignored when
    /// pricing, so — like runes — shown, never a search filter. Live probe:
    /// these live in enchant.* and an explicit.* filter cannot see them.
    Corruption,
    /// A skill gem's effect line ("20% increased Attack Speed"): shown on
    /// the panel, never a filter (finding F4 — they are not gear stats).
    Info,
    Other,
}

impl ModKind {
    /// Runes and corruption add-ons are displayed but never become search
    /// filters, in ANY serializer. Single source of truth for that rule.
    pub fn never_a_filter(&self) -> bool {
        matches!(self, ModKind::Rune | ModKind::Corruption | ModKind::Info)
    }
}

#[derive(Debug, Clone)]
pub struct ParsedMod {
    pub text: String,
    /// The rolled value (first number on the line), if any.
    pub value: Option<f64>,
    /// Base range from parentheses "(min-max)", if present.
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub kind: ModKind,
    pub tier: Option<u32>,
    /// Tags from the brace header, e.g. ["Elemental", "Cold", "Resistance"],
    /// plus flags like "desecrated" / "augmented-less runes handled as kind".
    pub tags: Vec<String>,
    /// True if this line came with a brace header (grouped mods).
    pub braced: bool,
}

#[derive(Debug, Clone)]
pub struct ParsedItem {
    pub item_class: String,
    pub rarity: String,
    pub name: String,
    pub base_type: String,
    /// Property lines as (key, rest-of-line), e.g. ("Item Level", "82").
    pub properties: Vec<(String, String)>,
    pub item_level: Option<u32>,
    pub mods: Vec<ParsedMod>,
    /// A bare "Corrupted" line was present.
    pub corrupted: bool,
    /// Every block of the copy after the name, exactly as printed (one
    /// Vec per "--------" section, blank lines dropped). Lets display code
    /// read a block as the game laid it out, without any wording list.
    pub sections: Vec<Vec<String>>,
}

impl ParsedItem {
    /// The value text of the first property line with this key, e.g.
    /// property("Attacks per Second") -> Some("1.40").
    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Augment ("rune") socket count from a "Sockets:" value: "S S S" -> 3.
/// Gem sockets ("G G G") are a different thing and count as none.
pub fn rune_socket_count(val: &str) -> usize {
    val.split_whitespace().filter(|t| *t == "S").count()
}

/// First number in a property value: "13.66% (augmented)" -> 13.66,
/// "+20% (augmented)" -> 20, "1.40" -> 1.4.
pub fn property_number(val: &str) -> Option<f64> {
    parse_value(val).0
}

/// Average hit of every "low-high" damage range in a property value,
/// summed: "344-574 (augmented)" -> 459; a multi-element line such as
/// "10-20 (fire), 30-40 (cold)" -> 15 + 35 = 50. None if no range parses.
pub fn damage_average(val: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut found = false;
    for part in val.split(',') {
        let Some(range) = part.split_whitespace().next() else { continue };
        let Some((lo, hi)) = range.split_once('-') else { continue };
        if let (Ok(lo), Ok(hi)) = (lo.parse::<f64>(), hi.parse::<f64>()) {
            total += (lo + hi) / 2.0;
            found = true;
        }
    }
    found.then_some(total)
}

const SEP: &str = "--------";

/// Keys that mark a property line rather than a mod.
const PROPERTY_KEYS: &[&str] = &[
    "Quality:",
    // Sceptres: "Spirit: 201 (augmented)" (real copies 2026-11-17/18).
    "Spirit:",
    // Waystone top lines (real copies 2026-11-17/18). Without these keys
    // they were read as unmapped mods.
    "Revives Available:",
    "Item Rarity:",
    "Pack Size:",
    "Monster Rarity:",
    "Monster Effectiveness:",
    "Waystone Drop Chance:",
    "Energy Shield:",
    "Armour:",
    // PoE2 prints "Evasion Rating:" on gear. The bare "Evasion:" key never
    // matched a real paste, so defence values were dropped at parse until
    // 2026-11-16. Kept for safety; harmless.
    "Evasion Rating:",
    "Evasion:",
    "Ward:",
    // PoE2 prints it as "Runic Ward: 31 (augmented)" (real paste,
    // test-items/gloves-rare-runeforged.txt, 2026-11-18); the bare "Ward:"
    // above never matched, so the line was dropped.
    "Runic Ward:",
    // Shields and bucklers: "Block chance: 25% (augmented)" (real pastes,
    // shield-rare.txt, buckler-rare.txt). Also dropped until 2026-11-18.
    "Block chance:",
    // Weapon property lines. PoE2 names the elemental
    // line after its element when there is only one ("Lightning Damage:
    // 3-208 (lightning)" on a real paste), so all four spellings are keys.
    // Chaos is parsed too so it is never mistaken for a mod.
    "Physical Damage:",
    "Elemental Damage:",
    "Fire Damage:",
    "Cold Damage:",
    "Lightning Damage:",
    "Chaos Damage:",
    "Attacks per Second:",
    "Critical Hit Chance:",
    "Reload Time:",
    "Requires:",
    "Sockets:",
    "Item Level:",
    "Stack Size:",
    "Level:",
    "Sockets Gem:",
];

pub fn parse_item_text(text: &str) -> Option<ParsedItem> {
    if !text.contains(SEP) && !text.starts_with("Item Class:") {
        return None;
    }

    let mut item = ParsedItem {
        item_class: String::new(),
        rarity: String::new(),
        name: String::new(),
        base_type: String::new(),
        properties: Vec::new(),
        item_level: None,
        mods: Vec::new(),
        corrupted: false,
        sections: Vec::new(),
    };

    // Pending brace context: applies to the next mod line.
    let mut pending_kind = ModKind::Other;
    let mut pending_tier: Option<u32> = None;
    let mut pending_tags: Vec<String> = Vec::new();
    let mut pending_braced = false;

    // Name parsing state: lines between Rarity and the first separator.
    let mut name_lines: Vec<String> = Vec::new();
    // Affix names from brace headers ("Polar", "of Victory") — used to
    // recover a magic item's base type from its one-line name.
    let mut prefix_names: Vec<String> = Vec::new();
    let mut suffix_names: Vec<String> = Vec::new();
    let mut seen_first_sep = false;
    // The game's detailed copy (every real fixture) puts each mod under a
    // "{ … }" heading. In that format an unlabelled line with no number is
    // flavour text, not a mod (finding 2026-11-17: the unique Ritual
    // tablet's "When darkness comes, …" lines were read as mods because
    // "When " is a mod verb). Gems are exempt: their effect lines are
    // unlabelled on purpose (shown as information).
    let detailed_copy = text.lines().any(|l| {
        let l = l.trim();
        l.starts_with("{ ") && l.ends_with('}')
    });

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }

        if line == SEP {
            seen_first_sep = true;
            item.sections.push(Vec::new());
            continue;
        }
        if let Some(sec) = item.sections.last_mut() {
            sec.push(line.to_string());
        }

        // Header fields.
        if let Some(rest) = line.strip_prefix("Item Class: ") {
            item.item_class = rest.trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("Rarity: ") {
            item.rarity = rest.trim().to_string();
            continue;
        }

        if !seen_first_sep {
            name_lines.push(line.to_string());
            continue;
        }

        // Brace modifier header.
        if line.starts_with('{') && line.ends_with('}') {
            let inner = line[1..line.len() - 1].trim();
            if let Some(name) = affix_name(inner) {
                // "contains", not "starts_with": Desecrated/Crafted
                // prefixes and suffixes still carry a name in the item title.
                if inner.contains("Prefix Modifier") {
                    prefix_names.push(name);
                } else if inner.contains("Suffix Modifier") {
                    suffix_names.push(name);
                }
            }
            parse_brace_header(
                inner,
                &mut pending_kind,
                &mut pending_tier,
                &mut pending_tags,
            );
            pending_braced = true;
            continue;
        }

        // "Corrupted" stands alone on its own line (real pastes: Corsair,
        // Rune Chant). A twice-corrupted item prints ONLY "Twice Corrupted"
        // — no separate "Corrupted" line (real in-game paste,
        // test-items/twice-corrupted-corsair.txt). Both set the flag;
        // neither is a mod.
        if line == "Corrupted" || line == "Twice Corrupted" {
            item.corrupted = true;
            continue;
        }

        // Flavor text (quoted lines or attributed quotes) — skip.
        if line.starts_with('"') {
            continue;
        }
        if line.starts_with("- ") {
            continue;
        }

        // Property lines.
        if let Some(key) = PROPERTY_KEYS
            .iter()
            .find(|k| line.starts_with(**k))
        {
            let key_trim = key.trim_end_matches(':');
            let val = line[key.len()..].trim().to_string();
            if key_trim == "Item Level" {
                item.item_level = val.split_whitespace().next()
                    .and_then(|s| s.parse::<u32>().ok());
            }
            item.properties.push((key_trim.to_string(), val));
            continue;
        }

        // Quality lines are metadata, not mods (see is_quality_line).
        if is_quality_line(line) {
            if let Some(colon) = line.find(0x3Au8 as char) {
                let key = line[..colon].trim().trim_end_matches(0x3Au8 as char).to_string();
                let val = line[colon + 1..].trim().to_string();
                item.properties.push((key, val));
                continue;
            }
        }

        // Mod lines: braced context wins; otherwise use a verb heuristic.
        let flavour = !pending_braced
            && detailed_copy
            && !item.rarity.eq_ignore_ascii_case("gem")
            && !line.starts_with("Grants")
            && !line.chars().any(|c| c.is_ascii_digit());
        if pending_braced || (looks_like_mod(line) && !flavour) {
            let (value, min, max) = parse_value(line);
            // Runes carry their tag inline: "... (rune)".
            let mut kind = pending_kind.clone();
            let mut tags = pending_tags.clone();
            let mut cleaned = line.to_string();
            if line.strip_suffix("(rune)").is_some() {
                kind = ModKind::Rune;
                cleaned = line[..line.len() - "(rune)".len()].trim_end().to_string();
                if !tags.iter().any(|t| t == "rune") {
                    tags.push("rune".to_string());
                }
            }
            // " - Unscalable Value" is a game label (the value can't be
            // raised by quality or effects), not part of the stat's wording
            // (finding F10). Trimmed so the panel reads cleanly and the line
            // matches its trade stat exactly.
            if let Some(stripped) = cleaned.strip_suffix(" - Unscalable Value") {
                cleaned = stripped.to_string();
            }
            // A granted skill with no level ("Grants Skill: Spear Throw",
            // "Raise Shield", "Parry") comes with every item of that base:
            // information, never a filter (finding F10). Levelled ones
            // ("Grants Skill: Level 19 Defiance Banner") stay real rows.
            if cleaned.starts_with("Grants Skill: ") && !cleaned.starts_with("Grants Skill: Level ") {
                kind = ModKind::Info;
            }
            item.mods.push(ParsedMod {
                text: cleaned,
                value,
                min,
                max,
                kind,
                tier: pending_tier,
                tags,
                braced: pending_braced,
            });
            // Brace applies to exactly one mod line, then resets.
            pending_kind = ModKind::Other;
            pending_tier = None;
            pending_tags.clear();
            pending_braced = false;
        }
    }

    // Resolve names.
    match name_lines.len() {
        0 => {}
        1 => {
            item.name = name_lines[0].clone();
            item.base_type = name_lines[0].clone();
            if item.rarity.eq_ignore_ascii_case("Magic") {
                item.base_type = magic_base_type(&item.name, &prefix_names, &suffix_names);
            }
            if !item.rarity.eq_ignore_ascii_case("Currency") && !item.rarity.eq_ignore_ascii_case("Gem") {
                item.base_type = without_quality_word(&item.base_type).to_string();
            }
        }
        _ => {
            item.name = name_lines[0].clone();
            item.base_type = name_lines[1].clone();
        }
    }

    if item.rarity.is_empty() {
        None
    } else {
        Some(item)
    }
}

/// White (and unidentified) gear gets a word in front of its base: "Superior
/// Monastic Garb" with ordinary quality, "Exceptional Arcane Raiment" for the
/// special ones. The trade site knows only "Arcane Raiment" and refuses the
/// full name with "Unknown item base type" (live probe 2026-12-16). No gear
/// base starts with either word.
fn without_quality_word(base: &str) -> &str {
    ["Superior ", "Exceptional "]
        .iter()
        .find_map(|w| base.strip_prefix(w))
        .unwrap_or(base)
}

/// The quoted affix name in a brace header:
/// `Prefix Modifier "Polar" (Tier: 2) - …` -> Some("Polar").
fn affix_name(inner: &str) -> Option<String> {
    let start = inner.find('"')? + 1;
    let len = inner[start..].find('"')?;
    let name = inner[start..start + len].trim();
    (!name.is_empty()).then(|| name.to_string())
}

/// Magic items print ONE name line: "<prefix> <base type> <suffix>", e.g.
/// "Polar Broadhead Quiver of Victory" (real paste, capture session
/// 2026-11-16). Strip the affix names the brace headers gave us to get
/// "Broadhead Quiver". If a strip would leave nothing, or the paste has
/// no headers (simple copy), the full name is kept — the old behaviour.
fn magic_base_type(name: &str, prefixes: &[String], suffixes: &[String]) -> String {
    let mut base = name;
    for p in prefixes {
        if let Some(rest) = base.strip_prefix(p.as_str()).and_then(|r| r.strip_prefix(' ')) {
            base = rest;
        }
    }
    for sfx in suffixes {
        if let Some(rest) = base.strip_suffix(sfx.as_str()).and_then(|r| r.strip_suffix(' ')) {
            base = rest;
        }
    }
    let base = base.trim();
    if base.is_empty() { name.to_string() } else { base.to_string() }
}

fn parse_brace_header(
    inner: &str,
    kind: &mut ModKind,
    tier: &mut Option<u32>,
    tags: &mut Vec<String>,
) {
    *tier = None;
    tags.clear();

    // The kind words, wherever they sit before the mod's quoted name: the
    // game puts a qualifier first on some mods — real paste: "{ Desecrated
    // Unique Modifier }" (Heart of the Well), so a desecrated rare mod
    // reads "{ Desecrated Prefix Modifier … }" (2026-11-18). Before, only a header STARTING with the kind matched.
    let head = inner.split('"').next().unwrap_or(inner);
    if head.contains("Prefix Modifier") {
        *kind = ModKind::Prefix;
    } else if head.contains("Suffix Modifier") {
        *kind = ModKind::Suffix;
    } else if head.contains("Implicit Modifier") {
        *kind = ModKind::Implicit;
    } else if head.contains("Unique Modifier") {
        *kind = ModKind::Unique;
    } else if inner.starts_with("Corruption Enhancement") {
        *kind = ModKind::Corruption;
    } else {
        *kind = ModKind::Other;
    }

    // Desecrated flag.
    if inner.contains("Desecrated") {
        tags.push("desecrated".to_string());
    }

    // Tier: (Tier: 1)
    if let Some(t_start) = inner.find("(Tier: ") {
        let rest = &inner[t_start + 7..];
        if let Some(end) = rest.find(')') {
            if let Ok(n) = rest[..end].trim().parse::<u32>() {
                *tier = Some(n);
            }
        }
    }

    // Tags after the em-dash: "— Energy Shield" or "— Elemental, Cold, Resistance".
    if let Some(dash_pos) = inner.find('—') {
        let tag_part = inner[dash_pos + '—'.len_utf8()..].trim();
        for tag in tag_part.split(',') {
            let tag = tag.trim();
            if !tag.is_empty() {
                tags.push(tag.to_string());
            }
        }
    }
}

/// Cheap heuristic: is this bare line a mod?
/// Quality lines (plain and catalyst-tagged) are enhancement metadata.
/// Design choice 2026-11-14: parsed, displayed as item info, never
/// mapped to a trade stat, never warned on. The trade API has no quality
/// filter — mapping is impossible-by-design, not a catalog gap.
fn is_quality_line(line: &str) -> bool {
    line.starts_with("Quality")
}

fn looks_like_mod(line: &str) -> bool {
    const VERBS: &[&str] = &[
        "increased", "reduced", "adds ", "added ", "+", "% to ", "to maximum",
        "Faster", "Chance to", "gain ", "Gain ", "When ", "Has ",
        "reflects", "Curse", "inflict", "grants ", "Grants ",
    ];
    VERBS.iter().any(|v| line.contains(v))
}

/// Extract (rolled_value, min, max) from a line like "+92(91-96) to maximum Energy Shield".
pub fn parse_value(line: &str) -> (Option<f64>, Option<f64>, Option<f64>) {
    let mut value = None;
    let mut min = None;
    let mut max = None;

    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let is_num_start = c.is_ascii_digit()
            || ((c == '+' || c == '-' || c == '.')
                && chars.get(i + 1).map_or(false, |n| n.is_ascii_digit()));
        if is_num_start {
            let start = i;
            if chars[i] == '+' || chars[i] == '-' {
                i += 1;
            }
            while i < chars.len() {
                let c = chars[i];
                if c.is_ascii_digit() || c == '.' {
                    i += 1;
                } else {
                    break;
                }
            }
            if let Ok(v) = line[start..i].parse::<f64>() {
                value = Some(v);
            }
            // Range: "(min-max)" possibly after spaces.
            let rest: String = chars[i..].iter().collect();
            let rest = rest.trim_start();
            if let Some(paren) = rest.strip_prefix('(') {
                if let Some(close_rel) = paren.find(')') {
                    let inner = &paren[..close_rel];
                    if let Some(dash) = inner.find('-') {
                        min = inner[..dash].trim().parse::<f64>().ok();
                        max = inner[dash + 1..].trim().parse::<f64>().ok();
                    }
                }
            }
            break;
        }
        i += 1;
    }

    (value, min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROBE: &str = "\
Item Class: Body Armours
Rarity: Rare
Phoenix Suit
Vile Robe
--------
Quality: +20% (augmented)
Energy Shield: 932 (augmented)
--------
Requires: Level 65, 121 Int
--------
Sockets: S S 
--------
Item Level: 82
--------
36% increased Armour, Evasion and Energy Shield (rune)
--------
{ Prefix Modifier \"Resplendent\" (Tier: 1) — Energy Shield }
+92(91-96) to maximum Energy Shield
{ Prefix Modifier \"Indomitable\" (Tier: 3) — Energy Shield }
89(80-91)% increased Energy Shield
{ Desecrated Prefix Modifier \"Divine\" (Tier: 1) — Energy Shield }
+29(26-30) to maximum Energy Shield
41(39-42)% increased Energy Shield
{ Suffix Modifier \"of the Narwhal\" (Tier: 6) — Elemental, Cold, Resistance }
+16(16-20)% to Cold Resistance
{ Suffix Modifier \"of Magma\" (Tier: 2) — Elemental, Fire, Resistance }
+38(36-40)% to Fire Resistance
{ Suffix Modifier \"of Anticipation\" — Energy Shield }
53(51-55)% faster start of Energy Shield Recharge
";

    const HEADHUNTER: &str = "\
Item Class: Belts
Rarity: Unique
Headhunter
Heavy Belt
--------
Requires: Level 50
--------
Item Level: 77
--------
{ Implicit Modifier }
29(20-30)% increased Stun Threshold
{ Implicit Modifier — Charm }
Has 2(1-3) Charm Slots
--------
{ Unique Modifier — Attribute }
+32(20-40) to Strength
{ Unique Modifier — Attribute }
+30(20-40) to Dexterity
{ Unique Modifier — Life }
+40(40-60) to maximum Life
{ Unique Modifier }
When you kill a Rare monster, you gain its Modifiers for 60 seconds
--------
\"A man's soul rules from a cavern of bone, learns and
judges through flesh-born windows. The heart is meat.
The head is where the Man is.\"
- Lavianga, Advisor to Kaom";

    #[test]
    fn parses_rare_robe() {
        let item = parse_item_text(ROBE).expect("should parse robe");
        assert_eq!(item.item_class, "Body Armours");
        assert_eq!(item.rarity, "Rare");
        assert_eq!(item.name, "Phoenix Suit");
        assert_eq!(item.base_type, "Vile Robe");
        assert_eq!(item.item_level, Some(82));

        // Rune parsed and tagged.
        let rune = item.mods.iter().find(|m| m.kind == ModKind::Rune)
            .expect("rune mod missing");
        assert_eq!(rune.value, Some(36.0));

        // Prefix with tier + range.
        let resplendent = item.mods.iter()
            .find(|m| m.text.contains("+92")).expect("resplendent missing");
        assert_eq!(resplendent.kind, ModKind::Prefix);
        assert_eq!(resplendent.tier, Some(1));
        assert_eq!(resplendent.value, Some(92.0));
        assert_eq!(resplendent.min, Some(91.0));
        assert_eq!(resplendent.max, Some(96.0));

        // Desecrated tag captured.
        let desecrated = item.mods.iter()
            .find(|m| m.tags.contains(&"desecrated".to_string()))
            .expect("desecrated missing");
        assert_eq!(desecrated.value, Some(29.0));

        // Suffix tags: multi-tag comma list.
        let narwhal = item.mods.iter()
            .find(|m| m.text.contains("Cold Resistance")).expect("narwhal missing");
        assert_eq!(narwhal.kind, ModKind::Suffix);
        assert_eq!(narwhal.tier, Some(6));
        assert!(narwhal.tags.contains(&"Elemental".to_string()));
        assert!(narwhal.tags.contains(&"Resistance".to_string()));

        // Unbraced companion line parsed (increased ES 41).
        let es41 = item.mods.iter().find(|m| m.text.starts_with("41")).expect("41% missing");
        assert_eq!(es41.value, Some(41.0));

        // Properties captured.
        assert!(item.properties.iter().any(|(k, v)| k == "Quality" && v.contains("+20%")));
        assert!(item.properties.iter().any(|(k, v)| k == "Sockets" && v.contains("S S")));
    }

    #[test]
    fn parses_unique_headhunter() {
        let item = parse_item_text(HEADHUNTER).expect("should parse belt");
        assert_eq!(item.rarity, "Unique");
        assert_eq!(item.name, "Headhunter");
        assert_eq!(item.base_type, "Heavy Belt");
        assert_eq!(item.item_level, Some(77));

        // Charm implicit.
        let charm = item.mods.iter()
            .find(|m| m.text.contains("Charm Slots")).expect("charm implicit missing");
        assert_eq!(charm.kind, ModKind::Implicit);
        assert!(charm.tags.contains(&"Charm".to_string()));
        assert_eq!(charm.value, Some(2.0));
        assert_eq!(charm.min, Some(1.0));
        assert_eq!(charm.max, Some(3.0));

        // Unique mod with tag.
        let str_mod = item.mods.iter()
            .find(|m| m.text.contains("Strength")).expect("str mod missing");
        assert_eq!(str_mod.kind, ModKind::Unique);
        assert!(str_mod.tags.contains(&"Attribute".to_string()));

        // Non-numeric unique mod still captured.
        assert!(item.mods.iter().any(|m| m.text.contains("kill a Rare monster")));

        // Flavor text excluded.
        assert!(!item.mods.iter().any(|m| m.text.contains("Lavianga")));

        // Count: 2 implicits + 4 uniques = 6.
        assert_eq!(item.mods.len(), 6, "mods: {:?}", item.mods);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_item_text("hello world").is_none());
    }
}

#[cfg(test)]
mod rider2_quality_tests {
    use super::*;

    #[test]
    fn quality_lines_are_metadata_not_mods() {
        assert!(is_quality_line("Quality: +20% (augmented)"));
        assert!(is_quality_line("Quality (Life Modifiers): +20% (augmented)"));
        assert!(!is_quality_line("+38% to Fire Resistance"));
        assert!(!is_quality_line("31.6 Life Regeneration per second"));
        assert!(!is_quality_line("Evasion Rating: 2385 (augmented)"));
    }
}

#[cfg(test)]
mod weapon_dps_parse_tests {
    use super::*;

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

    #[test]
    fn weapon_property_lines_parse_as_properties() {
        let item = parse_item_text(RUNE_CHANT).expect("weapon parses");
        assert_eq!(item.item_class, "Quarterstaves");
        assert_eq!(item.property("Physical Damage"), Some("344-574 (augmented)"));
        assert_eq!(item.property("Lightning Damage"), Some("3-208 (lightning)"));
        assert_eq!(item.property("Critical Hit Chance"), Some("13.66% (augmented)"));
        assert_eq!(item.property("Attacks per Second"), Some("1.40"));

        // Property lines never leak into the mod list: 1 corruption
        // enhancement + 1 rune + 6 affixes = 8 mods, none of them a
        // property line.
        assert_eq!(item.mods.len(), 8, "mods: {:?}", item.mods);
        assert!(!item.mods.iter().any(|m| m.text.contains("Attacks per Second")));
        assert!(!item.mods.iter().any(|m| m.text.starts_with("Physical Damage:")));
    }

    #[test]
    fn evasion_rating_no_longer_dropped() {
        // Real Corsair Coat property block (test-items/armageddon-ward-corsair.txt).
        let text = "\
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
        let item = parse_item_text(text).expect("parses");
        assert_eq!(item.property("Evasion Rating"), Some("2385 (augmented)"));
        assert_eq!(item.property("Evasion Rating").and_then(property_number), Some(2385.0));
    }

    #[test]
    fn damage_ranges_average_and_sum() {
        assert_eq!(damage_average("344-574 (augmented)"), Some(459.0));
        assert_eq!(damage_average("3-208 (lightning)"), Some(105.5));
        assert_eq!(damage_average("10-20 (fire), 30-40 (cold)"), Some(50.0));
        assert_eq!(damage_average("no numbers here"), None);
        assert_eq!(property_number("13.66% (augmented)"), Some(13.66));
        assert_eq!(property_number("+20% (augmented)"), Some(20.0));
    }
}

#[cfg(test)]
mod magic_base_type_tests {
    use super::*;

    // Real in-game paste (test-items/blue-quiver.txt, capture session 2026-11-16).
    const BLUE_QUIVER: &str = "\
Item Class: Quivers
Rarity: Magic
Polar Broadhead Quiver of Victory
--------
Requires: Level 52
--------
Item Level: 74
--------
{ Implicit Modifier - Damage, Physical, Attack }
Adds 1 to 3 Physical Damage to Attacks
--------
{ Prefix Modifier \"Polar\" (Tier: 2) - Damage, Elemental, Cold, Attack }
Adds 19(16-20) to 31(25-31) Cold damage to Attacks
{ Suffix Modifier \"of Victory\" (Tier: 5) - Life }
Gain 7(7-9) Life per enemy killed
--------
Can only be equipped if you are wielding a Bow.
";

    #[test]
    fn magic_quiver_recovers_base_type() {
        let item = parse_item_text(BLUE_QUIVER).expect("parses");
        assert_eq!(item.name, "Polar Broadhead Quiver of Victory", "display name kept whole");
        assert_eq!(item.base_type, "Broadhead Quiver");
        assert_eq!(item.mods.len(), 3, "mods unaffected");
    }

    #[test]
    fn prefix_only_suffix_only_and_no_headers() {
        let only_prefix = BLUE_QUIVER
            .replace("Polar Broadhead Quiver of Victory", "Polar Broadhead Quiver")
            .replace("{ Suffix Modifier \"of Victory\" (Tier: 5) - Life }\nGain 7(7-9) Life per enemy killed\n", "");
        assert_eq!(parse_item_text(&only_prefix).unwrap().base_type, "Broadhead Quiver");

        let only_suffix = BLUE_QUIVER
            .replace("Polar Broadhead Quiver of Victory", "Broadhead Quiver of Victory")
            .replace("{ Prefix Modifier \"Polar\" (Tier: 2) - Damage, Elemental, Cold, Attack }\nAdds 19(16-20) to 31(25-31) Cold damage to Attacks\n", "");
        assert_eq!(parse_item_text(&only_suffix).unwrap().base_type, "Broadhead Quiver");

        // Desecrated/Crafted headers still name the affix.
        let desecrated = BLUE_QUIVER.replace("{ Prefix Modifier", "{ Desecrated Prefix Modifier");
        assert_eq!(parse_item_text(&desecrated).unwrap().base_type, "Broadhead Quiver");
        // Simple copy (no brace headers): old behaviour, full name.
        assert_eq!(magic_base_type("Polar Broadhead Quiver of Victory", &[], &[]), "Polar Broadhead Quiver of Victory");
        // A strip that would leave nothing keeps the name.
        assert_eq!(magic_base_type("Polar", &["Polar".into()], &[]), "Polar");
        // Only whole-word matches strip: "Pol" must not eat "Polar".
        assert_eq!(magic_base_type("Polar Quiver", &["Pol".into()], &[]), "Polar Quiver");
        // Rares are untouched (two name lines).
        assert_eq!(affix_name("Prefix Modifier \"Polar\" (Tier: 2)"), Some("Polar".into()));
        assert_eq!(affix_name("Implicit Modifier - Speed"), None);
    }
}

#[cfg(test)]
mod qualified_header_tests {
    use super::*;

    /// "{ Desecrated … Modifier }" (and any other leading word) keeps its
    /// prefix/suffix kind. Real paste for the shape: Heart of the Well's
    /// "{ Desecrated Unique Modifier - Charm }".
    #[test]
    fn desecrated_and_fractured_mods_keep_their_kind() {
        let (mut k, mut t, mut tags) = (ModKind::Other, None, vec![]);
        for (h, want) in [
            ("Desecrated Prefix Modifier \"Hale\" (Tier: 2) - Life", ModKind::Prefix),
            ("Desecrated Suffix Modifier \"of the Fox\" (Tier: 3)", ModKind::Suffix),
            ("Fractured Prefix Modifier \"Hale\" (Tier: 1)", ModKind::Prefix),
            ("Desecrated Unique Modifier - Charm", ModKind::Unique),
            ("Prefix Modifier \"Suffix Modifier lookalike\" (Tier: 1)", ModKind::Prefix),
        ] {
            parse_brace_header(h, &mut k, &mut t, &mut tags);
            assert_eq!(k, want, "{h}");
        }
        parse_brace_header("Desecrated Prefix Modifier \"Hale\" (Tier: 2)", &mut k, &mut t, &mut tags);
        assert!(tags.contains(&"desecrated".to_string()), "still tagged desecrated");
    }
}
