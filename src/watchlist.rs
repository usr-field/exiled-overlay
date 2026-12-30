// The Market's Watchlist: the items the user starred (★), and how they're
// organized (2026-11-22).
//
// - Folders like History's: tiers of one item share a folder by themselves
//   ("Chaos" holds Chaos Orb, Greater Chaos Orb and Perfect Chaos Orb) as
//   soon as two of them are starred. A lone item stays a plain card.
// - The user can rename a folder, move an item to another folder (or out
//   of any folder), make new folders, and remove a folder (its items stay
//   starred, outside any folder). Settings → Market → Organize Watchlist.
// - Two orders: A–Z by name (the default), or the user's own order, set
//   with ▲ ▼ in Settings.
//
// Kept in watchlist.json next to config.toml. The old file (a plain list of
// item ids) is read as the new one with nothing organized yet.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// How the Watchlist is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    /// A–Z by name; inside a folder, lowest tier first.
    #[default]
    Name,
    /// The user's own order (▲ ▼ in Settings).
    Mine,
}

/// Everything saved about the Watchlist.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Watch {
    /// The starred items (poe.ninja ids), in the user's order. New stars
    /// go to the end.
    #[serde(default)]
    pub order: Vec<String>,
    /// Items the user moved: id -> folder name. "" = no folder.
    #[serde(default)]
    pub folder_of: BTreeMap<String, String>,
    /// Automatic folders the user renamed: automatic name -> chosen name.
    #[serde(default)]
    pub renamed: BTreeMap<String, String>,
    /// Folders the user made, in the order made. Kept even while empty.
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub sort: Sort,
}

/// One thing in the Watchlist: a folder of items, or a lone item.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Folder { name: String, items: Vec<String> },
    Item(String),
}

impl Entry {
    /// The folder's name or the item's id.
    pub fn key(&self) -> &str {
        match self {
            Entry::Folder { name, .. } => name,
            Entry::Item(id) => id,
        }
    }
}

const TIERS: [&str; 3] = ["Lesser ", "Greater ", "Perfect "];

/// An item's name without its tier word: "Greater Chaos Orb" -> "Chaos Orb".
fn base_name(name: &str) -> &str {
    TIERS.iter().find_map(|t| name.strip_prefix(t)).unwrap_or(name)
}

/// Lower tiers first inside a folder: Lesser, plain, Greater, Perfect.
fn tier_rank(name: &str) -> u8 {
    match TIERS.iter().position(|t| name.starts_with(t)) {
        Some(0) => 0,
        None => 1,
        Some(i) => i as u8 + 1,
    }
}

/// The automatic folder name for an item's tiers: "Chaos Orb" -> "Chaos",
/// "Orb of Transmutation" -> "Transmutation", "Desert Rune" stays.
pub fn family_name(name: &str) -> String {
    let b = base_name(name);
    let b = b.strip_prefix("Orb of ").unwrap_or(b);
    let b = b.strip_suffix(" Orb").unwrap_or(b);
    b.to_string()
}

impl Watch {
    pub fn contains(&self, id: &str) -> bool {
        self.order.iter().any(|x| x == id)
    }

    /// The starred ids (for the Market's ★ marks and alerts).
    pub fn ids(&self) -> BTreeSet<String> {
        self.order.iter().cloned().collect()
    }

    pub fn star(&mut self, id: &str) {
        if !self.contains(id) {
            self.order.push(id.to_string());
        }
    }

    pub fn unstar(&mut self, id: &str) {
        self.order.retain(|x| x != id);
        self.folder_of.remove(id);
    }

    /// Unstar everything and forget the organizing.
    pub fn clear(&mut self) {
        *self = Watch { sort: self.sort, ..Watch::default() };
    }

    /// Each starred item's folder, or None. `name` gives an item's name.
    fn folder_for(&self, name: &dyn Fn(&str) -> String) -> BTreeMap<String, Option<String>> {
        // Automatic tier folders count only items the user hasn't moved,
        // and need two of them.
        let mut family_count: BTreeMap<String, usize> = BTreeMap::new();
        for id in self.order.iter().filter(|id| !self.folder_of.contains_key(*id)) {
            *family_count.entry(family_name(&name(id))).or_default() += 1;
        }
        self.order
            .iter()
            .map(|id| {
                let f = match self.folder_of.get(id) {
                    Some(f) if f.is_empty() => None,
                    Some(f) => Some(f.clone()),
                    None => {
                        let fam = family_name(&name(id));
                        (family_count.get(&fam).copied().unwrap_or(0) >= 2).then(|| self.renamed.get(&fam).cloned().unwrap_or(fam))
                    }
                };
                (id.clone(), f)
            })
            .collect()
    }

