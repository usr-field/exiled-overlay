// How much room the overlay takes on disk (2026-11-18: Settings →
// Storage "tells the user how much is on disc from the app"). Counted: the
// program file, its cache folder (lists, currency and item pictures) and
// its settings folder (config.toml, History). GTK is a shared system
// library and isn't counted.

use std::path::{Path, PathBuf};

/// Sizes in bytes, plus how many item pictures are saved.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct DiskUse {
    pub program: u64,
    pub currency_pictures: u64,
    pub item_pictures: u64,
    pub item_picture_count: u64,
    pub lists_and_other_cache: u64,
    pub settings_and_history: u64,
}

impl DiskUse {
    pub fn total(&self) -> u64 {
        self.program + self.currency_pictures + self.item_pictures + self.lists_and_other_cache + self.settings_and_history
    }
}

/// (files, bytes) in a folder and everything under it. Missing → (0, 0).
pub fn folder_size(dir: &Path) -> (u64, u64) {
    let (mut n, mut b) = (0, 0);
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, 0) };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            let (n2, b2) = folder_size(&e.path());
            n += n2;
            b += b2;
        } else {
            n += 1;
            b += m.len();
        }
    }
    (n, b)
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string()))
}

/// Measure now (a few hundred files; quick enough to run when Settings opens).
pub fn measure() -> DiskUse {
    let cache = home().join(".cache/exiled-overlay");
    let (_, cache_all) = folder_size(&cache);
    let (_, icons_all) = folder_size(&crate::icons::dir());
    let (gear_n, gear_b) = folder_size(&crate::icons::gear_dir());
    DiskUse {
        program: std::env::current_exe().and_then(std::fs::metadata).map(|m| m.len()).unwrap_or(0),
        currency_pictures: icons_all.saturating_sub(gear_b),
        item_pictures: gear_b,
        item_picture_count: gear_n,
        lists_and_other_cache: cache_all.saturating_sub(icons_all),
        settings_and_history: folder_size(&home().join(".config/exiled-overlay")).1,
    }
}

/// "15.2 MB", "0.4 MB", "820 KB".
pub fn mb(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", (bytes + 999) / 1000)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_add_up_and_read_plainly() {
        let d = DiskUse { program: 7_000_000, currency_pictures: 6_600_000, item_pictures: 200_000, item_picture_count: 40, lists_and_other_cache: 1_000_000, settings_and_history: 20_000 };
        assert_eq!(mb(d.total()), "14.8 MB");
        assert_eq!(mb(20_000), "20 KB");
        assert_eq!(mb(0), "0 KB");
        let dir = std::env::temp_dir().join(format!("overlay-size-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a"), [0u8; 10]).unwrap();
        std::fs::write(dir.join("sub/b"), [0u8; 5]).unwrap();
        assert_eq!(folder_size(&dir), (2, 15));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
