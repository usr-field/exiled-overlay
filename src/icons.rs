// Currency icons (2026-11-18: "get all the currency icons and
// placed where they should be").
//
// Where they come from: GGG's own item-name list (the trade static data we
// already cache at ~/.cache/exiled-overlay/trade-static.json) carries an
// image link for every exchange item — currency, fragments, runes, omens,
// essences, uncut gems … (771 names, 639 distinct pictures, 2026-11-18).
// The links can't be made up from a name (they hold GGG's internal art path
// and a checksum), so this list is the only source used.
//
// Where they go: ~/.cache/exiled-overlay/icons/, one small PNG each
// (64×64, ~10 KB; about 6–7 MB for the lot). Downloaded quietly in the
// background at startup (only the missing ones, one at a time), again after
// --refresh-static, and singly on the spot if a priced item's picture isn't
// there yet. They come from GGG's image server (web.poecdn.com), not the
// trade API, so no trade rate limit is touched.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

//
// poe.ninja's pictures (2026-12-21: Market items without one).
// GGG's list has no picture for lineage support gems and a few idols and
// fragments (92 items then), but poe.ninja sends a link for each with its
// prices. Fetched only for items on show (a Market row, a priced item),
// once each, into icons/ninja/. They're WebP, which GTK can't open on every
// system, so they're saved as PNG.

const IMAGE_HOST: &str = "https://web.poecdn.com";
const NINJA_IMAGES: &str = "https://assets.poe.ninja/poe2/items/";

/// The icon cache folder.
pub fn dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(format!("{home}/.cache/exiled-overlay/icons"))
}

/// Lowercased in-game name -> image link path ("/gen/image/…/abc123/Name.png").
pub fn parse_images(body: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return out };
    for group in v["result"].as_array().into_iter().flatten() {
        for e in group["entries"].as_array().into_iter().flatten() {
            if let (Some(text), Some(img)) = (e["text"].as_str(), e["image"].as_str()) {
                if img.starts_with("/gen/image/") {
                    out.insert(text.trim().to_lowercase(), img.to_string());
                }
            }
        }
    }
    out
}

/// The local file name for an image link: its checksum folder and file
/// name, "884f7bc58b-CurrencyIdentification.png". A new picture after a
/// patch gets a new checksum, so it's a new file — never a stale one.
/// None for anything that doesn't look like a plain GGG image link.
pub fn file_name(image: &str) -> Option<String> {
    let mut parts = image.rsplit('/');
    let name = parts.next()?;
    let hash = parts.next()?;
    let safe = |s: &str| {
        !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    };
    (safe(name) && safe(hash) && name.ends_with(".png")).then(|| format!("{hash}-{name}"))
}

/// GGG id (the token trade prices are quoted in: "exalted", "divine",
/// "chaos", "aug", …) -> (in-game name, image link path).
pub fn parse_id_images(body: &str) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(body) else { return out };
    for group in v["result"].as_array().into_iter().flatten() {
        for e in group["entries"].as_array().into_iter().flatten() {
            if let (Some(id), Some(text), Some(img)) = (e["id"].as_str(), e["text"].as_str(), e["image"].as_str()) {
                if img.starts_with("/gen/image/") {
                    out.insert(id.to_string(), (text.to_string(), img.to_string()));
                }
            }
        }
    }
    out
}

struct Lists {
    by_name: HashMap<String, String>,
    by_id: HashMap<String, (String, String)>,
}

/// The name list, re-read whenever the cached file changes.
static IMAGES: Mutex<Option<(SystemTime, std::sync::Arc<Lists>)>> = Mutex::new(None);

fn lists() -> Option<std::sync::Arc<Lists>> {
    let path = crate::ninja::static_names_path();
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
    let mut guard = IMAGES.lock().unwrap();
    if guard.as_ref().map(|(t, _)| *t) != Some(modified) {
        let body = std::fs::read_to_string(&path).unwrap_or_default();
        let l = Lists { by_name: parse_images(&body), by_id: parse_id_images(&body) };
        *guard = Some((modified, std::sync::Arc::new(l)));
    }
    guard.as_ref().map(|(_, l)| l.clone())
}

fn images() -> HashMap<String, String> {
    lists().map(|l| l.by_name.clone()).unwrap_or_default()
}

/// The cached icon of a currency a price is quoted in, by GGG's id
/// ("exalted", "divine", …), plus its in-game name for a tooltip. Only
/// looks on disk — never downloads (it runs while the panel draws).
pub fn currency_icon(id: &str) -> Option<(PathBuf, String)> {
    if let Some((name, image)) = lists().and_then(|l| l.by_id.get(id).cloned()) {
        let path = dir().join(file_name(&image)?);
        return path.exists().then_some((path, name));
    }
    let path = ninja_file(id)?;
    path.exists().then(|| {
        let name = LINKS.lock().ok().and_then(|m| m.get(id).map(|(n, _)| n.clone()));
        (path, name.unwrap_or_else(|| crate::watchlist::readable_id(id)))
    })
}

