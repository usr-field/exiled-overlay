// Reading and interpreting the item-copy clipboard text.

use anyhow::{bail, Context, Result};

pub fn read_clipboard() -> Result<String> {
    let out = std::process::Command::new("wl-paste")
        .output()
        .context("running wl-paste (install: sudo pacman -S wl-clipboard)")?;
    if !out.status.success() {
        bail!("wl-paste failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(decode_clipboard(&out.stdout))
}

/// Two copies of the same item: the same lines up to the first divider
/// (class, rarity, name, base), whether advanced or plain copy.
pub fn same_item(a: &str, b: &str) -> bool {
    fn head(t: &str) -> Vec<&str> {
        t.lines().map(str::trim).take_while(|l| *l != "--------").collect()
    }
    let (ha, hb) = (head(a), head(b));
    !ha.is_empty() && ha == hb
}

/// The game puts accented names on the clipboard as Latin-1, not UTF-8
/// (finding F2: "Maelström", "Oisín's Oath" — real captures). Valid UTF-8
/// is used as-is; anything else is read as Latin-1, where every byte is
/// exactly one character, so "í" comes through instead of "�".
pub fn decode_clipboard(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    };
    without_cannot_use_notice(text)
}

/// When the character can't use an item (level or attributes too low), the
/// game writes "You cannot use this item. Its stats will be ignored" and a
/// divider between the rarity and the name (real capture 2026-12-16:
/// test-items/sceptre-rare-cannot-use.txt). It says nothing about the item's
/// worth, and every reader below expects the name right after the rarity, so
/// both lines are dropped here, once, for all of them.
fn without_cannot_use_notice(text: String) -> String {
    let is_notice = |l: &str| l.trim().starts_with("You cannot use this item");
    if !text.lines().any(is_notice) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut after_notice = false;
    for line in text.split_inclusive('\n') {
        let its_divider = after_notice && line.trim() == "--------";
        after_notice = is_notice(line);
        if !after_notice && !its_divider {
            out.push_str(line);
        }
    }
    out
}

/// Cheap sanity check: does this look like game item text at all?
/// (Guards against pricing whatever the user had copied beforehand.)
pub fn is_item_text(text: &str) -> bool {
    text.contains("Item Class:") || text.contains("Rarity:")
}

/// The name line of a white ("Rarity: Normal") item — the line right after
/// the rarity line. Fragments, keys and splinters are farmed-to-sell items
/// that may copy as Normal rather than Currency (the in-game format is
/// confirmed for Map Fragments by real pastes 2026-11-16 — splinters and pinnacle keys copy as Currency); the pipeline asks poe.ninja
/// about this name before treating the item as gear. White gear bases are
/// not on poe.ninja, so they fall through to the trade search as before.
pub fn normal_item_name(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let i = lines.iter().position(|l| l.trim() == "Rarity: Normal")?;
    let name = lines.get(i + 1)?.trim();
    (!name.is_empty() && name != "--------").then(|| name.to_string())
}

/// Item classes that are never gear — farmed-to-sell items poe.ninja prices.
/// Spellings from real pastes (2026-11-16): "Map Fragments" (Rarity:
/// Normal), "Pinnacle Keys" (Rarity: Currency). If poe.ninja has no price,
/// these take the Open-on-Trade fallback, never the gear search.
const NINJA_ONLY_CLASSES: &[&str] = &["Map Fragments", "Pinnacle Keys"];

pub fn is_ninja_only_class(text: &str) -> bool {
    text.lines()
        .find_map(|l| l.trim().strip_prefix("Item Class: "))
        .is_some_and(|c| NINJA_ONLY_CLASSES.contains(&c.trim()))
}

/// The name of a support gem ("Item Class: Support Gems" — real pastes
/// 2026-11-16): the line right after "Rarity: Gem".
pub fn support_gem_name(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if !lines.iter().any(|l| *l == "Item Class: Support Gems") {
        return None;
    }
    let i = lines.iter().position(|l| *l == "Rarity: Gem")?;
    lines.get(i + 1).filter(|n| !n.is_empty()).map(|n| n.to_string())
}

/// Extract the currency name. Primary rule (verified format): the line
/// right after "Rarity: Currency". Fallback: any line exactly matching a
/// name poe.ninja knows.
pub fn extract_currency_name(text: &str, known: &[String]) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if line.trim() == "Rarity: Currency" {
            if let Some(next) = lines.get(i + 1) {
                let name = next.trim();
                if !name.is_empty() {
                    return Some(name.to_string());
                }
            }
        }
    }
    for line in &lines {
        let trimmed = line.trim();
        for k in known {
            if trimmed.eq_ignore_ascii_case(k) {
                return Some(k.clone());
            }
        }
    }
    None
}