    /// The Watchlist as it shows: folders and lone items, in the chosen
    /// order. A folder sits where its first item is (in the user's order);
    /// empty folders the user made come last.
    pub fn layout(&self, name: &dyn Fn(&str) -> String) -> Vec<Entry> {
        let folder = self.folder_for(name);
        let mut out: Vec<Entry> = Vec::new();
        for id in &self.order {
            match &folder[id] {
                None => out.push(Entry::Item(id.clone())),
                Some(f) => match out.iter_mut().find(|e| matches!(e, Entry::Folder { name, .. } if name == f)) {
                    Some(Entry::Folder { items, .. }) => items.push(id.clone()),
                    _ => out.push(Entry::Folder { name: f.clone(), items: vec![id.clone()] }),
                },
            }
        }
        for f in &self.folders {
            if !out.iter().any(|e| matches!(e, Entry::Folder { name, .. } if name == f)) {
                out.push(Entry::Folder { name: f.clone(), items: vec![] });
            }
        }
        if self.sort == Sort::Name {
            let title = |e: &Entry| match e {
                Entry::Folder { name, .. } => name.to_lowercase(),
                Entry::Item(id) => name(id).to_lowercase(),
            };
            out.sort_by_key(|e| title(e));
            for e in &mut out {
                if let Entry::Folder { items, .. } = e {
                    items.sort_by_key(|id| {
                        let n = name(id);
                        (family_name(&n).to_lowercase(), tier_rank(&n), n.to_lowercase())
                    });
                }
            }
        }
        out
    }

    /// Every folder name in use, for the "Move to" list.
    pub fn folder_names(&self, name: &dyn Fn(&str) -> String) -> Vec<String> {
        let mut v: Vec<String> = self
            .layout(name)
            .into_iter()
            .filter_map(|e| match e {
                Entry::Folder { name, .. } => Some(name),
                _ => None,
            })
            .collect();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    /// Put an item in a folder ("" = no folder).
    pub fn move_to(&mut self, id: &str, folder: &str) {
        self.folder_of.insert(id.to_string(), folder.to_string());
    }

    /// Make a new, empty folder. False if the name is blank or taken.
    pub fn new_folder(&mut self, folder: &str, name: &dyn Fn(&str) -> String) -> bool {
        let f = folder.trim();
        if f.is_empty() || self.folder_names(name).iter().any(|x| x.eq_ignore_ascii_case(f)) {
            return false;
        }
        self.folders.push(f.to_string());
        true
    }

    /// Rename a folder. Blank puts an automatic folder back to its own
    /// name. Its items keep together under the new name.
    pub fn rename(&mut self, old: &str, new: &str, name: &dyn Fn(&str) -> String) {
        let new = new.trim();
        let folder = self.folder_for(name);
        for id in self.order.clone() {
            if folder[&id].as_deref() != Some(old) {
                continue;
            }
            if self.folder_of.contains_key(&id) {
                if new.is_empty() {
                    self.folder_of.remove(&id);
                } else {
                    self.folder_of.insert(id, new.to_string());
                }
            } else {
                let fam = family_name(&name(&id));
                if new.is_empty() || new == fam {
                    self.renamed.remove(&fam);
                } else {
                    self.renamed.insert(fam, new.to_string());
                }
            }
        }
        for f in &mut self.folders {
            if f == old {
                *f = new.to_string();
            }
        }
        self.folders.retain(|f| !f.is_empty());
    }

    /// Remove a folder: its items stay starred, outside any folder.
    pub fn remove_folder(&mut self, folder: &str, name: &dyn Fn(&str) -> String) {
        let f = self.folder_for(name);
        for id in self.order.clone() {
            if f[&id].as_deref() == Some(folder) {
                self.folder_of.insert(id, String::new());
            }
        }
        self.folders.retain(|x| x != folder);
    }

    /// Move a folder or lone item one step up (`up`) or down in the user's
    /// order, past the next whole folder or item. Switches to "My order"
    /// starting from what's on screen, so the list doesn't jump.
    pub fn shift(&mut self, key: &str, up: bool, name: &dyn Fn(&str) -> String) {
        let mut entries = self.layout(name);
        let Some(i) = entries.iter().position(|e| e.key() == key) else { return };
        let j = if up { i.checked_sub(1) } else { (i + 1 < entries.len()).then_some(i + 1) };
        if let Some(j) = j {
            entries.swap(i, j);
        }
        self.adopt(&entries);
    }

    /// Move an item one step up or down inside its folder.
    pub fn shift_in_folder(&mut self, id: &str, up: bool, name: &dyn Fn(&str) -> String) {
        let mut entries = self.layout(name);
        for e in &mut entries {
            if let Entry::Folder { items, .. } = e {
                if let Some(i) = items.iter().position(|x| x == id) {
                    let j = if up { i.checked_sub(1) } else { (i + 1 < items.len()).then_some(i + 1) };
                    if let Some(j) = j {
                        items.swap(i, j);
                    }
                }
            }
        }
        self.adopt(&entries);
    }

    /// Save what's shown as the user's order, and switch to it.
    fn adopt(&mut self, entries: &[Entry]) {
        self.order = entries
            .iter()
            .flat_map(|e| match e {
                Entry::Folder { items, .. } => items.clone(),
                Entry::Item(id) => vec![id.clone()],
            })
            .collect();
        let mut made: Vec<String> = Vec::new();
        for e in entries {
            if let Entry::Folder { name, .. } = e {
                if self.folders.contains(name) {
                    made.push(name.clone());
                }
            }
        }
        self.folders = made;
        self.sort = Sort::Mine;
    }
}

/// The old watchlist.json was a plain list of ids.
#[derive(Deserialize)]
#[serde(untagged)]
enum OnDisk {
    Organized(Watch),
    Plain(Vec<String>),
}

fn parse(text: &str) -> Watch {
    match serde_json::from_str::<OnDisk>(text) {
        Ok(OnDisk::Organized(w)) => w,
        Ok(OnDisk::Plain(ids)) => Watch { order: ids, ..Watch::default() },
        Err(_) => Watch::default(),
    }
}

fn path() -> PathBuf {
    crate::config::config_path().with_file_name("watchlist.json")
}

pub fn load() -> Watch {
    std::fs::read_to_string(path()).map(|t| parse(&t)).unwrap_or_default()
}

/// Saved at once (written beside, then swapped in; owner-only).
pub fn save(w: &Watch) {
    let ok = crate::private_files::write(&path(), serde_json::to_string_pretty(w).unwrap_or_default().as_bytes());
    if let Err(e) = ok {
        eprintln!("warning: saving the watchlist failed: {e}");
    }
}

/// Load, change, save.
pub fn update(f: impl FnOnce(&mut Watch)) -> Watch {
    let mut w = load();
    f(&mut w);
    save(&w);
    w
}

/// Item names by id: the Market's snapshot when there is one, else GGG's
/// own name list, else the id made readable.
pub fn names() -> impl Fn(&str) -> String {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(body) = std::fs::read_to_string(crate::ninja::static_names_path()) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
            for g in v["result"].as_array().into_iter().flatten() {
                for e in g["entries"].as_array().into_iter().flatten() {
                    if let (Some(id), Some(text)) = (e["id"].as_str(), e["text"].as_str()) {
                        map.insert(id.to_string(), text.trim().to_string());
                    }
                }
            }
        }
    }
    if let Some(snap) = crate::ninja::market_snapshot() {
        for r in snap.rows {
            map.insert(r.id, r.name);
        }
    }
    move |id: &str| map.get(id).cloned().unwrap_or_else(|| readable_id(id))
}