/// poe.ninja id -> (name, picture link), from its latest replies.
static LINKS: Mutex<std::collections::BTreeMap<String, (String, String)>> = Mutex::new(std::collections::BTreeMap::new());

/// Keep the picture links that came with the prices.
pub fn remember_links<'a>(items: impl Iterator<Item = (&'a str, &'a str, &'a str)>) {
    if let Ok(mut m) = LINKS.lock() {
        for (id, name, link) in items.filter(|(_, _, l)| is_ninja_image(l)) {
            m.insert(id.to_string(), (name.to_string(), link.to_string()));
        }
    }
}

/// Only poe.ninja's item pictures, only WebP.
pub fn is_ninja_image(url: &str) -> bool {
    url.starts_with(NINJA_IMAGES) && url.ends_with(".webp") && !url.contains("..")
}

/// Where an item's poe.ninja picture is kept. None for an odd-looking id.
fn ninja_file(id: &str) -> Option<PathBuf> {
    let plain = !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || c == '-');
    plain.then(|| dir().join("ninja").join(format!("{id}.png")))
}

/// Download one item's picture by id, from GGG when its list has one, else
/// from poe.ninja. Call from a worker thread.
pub fn fetch_by_id(id: &str) -> anyhow::Result<PathBuf> {
    if let Some((_, image)) = lists().and_then(|l| l.by_id.get(id).cloned()) {
        let path = file_name(&image).map(|f| dir().join(f)).ok_or_else(|| anyhow::anyhow!("odd link"))?;
        if !path.exists() {
            download(&client()?, &image, &path)?;
        }
        return Ok(path);
    }
    let path = ninja_file(id).ok_or_else(|| anyhow::anyhow!("odd id"))?;
    if path.exists() {
        return Ok(path);
    }
    let link = LINKS.lock().ok().and_then(|m| m.get(id).map(|(_, l)| l.clone())).ok_or_else(|| anyhow::anyhow!("no picture known"))?;
    let bytes = client()?.get(link).send()?.error_for_status()?.bytes()?;
    std::fs::create_dir_all(dir().join("ninja"))?;
    let tmp = path.with_extension("png.tmp");
    webp_to_png(&bytes, &tmp)?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

/// Save a WebP picture as PNG.
fn webp_to_png(bytes: &[u8], to: &std::path::Path) -> anyhow::Result<()> {
    use gtk4::prelude::TextureExt as _;
    let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes))?;
    let (w, h) = d.dimensions();
    anyhow::ensure!((1..=1024).contains(&w) && (1..=1024).contains(&h), "odd size {w}x{h}");
    let mut pixels = vec![0; d.output_buffer_size().ok_or_else(|| anyhow::anyhow!("too big"))?];
    let alpha = d.has_alpha();
    d.read_image(&mut pixels)?;
    let (format, per) = if alpha { (gtk4::gdk::MemoryFormat::R8g8b8a8, 4) } else { (gtk4::gdk::MemoryFormat::R8g8b8, 3) };
    let t = gtk4::gdk::MemoryTexture::new(w as i32, h as i32, format, &gtk4::glib::Bytes::from_owned(pixels), w as usize * per);
    t.save_to_png(to)?;
    Ok(())
}

/// The icon file for an in-game name, downloading it now if it isn't cached
/// yet. None if GGG's list has no picture for it or the download fails —
/// the panel then simply shows no icon. Call from a worker thread.
pub fn icon_for(name: &str) -> Option<PathBuf> {
    let Some(image) = images().get(&name.trim().to_lowercase()).cloned() else {
        // Not in GGG's list with a picture: poe.ninja's, by its name.
        let id = LINKS.lock().ok()?.iter().find(|(_, (n, _))| n.eq_ignore_ascii_case(name.trim())).map(|(id, _)| id.clone())?;
        return fetch_by_id(&id).ok();
    };
    let path = dir().join(file_name(&image)?);
    if path.exists() {
        return Some(path);
    }
    let client = client().ok()?;
    download(&client, &image, &path).ok()?;
    Some(path)
}

fn client() -> anyhow::Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent(crate::trade::UA)
        .timeout(Duration::from_secs(10))
        .build()?)
}