#[cfg(test)]
mod normal_item_name_tests {
    use super::*;

    #[test]
    fn white_item_name_is_the_line_after_rarity() {
        // GUESSED fragment layout (no real paste yet) — only the first
        // three lines matter here, and they follow every real fixture.
        let t = "Item Class: Map Fragments\nRarity: Normal\nBreachlord Sac\n--------\nStack Size: 1/10\n";
        assert_eq!(normal_item_name(t).as_deref(), Some("Breachlord Sac"));
        // Real white gear fixture: the name is found; poe.ninja won't know it.
        let gear = std::fs::read_to_string("test-items/phoenix-suit.txt").unwrap_or_default();
        if gear.contains("Rarity: Normal") { assert!(normal_item_name(&gear).is_some()); }
        assert_eq!(normal_item_name("Item Class: Rings\nRarity: Rare\nX\n"), None);
    }

    #[test]
    fn latin1_clipboard_keeps_accents() {
        // Real capture with a raw Latin-1 byte (F2).
        let mace = std::fs::read("test-items/mace.txt").unwrap();
        assert!(std::str::from_utf8(&mace).is_err());
        assert!(decode_clipboard(&mace).contains("Maelström"));
        let oath = std::fs::read("test-items/support-gem-oisins-oath.txt").unwrap();
        let t = decode_clipboard(&oath);
        assert_eq!(support_gem_name(&t).as_deref(), Some("Oisín's Oath"));
        // The only accented unique on GGG's list (real capture 2026-11-17).
        // A unique searches by its name, so the name must come through whole.
        let mj = std::fs::read("test-items/unique-mjolner-latin1.txt").unwrap();
        assert!(std::str::from_utf8(&mj).is_err());
        let item = crate::item_parse::parse_item_text(&decode_clipboard(&mj)).unwrap();
        assert_eq!(item.name, "Mjölner");
        assert_eq!(item.base_type, "Torment Club");
        // UTF-8 stays untouched.
        assert_eq!(decode_clipboard("Oisín".as_bytes()), "Oisín");
    }

    #[test]
    fn the_cannot_use_notice_is_not_the_name() {
        use crate::item_parse::parse_item_text;
        const NOTICE: &str = "You cannot use this item. Its stats will be ignored\n--------\n";
        // Real capture: a rare sceptre the character was too low for.
        let raw = std::fs::read("test-items/sceptre-rare-cannot-use.txt").unwrap();
        assert!(String::from_utf8_lossy(&raw).contains(NOTICE));
        let item = parse_item_text(&decode_clipboard(&raw)).unwrap();
        assert_eq!((item.name.as_str(), item.base_type.as_str()), ("Entropy Ram", "Clasped Sceptre"));
        // The same line added to real unique, magic, white and gem copies
        // changes nothing about how they read.
        for f in ["unique", "blue-quiver", "dagger-normal", "spell-gem-ball-lightning", "support-gem-oisins-oath", "unique-mjolner-latin1"] {
            let plain = std::fs::read(format!("test-items/{f}.txt")).unwrap();
            let at = plain.windows(8).position(|w| w == b"Rarity: ").unwrap();
            let end = at + plain[at..].iter().position(|&b| b == b'\n').unwrap() + 1;
            let noticed = [&plain[..end], NOTICE.as_bytes(), &plain[end..]].concat();
            assert_eq!(decode_clipboard(&noticed), decode_clipboard(&plain), "{f}");
        }
    }

    #[test]
    fn fragment_classes_never_go_to_the_gear_search() {
        let frag = std::fs::read_to_string("test-items/fragment-ravens-reflection.txt").unwrap();
        assert!(is_ninja_only_class(&frag));
        let key = std::fs::read_to_string("test-items/pinnacle-key-weathered-crisis-fragment.txt").unwrap();
        assert!(is_ninja_only_class(&key));
        let amulet = std::fs::read_to_string("test-items/lament-amulet-lingering-illusion-14.txt").unwrap();
        assert!(!is_ninja_only_class(&amulet));
    }
}