/// "greater-chaos-orb" -> "Greater Chaos Orb".
pub fn readable_id(id: &str) -> String {
    id.split('-')
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(id: &str) -> String {
        match id {
            "chaos" => "Chaos Orb".into(),
            "divine" => "Divine Orb".into(),
            "exalted" => "Exalted Orb".into(),
            "transmute" => "Orb of Transmutation".into(),
            "lesser-jewellers-orb" => "Lesser Jeweller's Orb".into(),
            "greater-jewellers-orb" => "Greater Jeweller's Orb".into(),
            "perfect-jewellers-orb" => "Perfect Jeweller's Orb".into(),
            other => readable_id(other),
        }
    }

    fn mine() -> Watch {
        // A real watchlist file in the old format (a plain list of ids).
        parse(r#"["chaos","divine","exalted","greater-chaos-orb","greater-exalted-orb","perfect-chaos-orb","perfect-exalted-orb"]"#)
    }

    fn shown(w: &Watch) -> Vec<String> {
        w.layout(&name)
            .into_iter()
            .map(|e| match e {
                Entry::Folder { name, items } => format!("{name}: {}", items.join(", ")),
                Entry::Item(id) => id,
            })
            .collect()
    }

    #[test]
    fn old_file_reads_and_tiers_share_a_folder() {
        let w = mine();
        assert_eq!(w.order.len(), 7);
        assert_eq!(
            shown(&w),
            vec!["Chaos: chaos, greater-chaos-orb, perfect-chaos-orb", "divine", "Exalted: exalted, greater-exalted-orb, perfect-exalted-orb"]
        );
        // Saved and read back the new way.
        assert_eq!(parse(&serde_json::to_string(&w).unwrap()), w);
        assert_eq!(parse("not json"), Watch::default());
    }

    #[test]
    fn folder_names_drop_tier_and_orb() {
        assert_eq!(family_name("Perfect Chaos Orb"), "Chaos");
        assert_eq!(family_name("Greater Orb of Transmutation"), "Transmutation");
        assert_eq!(family_name("Lesser Jeweller's Orb"), "Jeweller's");
        assert_eq!(family_name("Greater Desert Rune"), "Desert Rune");
        // Lowest tier first inside a folder.
        let w = parse(r#"["perfect-jewellers-orb","greater-jewellers-orb","lesser-jewellers-orb"]"#);
        assert_eq!(shown(&w), vec!["Jeweller's: lesser-jewellers-orb, greater-jewellers-orb, perfect-jewellers-orb"]);
    }

    #[test]
    fn a_lone_tier_is_a_plain_card() {
        let w = parse(r#"["chaos","divine"]"#);
        assert_eq!(shown(&w), vec!["chaos", "divine"]);
    }

    #[test]
    fn rename_move_new_and_remove_folders() {
        let mut w = mine();
        w.rename("Chaos", "Chaos tiers", &name);
        assert_eq!(shown(&w)[0], "Chaos tiers: chaos, greater-chaos-orb, perfect-chaos-orb");
        // A new folder, and divine moved into it.
        assert!(w.new_folder("Big money", &name));
        assert!(!w.new_folder("big money", &name), "names are unique");
        assert!(!w.new_folder("  ", &name));
        w.move_to("divine", "Big money");
        assert_eq!(shown(&w)[0], "Big money: divine");
        // Moving an item into a renamed automatic folder joins it.
        w.move_to("exalted", "Chaos tiers");
        assert!(shown(&w).contains(&"Chaos tiers: chaos, greater-chaos-orb, perfect-chaos-orb, exalted".to_string()));
        // A blank name puts the automatic folders back: the moved Exalted
        // Orb rejoins its own tiers.
        w.rename("Chaos tiers", "", &name);
        assert!(shown(&w).contains(&"Chaos: chaos, greater-chaos-orb, perfect-chaos-orb".to_string()));
        assert!(shown(&w).contains(&"Exalted: exalted, greater-exalted-orb, perfect-exalted-orb".to_string()));
        // Removing a folder keeps its items starred, outside folders.
        w.remove_folder("Chaos", &name);
        assert!(shown(&w).contains(&"chaos".to_string()));
        assert_eq!(w.order.len(), 7);
        // Empty folders the user made stay until removed.
        w.move_to("divine", "");
        assert!(shown(&w).contains(&"Big money: ".to_string()));
        w.remove_folder("Big money", &name);
        assert!(!shown(&w).iter().any(|s| s.starts_with("Big money")));
    }

    #[test]
    fn my_order_with_up_and_down() {
        let mut w = mine();
        assert_eq!(w.sort, Sort::Name);
        // Divine up past the Chaos folder: switches to My order.
        w.shift("divine", true, &name);
        assert_eq!(w.sort, Sort::Mine);
        assert_eq!(shown(&w)[0], "divine");
        // The Exalted folder up, as a block.
        w.shift("Exalted", true, &name);
        assert!(shown(&w)[1].starts_with("Exalted:"));
        // Perfect Chaos to the top of its folder.
        w.shift_in_folder("perfect-chaos-orb", true, &name);
        w.shift_in_folder("perfect-chaos-orb", true, &name);
        w.shift_in_folder("perfect-chaos-orb", true, &name); // already first: no change
        assert_eq!(shown(&w)[2], "Chaos: perfect-chaos-orb, chaos, greater-chaos-orb");
        // The top can't go higher.
        w.shift("divine", true, &name);
        assert_eq!(shown(&w)[0], "divine");
        // New stars go to the end in My order.
        w.star("transmute");
        assert_eq!(shown(&w).last().unwrap(), "transmute");
        // Back to A–Z.
        w.sort = Sort::Name;
        assert_eq!(shown(&w)[0], "Chaos: chaos, greater-chaos-orb, perfect-chaos-orb");
    }

    #[test]
    fn unstar_and_clear() {
        let mut w = mine();
        w.move_to("divine", "Big");
        w.unstar("divine");
        assert!(!w.contains("divine") && !w.folder_of.contains_key("divine"));
        w.sort = Sort::Mine;
        w.clear();
        assert!(w.order.is_empty() && w.folder_of.is_empty());
        assert_eq!(w.sort, Sort::Mine, "the chosen order is a setting, kept");
    }
}