/// Fetch one picture → check it really is a PNG → atomic write.
fn download(client: &reqwest::blocking::Client, image: &str, path: &std::path::Path) -> anyhow::Result<()> {
    let bytes = client.get(format!("{IMAGE_HOST}{image}")).send()?.error_for_status()?.bytes()?;
    anyhow::ensure!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    std::fs::create_dir_all(dir())?;
    let tmp = path.with_extension("png.tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Download every picture not cached yet, one at a time with a short pause
/// (polite to the image server). Returns (downloaded, failed).
pub fn fetch_missing() -> (usize, usize) {
    let Ok(client) = client() else { return (0, 0) };
    let mut wanted: Vec<(String, PathBuf)> = images()
        .into_values()
        .filter_map(|img| file_name(&img).map(|f| (img, dir().join(f))))
        .filter(|(_, p)| !p.exists())
        .collect();
    wanted.sort();
    wanted.dedup();
    let (mut ok, mut failed) = (0, 0);
    for (img, path) in wanted {
        match download(&client, &img, &path) {
            Ok(()) => ok += 1,
            Err(_) => failed += 1,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    (ok, failed)
}

// ---------------------------------------------------------------------
// Gear icons (2026-11-18).
//
// Fetched only when needed: the picture link rides in the search results
// the overlay already gets (no extra trade request). Every listing's
// picture is kept, so a base seen once shows at once later. Stored as GGG
// sends them, full size (94 px per inventory square): first built at half
// size, but that looked blurry on high-resolution (4K) screens. One file per base or unique in icons/items/. White, magic and
// rare items of a base share its picture; uniques have their own.

/// The gear icon folder.
pub fn gear_dir() -> PathBuf {
    dir().join("items")
}

/// The half-size pictures of the first build lived in icons/gear/. They're
/// replaced by full-size ones, so the old folder is removed (the overlay's
/// own cache; it holds nothing else). Run once at startup.
pub fn remove_old_half_size_folder() {
    let old = dir().join("gear");
    if old.is_dir() {
        let _ = std::fs::remove_dir_all(old);
    }
}

/// The file key: the base for normal/magic/rare, "u-" + name for uniques.
/// Lowercase letters and digits, dashes between words. None if empty.
pub fn gear_key(rarity: &str, name: &str, base: &str) -> Option<String> {
    let slug = |s: &str| {
        let mut out = String::new();
        for c in s.to_lowercase().chars() {
            if c.is_ascii_alphanumeric() {
                out.push(c);
            } else if !out.ends_with('-') && !out.is_empty() {
                out.push('-');
            }
        }
        out.trim_end_matches('-').to_string()
    };
    // Runic gear shares its plain base's picture (2026-11-18:
    // "same base"; the runic glow is an in-game effect, not in the icon).
    let plain = base.strip_prefix("Runeforged ").unwrap_or(base);
    let key = if rarity.eq_ignore_ascii_case("unique") { format!("u-{}", slug(name)) } else { slug(plain) };
    (!key.is_empty() && key != "u-").then_some(key)
}

/// The cached gear icon for an item, if one was saved before. Disk only.
pub fn gear_icon(rarity: &str, name: &str, base: &str) -> Option<PathBuf> {
    let p = gear_dir().join(format!("{}.png", gear_key(rarity, name, base)?));
    p.exists().then_some(p)
}

/// Delete every saved item picture (Settings → Storage → Delete). Returns
/// how many were removed. Currency pictures are untouched.
pub fn delete_item_pictures() -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(gear_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
    }
    n
}

/// Only GGG's image server, only a PNG.
pub fn is_ggg_image(url: &str) -> bool {
    url.starts_with("https://web.poecdn.com/gen/image/") && url.ends_with(".png") && !url.contains("..")
}

/// Download a gear picture and save it, untouched, under its key. Returns the file. Quick timeout: it runs before results show.
pub fn save_gear_icon(rarity: &str, name: &str, base: &str, url: &str) -> anyhow::Result<PathBuf> {
    let key = gear_key(rarity, name, base).ok_or_else(|| anyhow::anyhow!("no key"))?;
    anyhow::ensure!(is_ggg_image(url), "not a GGG image link");
    let path = gear_dir().join(format!("{key}.png"));
    if path.exists() {
        return Ok(path);
    }
    let client = reqwest::blocking::Client::builder().user_agent(crate::trade::UA).timeout(Duration::from_secs(3)).build()?;
    let bytes = client.get(url).send()?.error_for_status()?.bytes()?;
    anyhow::ensure!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
    std::fs::create_dir_all(gear_dir())?;
    let tmp = path.with_extension("png.tmp");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_links_come_from_ggg_list_and_map_to_safe_file_names() {
        // Real shape of GGG's static data (test-data/trade2-static-2026-11-16.json).
        let body = r#"{"result":[{"id":"Currency","entries":[
            {"id":"wisdom","text":"Scroll of Wisdom","image":"/gen/image/WzI1/884f7bc58b/CurrencyIdentification.png"},
            {"id":"sep","text":""},
            {"id":"odd","text":"Odd","image":"https://elsewhere.example/x.png"}]}]}"#;
        let m = parse_images(body);
        assert_eq!(m.len(), 1, "only GGG image links");
        let img = &m["scroll of wisdom"];
        assert_eq!(file_name(img).as_deref(), Some("884f7bc58b-CurrencyIdentification.png"));
        assert_eq!(file_name("/gen/image/a/../x.png"), None, "nothing that could leave the folder");
        assert_eq!(file_name("/gen/image/a/b/evil.sh"), None);
    }

    #[test]
    fn ninja_pictures_only_from_its_own_folder() {
        assert!(is_ninja_image("https://assets.poe.ninja/poe2/items/supportskillgem/lineageahnchisel.webp"));
        for bad in ["https://elsewhere.example/poe2/items/a.webp", "https://assets.poe.ninja/poe2/items/../a.webp", "https://assets.poe.ninja/poe2/items/a.svg"] {
            assert!(!is_ninja_image(bad), "{bad}");
        }
        assert!(ninja_file("ahns-citadel").unwrap().ends_with("icons/ninja/ahns-citadel.png"));
        // A real id with an accent (2026-12-21).
        assert!(ninja_file("mórrigans-insight").is_some());
        assert!(ninja_file("../x").is_none() && ninja_file("").is_none());
    }

    /// A WebP picture (drawn here: 3×2 half-clear red) becomes a PNG GTK opens.
    #[test]
    fn a_webp_picture_is_saved_as_png() {
        use gtk4::prelude::{TextureExt as _, TextureExtManual as _};
        let mut webp = Vec::new();
        image_webp::WebPEncoder::new(&mut webp).encode(&[255, 0, 0, 128].repeat(6), 3, 2, image_webp::ColorType::Rgba8).unwrap();
        let to = std::env::temp_dir().join(format!("poe2-overlay-webp-{}.png", std::process::id()));
        webp_to_png(&webp, &to).unwrap();
        let t = gtk4::gdk::Texture::from_filename(&to).unwrap();
        assert_eq!((t.width(), t.height()), (3, 2));
        let mut px = vec![0u8; 24];
        t.download(&mut px, 12); // blue, green, red, alpha; red already dimmed by alpha
        assert_eq!(&px[..4], &[0, 0, 128, 128]);
        assert!(webp_to_png(b"<html>not a picture</html>", &to).is_err());
        std::fs::remove_file(&to).unwrap();
    }

    #[test]
    fn gear_keys_share_a_base_and_uniques_get_their_own() {
        assert_eq!(gear_key("Rare", "Soul Paw", "Stalking Bracers").as_deref(), Some("stalking-bracers"));
        assert_eq!(gear_key("Magic", "x", "Stalking Bracers").as_deref(), Some("stalking-bracers"));
        assert_eq!(gear_key("Unique", "Heart of the Well", "Diamond").as_deref(), Some("u-heart-of-the-well"));
        assert_eq!(gear_key("Rare", "Blood Paw", "Runeforged Barbed Bracers"), gear_key("Rare", "Phoenix Talons", "Barbed Bracers"), "runic shares the plain picture");
        assert_eq!(gear_key("Rare", "", "../etc/passwd").as_deref(), Some("etc-passwd"), "nothing that leaves the folder");
        assert_eq!(gear_key("Unique", "", "x"), None);
        assert!(is_ggg_image("https://web.poecdn.com/gen/image/WzI1/7a62d10b16/GlovesDex02.png"));
        assert!(!is_ggg_image("https://elsewhere.example/gen/image/x.png"));
    }

    #[test]
    fn the_real_cached_list_has_currency_pictures() {
        let body = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/test-data/trade2-static-2026-11-16.json")).unwrap();
        let m = parse_images(&body);
        assert!(m.len() > 700, "{} pictures", m.len());
        assert!(m.contains_key("divine orb") && m.contains_key("exalted orb"));
        assert!(m.values().all(|i| file_name(i).is_some()), "every link gets a file name");
        // Trade quotes prices by id: the price currencies all have pictures.
        let ids = parse_id_images(&body);
        for id in ["exalted", "divine", "chaos", "aug", "alch", "regal", "annul"] {
            assert!(ids.contains_key(id), "{id}");
        }
        assert_eq!(ids["divine"].0, "Divine Orb");
    }
}
