// Themes, roles first (2026-11-20).
//
// Every colour the overlay uses has a JOB — "panel background", "dim
// text", "gold for values" — called a role. A theme is just a value for
// each role. The stylesheet and the text markup ask for roles, never for
// raw colours, so a new theme (system colours, the Wraeclast skin, a
// loot-filter theme) only has to fill in this one table.
//
// Theme Zero is the overlay's shipped look, canonized exactly as it was
// on 2026-11-21 (two near-duplicate reds were merged; the difference is
// invisible).

use std::sync::RwLock;

/// One theme: a name and a colour for every role.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    /// (role, "#rrggbb").
    pub colors: Vec<(&'static str, &'static str)>,
    /// Extra stylesheet rules this theme adds (a loot-filter theme's item
    /// labels). Empty for most themes.
    pub extra_css: String,
}

/// Every role, with what it's for (also the order themes list them in).
pub const ROLES: &[(&str, &str)] = &[
    // Surfaces, from the panel down to its deepest layer.
    ("surface", "The panel's background"),
    ("surface-deep", "Drawers and the Settings list area (a shade darker, tucked behind)"),
    ("surface-raised", "Cards: price results, History searches, Settings cards"),
    ("surface-sunken", "The open inside of a History search"),
    // Accent: the frame and the overlay's own colour.
    ("accent", "The panel's frame, slider fill, selected-item tint"),
    ("accent-bright", "Slider knob, a ticked filter's square"),
    ("accent-hover", "Hovered slider knob, the selected Settings section's bar"),
    ("track", "Switch and slider tracks"),
    ("track-on", "A switched-on switch's track"),
    // Text, from loudest to quietest.
    ("text-strong", "Text on a selected or armed item"),
    ("text", "Main text: names, titles, values in boxes"),
    ("text-body", "Longer explanations (key bind steps)"),
    ("text-value", "A setting's current value"),
    ("text-soft", "Status lines, Settings section names"),
    ("text-note", "Notes under a setting"),
    ("text-dim", "Headings, labels, icons, small print"),
    ("text-faint", "Ranges, separators, a switched-off knob"),
    ("text-off", "Lines that can't be searched"),
    // Meaning.
    ("gold", "Values that matter: rolls, prices, a switched-on knob"),
    ("warning", "Warnings (⚠), ZERO results"),
    ("limit", "The rate-limit countdown (please wait, not an error)"),
    ("held", "\"Search held for a moment\" (calm pacing)"),
    ("danger", "Errors, the trash button"),
    ("danger-soft", "Gentler error text, the trash confirm"),
    ("up", "A price that rose"),
    ("down", "A price that fell"),
    ("grip", "The resize corner"),
    // Fixed tints and shadows (alpha is added where they're used).
    ("tint", "Light wash for hovers and dividers"),
    ("shadow", "Shadows"),
    // The game's item-name colours.
    ("rarity-normal", "Normal items"),
    ("rarity-magic", "Magic items"),
    ("rarity-rare", "Rare items"),
    ("rarity-unique", "Unique items"),
    ("rarity-gem", "Gems"),
    ("rarity-currency", "Currency"),
];

/// The shipped look, exactly.
pub fn theme_zero() -> Theme {
    Theme {
        name: "Theme Zero",
        extra_css: String::new(),
        colors: vec![
            ("surface", "#141020"),
            ("surface-deep", "#0e0b18"),
            ("surface-raised", "#1e1830"),
            ("surface-sunken", "#0c0914"),
            ("accent", "#6d4aff"),
            ("accent-bright", "#8f6dff"),
            ("accent-hover", "#a58bff"),
            ("track", "#29213f"),
            ("track-on", "#3d2e6b"),
            ("text-strong", "#ffffff"),
            ("text", "#eee9ff"),
            ("text-body", "#ddd6ff"),
            ("text-value", "#cfc4ff"),
            ("text-soft", "#b8afe0"),
            ("text-note", "#a59bcf"),
            ("text-dim", "#9a8fd0"),
            ("text-faint", "#8a80b0"),
            ("text-off", "#777766"),
            ("gold", "#e6c066"),
            ("warning", "#ff9a6a"),
            ("limit", "#ffb86a"),
            ("held", "#9a93b8"),
            ("danger", "#ff6b6b"),
            ("danger-soft", "#ff8a8a"),
            ("up", "#6fd08c"),
            ("down", "#ff7a6a"),
            ("grip", "#8a7ac0"),
            ("tint", "#ffffff"),
            ("shadow", "#000000"),
            ("rarity-normal", "#c8c8c8"),
            ("rarity-magic", "#8888ff"),
            ("rarity-rare", "#ffff77"),
            ("rarity-unique", "#af6025"),
            ("rarity-gem", "#1ba29b"),
            ("rarity-currency", "#aa9e82"),
        ],
    }
}

static CURRENT: RwLock<Option<Theme>> = RwLock::new(None);

/// The theme in use (Theme Zero until another is chosen).
pub fn current() -> Theme {
    CURRENT.read().ok().and_then(|t| t.clone()).unwrap_or_else(theme_zero)
}

/// Switch themes (the stylesheet must be re-rendered by the caller).
pub fn set_current(t: Theme) {
    if let Ok(mut c) = CURRENT.write() {
        *c = Some(t);
    }
}

// ------------------------------------------------------------ choosing --

/// The themes Settings → Appearance offers: (word saved, label).
pub const CHOICES: &[(&str, &str)] = &[
    ("system", "System (your desktop's colours)"),
    // 2026-11-22: the three "bring your own" choices first,
    // then the built-in themes (supersedes the pitch's Wraeclast-third).
    ("filter", "From a loot filter"),
    ("user", "From a theme file"),
    ("zero", "Theme Zero"),
    ("light", "Light"),
    ("dark", "Dark"),
    ("wraeclast", "Wraeclast"),
    ("abyss", "Abyss"),
    ("breach", "Breach"),
    ("delirium", "Delirium"),
    ("ritual", "Ritual"),
    ("expedition", "Expedition"),
    ("vaal-temple", "Vaal Temple"),
    ("runes-of-aldur", "Runes of Aldur"),
    ("trial-of-the-sekhemas", "Trial of the Sekhemas"),
    ("trial-of-chaos", "Trial of Chaos"),
];

// ------------------------------------------------------ content themes --
//
// Themes after PoE2's main endgame content (2026-11-21: "the main
// engaging game content"). Colours only — no game art. Abyss, Breach,
// Delirium and Ritual were tuned against in-game screenshots
// (measured glow colours); the rest from notes on drawn
// sketches.

/// Extra style lines for the Runes of Aldur frame glow. The window ends at
/// the frame (layer-shell clips anything outside), so it shines inward.
const STYLE_GLOW: &str = "#price-panel { box-shadow: inset 0 0 14px {{accent/0.45}}, inset 0 0 3px {{accent/0.6}}; }";

/// Wraeclast: "a
/// candlelit counting-house — aged ivory on smoked stone, everything gilded
/// at the edges, nothing shiny enough to distract from the numbers". Every
/// effect sits on an edge, frame or heading, never behind prices and mods
/// (the Abyss cracks lesson). Squared corners; the drawers are squared to
/// match so no corner gaps show.
const STYLE_WRAECLAST: &str = "\
#price-panel { border: 3px solid {{accent}}; border-radius: 2px; box-shadow: inset 0 0 10px {{accent/0.35}}; }
#history-side { border-radius: 0; }
#market-wrap { border-radius: 0; }
#results-card { border: 1px solid {{accent/0.6}}; box-shadow: 0 -12px 22px -2px {{shadow/0.75}}, inset 0 0 6px {{accent/0.15}}; }
.history-card, box.setting-card { border: 1px solid {{accent/0.6}}; box-shadow: inset 0 0 6px {{accent/0.15}}; }
label.group-head, label.col-head, label.settings-page-head, #results-bar-title { font-weight: bold; letter-spacing: 1px; font-variant-caps: small-caps; }
#price-panel separator { background-color: {{accent/0.5}}; min-height: 1px; }";

/// Light and Dark, the plain pair (2026-11-22). Light: bone paper, off-white cards, iron-gall ink. Dark:
/// the same ink as the window, paper-coloured ink for the frame. Cards sit
/// close to the window colour, so they get a faint ink outline. Ticks, switches, sliders and the
/// selected Settings row wear GTK's check-mark blue (accent-bright), so
/// they match the price panel's tick boxes (2026-11-22); the
/// frame stays ink.
const STYLE_PLAIN: &str = "\
#results-card, .history-card, box.setting-card { border: 1px solid {{text/0.16}}; }
#settings-list row:selected { background-color: {{accent-bright/0.18}}; border-left-color: {{accent-bright}}; }
switch:checked > slider { background-color: {{accent-bright}}; }
scale highlight { background-color: {{accent-bright}}; }";

/// Wraeclast's borders in a theme's own frame colour (2026-11-22,
/// for Abyss and Breach): a 3px frame with a faint inward glow and cards
/// with thin glowing edges. Corners stay rounded;
/// Wraeclast's squared corners and small-caps headings stay its own.
const STYLE_EDGED: &str = "\
#price-panel { border: 3px solid {{accent}}; box-shadow: inset 0 0 10px {{accent/0.35}}; }
#results-card { border: 1px solid {{accent/0.6}}; box-shadow: 0 -12px 22px -2px {{shadow/0.75}}, inset 0 0 6px {{accent/0.15}}; }
.history-card, box.setting-card { border: 1px solid {{accent/0.6}}; box-shadow: inset 0 0 6px {{accent/0.15}}; }";

/// Runes of Aldur: the same borders, keeping its stronger blue glow.
const STYLE_EDGED_GLOW: &str = "\
#price-panel { border: 3px solid {{accent}}; box-shadow: inset 0 0 14px {{accent/0.45}}, inset 0 0 3px {{accent/0.6}}; }
#results-card { border: 1px solid {{accent/0.6}}; box-shadow: 0 -12px 22px -2px {{shadow/0.75}}, inset 0 0 8px {{accent/0.25}}; }
.history-card, box.setting-card { border: 1px solid {{accent/0.6}}; box-shadow: inset 0 0 8px {{accent/0.25}}; }";

/// Role overrides for content themes that set more than the five colours.
const OVERRIDES: &[(&str, &[(&str, &str)])] = &[(
    "wraeclast",
    &[
        ("text-dim", "#9a8f7a"), // faded leather-brown instead of violet-grey
        ("track", "#2e281f"),    // oak-aged warm track
        ("track-on", "#4d3f22"), // gilded-ember track when armed
    ],
), (
    "light",
    &[
        ("accent-bright", "#3584e4"), // GTK's check-mark blue
        ("accent-hover", "#1c71d8"),  // a step darker, for hover
        ("track-on", "#b5d0f4"),      // pale blue track when a switch is on
    ],
), (
    "dark",
    &[
        ("accent-bright", "#3584e4"), // GTK's check-mark blue
        ("accent-hover", "#62a0ea"),  // a step lighter, for hover
        ("track-on", "#224374"),      // deep blue track when a switch is on
    ],
)];

/// One content theme: (word saved, name, window, cards, frame, prices,
/// text, extra style lines). Style lines are GTK styling that may name
/// colour roles ({{accent}}, {{surface/0.5}}, …); "" for none. (Drawn glowing cracks for Abyss were tried
/// 2026-11-21 and removed: "way too noisy".)
const CONTENT: &[(&str, &str, &str, &str, &str, &str, &str, &str)] = &[
    // Smoked stone, aged parchment-shadow cards, antiqued gold frame,
    // gilded prices, aged ivory text.
    ("wraeclast", "Wraeclast", "#0f0e0c", "#1a1712", "#c19a3f", "#e8c667", "#e8e0cf", STYLE_WRAECLAST),
    // Bone paper, off-white cards, iron-gall ink frame, dark gold prices,
    // near-black text.
    ("light", "Light", "#e4e1da", "#f6f4ef", "#262434", "#704e00", "#14131a", STYLE_PLAIN),
    // Blue-black ink window and cards, pale ink frame, gold prices,
    // off-white text.
    ("dark", "Dark", "#121218", "#1d1d26", "#c4c2d6", "#deb64a", "#e8e8f0", STYLE_PLAIN),
    // Deep abyssal green on olive-black ground (less lime).
    ("abyss", "Abyss", "#060c07", "#0e1910", "#3fae4a", "#a8d47a", "#dee8da", STYLE_EDGED),
    // Purple house, crimson-pink fire, orchid flame tips.
    ("breach", "Breach", "#120a18", "#23123a", "#e0285f", "#eb83d4", "#f0e2f2", STYLE_EDGED),
    // Silver fog, ivory, grey: mirror glass.
    ("delirium", "Delirium", "#15171a", "#24262b", "#d2d6de", "#efe6c8", "#e8e8ea", ""),
    // Night-navy, purple glow, blood red, candle-bone.
    ("ritual", "Ritual", "#0c0e1c", "#1d1429", "#c2333b", "#e8d49a", "#ece6dc", ""),
    // Kalguuran rune teal, sand, deep sea.
    ("expedition", "Expedition", "#0b1517", "#14232a", "#38d4c4", "#e2b878", "#dfeeee", ""),
    // "The temple runs on the blood of its people": arterial red, dried
    // blood, Vaal gold.
    ("vaal-temple", "Vaal Temple", "#120807", "#2a0e0d", "#d0182a", "#d9b24a", "#f0e4dc", ""),
    // Verisium's electric blue "pop", with a glow.
    ("runes-of-aldur", "Runes of Aldur", "#070b16", "#0f1730", "#2f9bff", "#bfe6ff", "#e2ecfa", STYLE_EDGED_GLOW),
    // Darker desert gold, deep turquoise.
    ("trial-of-the-sekhemas", "Trial of the Sekhemas", "#110d06", "#1c150b", "#c8922c", "#4fb8b0", "#ece4d4", ""),
    // The Trialmaster: stark black, bone, red trials.
    ("trial-of-chaos", "Trial of Chaos", "#0a0a0a", "#181616", "#e8e0cc", "#d23a32", "#ece8e0", ""),
];

/// A content theme by its saved word.
pub fn content_theme(word: &str) -> Option<Theme> {
    let &(_, name, window, card, frame, prices, text, style) = CONTENT.iter().find(|c| c.0 == word)?;
    let px = |h: &str| parse_hex(h).unwrap_or((128, 128, 128));
    let (bg, card) = (px(window), px(card));
    // The readability check, as for every theme.
    let accent = readable(px(frame), bg, 3.0).0;
    let gold = readable(px(prices), card, 4.5).0;
    let mut t = from_palette(name, &Palette { bg, fg: px(text), card: Some(card), accent });
    t.colors.retain(|(r, _)| *r != "gold");
    t.colors.push(("gold", hex_of(gold)));
    for (role, hex) in OVERRIDES.iter().filter(|o| o.0 == word).flat_map(|o| o.1.iter()) {
        t.colors.retain(|(r, _)| r != role);
        t.colors.push((role, hex));
    }
    t.extra_css = theme_style(&t, style);
    Some(t)
}

/// A theme's extra style lines, filled with its own colours.
pub fn theme_style(t: &Theme, style: &str) -> String {
    if style.is_empty() {
        return String::new();
    }
    format!("\n/* theme style lines */\n{}\n", t.fill(style))
}

/// The theme the config asks for, built fresh (System reads the desktop).
pub fn chosen(cfg: &crate::config::Config) -> Theme {
    // System is the default (2026-11-21): the overlay wears the
    // desktop's colours unless the user picks another theme.
    match cfg.theme.as_deref() {
        Some("zero") => theme_zero(),
        Some(w) if content_theme(w).is_some() => content_theme(w).unwrap(),
        // No file picked yet: the first one in the folder (choosing "From a
        // theme file" must never quietly show the System theme instead).
        Some("user") => match cfg.theme_user.clone().or_else(|| list_user_themes().into_iter().next()).as_deref().map(load_user_theme) {
            Some(Ok(t)) => t,
            _ => system_theme(), // none picked, or the file has a problem (Settings says which)
        },
        Some("filter") => match cfg.theme_filter.as_deref().and_then(cached_filter) {
            Some(f) => filter_theme(&f).0,
            None => system_theme(), // no filter picked yet, or it's gone
        },
        _ => system_theme(),
    }
}

// ---------------------------------------------------------- loot filter --
//
// Loot-filter themes (2026-11-21). The user drops their own
// .filter files into one folder (~/.config/exiled-overlay/filters/),
// picks one from a list in Settings → Appearance and presses Apply.
// Rule: never bundle anyone's filter, never go looking for one. The
// overlay reads only files the user put in that folder, and only when
// they press Apply (or at startup, for the one they applied).
//
// Two parts, both settled in drawn previews:
//
// 1. The name label is the filter's VERDICT on the exact item: the item
//    runs through the filter's rules top to bottom, as in the game, and
//    the name gets that rule's text, border and background colours.
//
// 2. A full theme per filter, from ONE rule (so each filter feels like
//    its own theme). The filter's colours are grouped into families by
//    hue, leaving out the colours every NeverSink filter shares. Then:
//    - leading family COOL (green, teal, blue, purple): it becomes the
//      house (window and cards, darkened); the second family is the
//      frame, the third the prices. (Aura: mint-black, ice-blue frame,
//      salmon prices. Default: teal-black, orange frame, aqua prices.)
//    - leading family WARM (red, orange, yellow): warm colours make a
//      muddy background, so the house goes near-black; the frame is the
//      darkest strong colour of that family among the currency labels,
//      the prices the family's most-used colour, and the cards the
//      darkest background in the currency section. (Vaal: blood-red
//      frame, brick prices, plum cards.)
//    The first version counted each rarity's "most common look"; that
//    was a red herring (NeverSink's many "exotic" rules share one
//    highlight colour) and is gone.

/// One label look: text, border, background (None = the filter leaves it
/// to the game).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Look {
    pub text: Option<(u8, u8, u8)>,
    pub border: Option<(u8, u8, u8)>,
    pub bg: Option<(u8, u8, u8)>,
}

/// What a filter rule can ask about the priced item (from the copied
/// text). Anything the copy can't tell is answered by `check`'s defaults.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ItemFacts {
    pub class: String,
    pub base: String,
    pub rarity: String,
    pub item_level: u32,
    pub quality: u32,
    pub sockets: u32,
    pub gem_level: u32,
    pub stack: u32,
    pub corrupted: bool,
    pub twice_corrupted: bool,
}

impl ItemFacts {
    pub fn from_parsed(item: &crate::item_parse::ParsedItem) -> ItemFacts {
        let num = |key: &str| -> u32 {
            item.property(key)
                .map(|v| v.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect::<String>())
                .and_then(|d| d.parse().ok())
                .unwrap_or(0)
        };
        let lines = || item.sections.iter().flatten();
        let twice = lines().any(|l| l == "Twice Corrupted");
        ItemFacts {
            class: item.item_class.clone(),
            base: item.base_type.clone(),
            rarity: item.rarity.clone(),
            item_level: item.item_level.unwrap_or(0),
            quality: num("Quality"),
            sockets: item.property("Sockets").map(|v| v.split_whitespace().count() as u32).unwrap_or(0),
            gem_level: num("Level"),
            stack: num("Stack Size").max(1),
            corrupted: item.corrupted || twice,
            twice_corrupted: twice,
        }
    }
}

/// One Show/Hide block.
#[derive(Debug, Clone)]
struct Rule {
    conds: Vec<(String, String, Vec<String>)>,
    look: Look,
    cont: bool,
    currency: bool,
}

/// A parsed filter: its rules (in order) and every colour it uses.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    rules: Vec<Rule>,
    /// (colour, from a currency rule?, was it a background?) per use, in
    /// Show rules.
    colours: Vec<((u8, u8, u8), bool, bool)>,
}

pub fn parse_filter(text: &str) -> Filter {
    let mut f = Filter::default();
    let mut cur: Option<(Rule, bool)> = None; // (rule, shown?)
    let finish = |cur: &mut Option<(Rule, bool)>, f: &mut Filter| {
        if let Some((r, shown)) = cur.take() {
            if shown {
                for (c, bg) in [(r.look.text, false), (r.look.border, false), (r.look.bg, true)] {
                    if let Some(c) = c {
                        f.colours.push((c, r.currency, bg));
                    }
                }
            }
            f.rules.push(r);
        }
    };
    for raw in text.lines() {
        let (code, comment) = raw.split_once('#').unwrap_or((raw, ""));
        let line = code.trim();
        let word = line.split_whitespace().next().unwrap_or("");
        if matches!(word, "Show" | "Hide" | "Minimal") {
            finish(&mut cur, &mut f);
            // NeverSink tags each block ("$type->currency …"); other
            // filters are recognised by their Class condition below.
            let currency = comment.contains("$type->currency");
            cur = Some((Rule { conds: Vec::new(), look: Look::default(), cont: false, currency }, word != "Hide"));
            continue;
        }
        let Some((rule, _)) = cur.as_mut() else { continue };
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let colour = || -> Option<(u8, u8, u8)> {
            let n: Vec<u8> = parts.iter().skip(1).take(3).filter_map(|a| a.parse().ok()).collect();
            (n.len() == 3).then(|| (n[0], n[1], n[2]))
        };
        match word {
            "SetTextColor" => rule.look.text = colour(),
            "SetBorderColor" => rule.look.border = colour(),
            "SetBackgroundColor" => rule.look.bg = colour(),
            "Continue" => rule.cont = true,
            w if w.starts_with("Set") || w.starts_with("Play") || w.starts_with("Minimap") || w.starts_with("Custom") || w.starts_with("Disable") || w.starts_with("Enable") => {}
            _ => {
                let rest = line[word.len()..].trim();
                let ops = ["==", "<=", ">=", "!=", "<", ">", "=", "!"];
                let (op, vals) = match ops.iter().find(|o| rest.starts_with(**o)) {
                    Some(o) => (o.to_string(), rest[o.len()..].trim()),
                    None => ("=".to_string(), rest),
                };
                let values: Vec<String> = if vals.contains('"') {
                    vals.split('"').skip(1).step_by(2).map(str::to_string).collect()
                } else {
                    vals.split_whitespace().map(str::to_string).collect()
                };
                if word == "Class" && values.iter().any(|v| v.to_ascii_lowercase().contains("currency")) {
                    rule.currency = true;
                }
                rule.conds.push((word.to_string(), op, values));
            }
        }
    }
    finish(&mut cur, &mut f);
    f
}

/// Does one condition hold for this item? Conditions the copied text
/// can't answer: AreaLevel is taken as 80 (an endgame map — the
/// overlay's users price endgame drops; chosen 2026-11-21); simple yes/no checks the copy can't see (Mirrored, Fractured,
/// enchantments, Vaal-unique flags) are taken as "no"; anything else
/// (UnidentifiedItemTier, HasExplicitMod, …) makes the rule not match.
fn check(key: &str, op: &str, vals: &[String], it: &ItemFacts) -> bool {
    const RARITY: [&str; 4] = ["Normal", "Magic", "Rare", "Unique"];
    let cmp = |a: i64, b: i64| match op {
        "<" => a < b,
        "<=" => a <= b,
        ">" => a > b,
        ">=" => a >= b,
        "!" | "!=" => a != b,
        _ => a == b,
    };
    let first_num = || vals.first().and_then(|v| v.parse::<i64>().ok());
    let yes = || vals.first().is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let text_match = |have: &str| {
        let hit = vals.iter().any(|v| if op == "==" { have == v } else { have.contains(v.as_str()) });
        if op == "!" || op == "!=" { !hit } else { hit }
    };
    match key {
        "Class" => text_match(&it.class),
        "BaseType" => text_match(&it.base),
        "Rarity" => {
            let Some(i) = RARITY.iter().position(|r| r.eq_ignore_ascii_case(&it.rarity)) else { return false };
            vals.iter().any(|v| RARITY.iter().position(|r| r.eq_ignore_ascii_case(v)).is_some_and(|j| cmp(i as i64, j as i64)))
        }
        "ItemLevel" => first_num().is_some_and(|n| cmp(it.item_level as i64, n)),
        "Quality" => first_num().is_some_and(|n| cmp(it.quality as i64, n)),
        "Sockets" => first_num().is_some_and(|n| cmp(it.sockets as i64, n)),
        "GemLevel" => first_num().is_some_and(|n| cmp(it.gem_level as i64, n)),
        "StackSize" => first_num().is_some_and(|n| cmp(it.stack as i64, n)),
        "AreaLevel" => first_num().is_some_and(|n| cmp(80, n)),
        "Corrupted" => it.corrupted == yes(),
        "TwiceCorrupted" => it.twice_corrupted == yes(),
        "Identified" => yes(),
        "Mirrored" | "Fractured" | "AnyEnchantment" | "HasVaalUniqueMod" | "IsVaalUnique" | "Replica" => !yes(),
        _ => false,
    }
}

impl Filter {
    /// The filter's look for this item: the first matching rule, with
    /// earlier `Continue` rules' colours as the base (later rules win, as
    /// in the game). None when nothing matches.
    pub fn verdict(&self, it: &ItemFacts) -> Option<Look> {
        let mut look: Option<Look> = None;
        for r in &self.rules {
            if !r.conds.iter().all(|(k, op, v)| check(k, op, v, it)) {
                continue;
            }
            let l = look.get_or_insert_with(Look::default);
            l.text = r.look.text.or(l.text);
            l.border = r.look.border.or(l.border);
            l.bg = r.look.bg.or(l.bg);
            if !r.cont {
                break;
            }
        }
        look
    }
}

/// The folder users drop their filters into (made if missing).
pub fn filters_dir() -> std::path::PathBuf {
    let dir = crate::config::config_path().parent().map(|p| p.join("filters")).unwrap_or_else(|| "filters".into());
    if !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(
            dir.join("README.txt"),
            "Drop your Path of Exile 2 loot filters (.filter files) here.\n\
             Then open the overlay: Settings > Appearance > Loot filter, and pick one.\n\
             The overlay only reads the filter you apply. It never changes or shares it.\n",
        );
    }
    dir
}

/// The .filter files in the folder, by name.
pub fn list_filters() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(filters_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.to_ascii_lowercase().ends_with(".filter"))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

thread_local! {
    /// The applied filter, read once (Apply re-reads it).
    static FILTER_CACHE: std::cell::RefCell<Option<(String, Option<std::rc::Rc<Filter>>)>> = const { std::cell::RefCell::new(None) };
}

fn cached_filter(name: &str) -> Option<std::rc::Rc<Filter>> {
    if let Some(hit) = FILTER_CACHE.with(|c| c.borrow().as_ref().filter(|(n, _)| n == name).map(|(_, s)| s.clone())) {
        return hit;
    }
    let f = load_filter(name).map(std::rc::Rc::new);
    FILTER_CACHE.with(|c| *c.borrow_mut() = Some((name.to_string(), f.clone())));
    f
}

/// Read a filter from the folder (only plain file names; nothing outside it).
pub fn load_filter(name: &str) -> Option<Filter> {
    if name.contains('/') || name.contains("..") {
        return None;
    }
    let bytes = std::fs::read(filters_dir().join(name)).ok()?;
    let f = parse_filter(&String::from_utf8_lossy(&bytes));
    (!f.rules.is_empty()).then_some(f)
}

/// Apply: forget the cached filter so the next theme check re-reads it.
pub fn forget_filter() {
    FILTER_CACHE.with(|c| *c.borrow_mut() = None);
}

/// The applied filter, when the theme is "From a loot filter".
fn applied_filter() -> Option<std::rc::Rc<Filter>> {
    let cfg = crate::config::load();
    if cfg.theme.as_deref() != Some("filter") {
        return None;
    }
    cfg.theme_filter.as_deref().and_then(cached_filter)
}

/// The applied filter's look for this item (None: no filter theme, or no
/// rule matched). The panel draws the name label from it.
pub fn verdict(it: &ItemFacts) -> Option<Look> {
    applied_filter().and_then(|f| f.verdict(it))
}

// ---------------------------------------------------------- theme files --
//
// User theme files (2026-11-21). A user writes a small TOML file,
// drops it in ~/.config/exiled-overlay/themes/ and picks it in
// Settings → Appearance → Theme file. Guards: a broken file is
// skipped with a plain notice in Settings and the System theme is used —
// never a broken panel, never a crash; files may hold colours and the
// optional glow only (never layout, fonts or sizes: anything else in the
// file is refused by name); user themes are never bundled, shared or
// changed by us. The file is re-read each time the panel opens, so edits
// show at the next open.

/// What a theme file may say. Unknown keys are refused.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    name: Option<String>,
    window: String,
    cards: String,
    frame: String,
    prices: String,
    text: String,
    #[serde(default)]
    glow: bool,
    #[serde(default)]
    roles: std::collections::BTreeMap<String, String>,
}

/// Roles whose colour carries meaning: an override is lifted until it reads.
const MEANING: &[&str] = &[
    "gold", "warning", "limit", "held", "danger", "danger-soft", "up", "down",
    "rarity-normal", "rarity-magic", "rarity-rare", "rarity-unique", "rarity-gem", "rarity-currency",
];

/// The folder users drop their theme files into (made if missing).
pub fn themes_dir() -> std::path::PathBuf {
    let dir = crate::config::config_path().parent().map(|p| p.join("themes")).unwrap_or_else(|| "themes".into());
    if !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(
            dir.join("README.txt"),
            "Drop your own overlay theme files (.toml) here.\n\
             Then open the overlay: Settings > Appearance > Theme file, and pick one.\n\
             How to write one: five colours (window, cards, frame, prices, text),\n\
             optionally glow = true and a [roles] table. See the themes guide.\n",
        );
    }
    dir
}

/// The theme files in the folder, by name.
pub fn list_user_themes() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(themes_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.to_ascii_lowercase().ends_with(".toml"))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// Read a theme file from the folder (plain file names only).
pub fn load_user_theme(file: &str) -> Result<Theme, String> {
    if file.contains('/') || file.contains("..") {
        return Err("That file name isn't allowed.".into());
    }
    let text = std::fs::read_to_string(themes_dir().join(file)).map_err(|_| format!("Couldn't read \"{file}\" from the themes folder."))?;
    user_theme_from_toml(&text, file.trim_end_matches(".toml"))
}

/// A theme from a theme file's text. Errors are plain sentences for Settings.
pub fn user_theme_from_toml(text: &str, fallback_name: &str) -> Result<Theme, String> {
    let f: ThemeFile = toml::from_str(text).map_err(|e| {
        let msg = e.message().to_string();
        if msg.contains("unknown field") {
            format!("This file has a setting themes can't use ({}). Theme files hold colours and glow only.", msg.split('`').nth(1).unwrap_or("?"))
        } else if msg.contains("missing field") {
            format!("This file is missing a colour: {}.", msg.split('`').nth(1).unwrap_or("?"))
        } else {
            format!("This file couldn't be read: {msg}.")
        }
    })?;
    let colour = |what: &str, v: &str| parse_hex(v.trim()).ok_or_else(|| format!("\"{what}\" isn't a colour like #1a2b3c (it says \"{v}\")."));
    let (bg, card) = (colour("window", &f.window)?, colour("cards", &f.cards)?);
    let accent = readable(colour("frame", &f.frame)?, bg, 3.0).0;
    let gold = readable(colour("prices", &f.prices)?, card, 4.5).0;
    let name: &'static str = Box::leak(f.name.unwrap_or_else(|| fallback_name.to_string()).into_boxed_str());
    let mut t = from_palette(name, &Palette { bg, fg: colour("text", &f.text)?, card: Some(card), accent });
    t.colors.retain(|(r, _)| *r != "gold");
    t.colors.push(("gold", hex_of(gold)));
    for (role, v) in &f.roles {
        let Some(&(known, _)) = ROLES.iter().find(|(r, _)| r == role) else {
            return Err(format!("\"{role}\" isn't a colour role. The themes guide lists them."));
        };
        let mut c = colour(role, v)?;
        if MEANING.contains(&known) {
            c = readable(c, bg, 3.0).0;
        }
        t.colors.retain(|(r, _)| *r != known);
        t.colors.push((known, hex_of(c)));
    }
    if f.glow {
        t.extra_css = theme_style(&t, STYLE_GLOW);
    }
    Ok(t)
}

/// The problem with the picked theme file, if any (for Settings).
pub fn user_theme_notes() -> Vec<String> {
    let cfg = crate::config::load();
    if cfg.theme.as_deref() != Some("user") {
        return Vec::new();
    }
    match cfg.theme_user.clone().or_else(|| list_user_themes().into_iter().next()) {
        Some(f) => match load_user_theme(&f) {
            Ok(_) => Vec::new(),
            Err(e) => vec![format!("{e} Using the System theme until it's fixed.")],
        },
        None => vec!["No theme files in the folder yet. Using the System theme.".into()],
    }
}

/// What the readability check changed for the applied filter (for Settings).
pub fn filter_notes() -> Vec<String> {
    let cfg = crate::config::load();
    match cfg.theme_filter.as_deref() {
        Some(n) if cfg.theme.as_deref() == Some("filter") => match cached_filter(n) {
            Some(f) => filter_theme(&f).1,
            None => vec![format!("Couldn't read \"{n}\" from the filters folder; using the System theme.")],
        },
        _ => Vec::new(),
    }
}

/// Colours every NeverSink filter shares (top-tier red on white, white,
/// the cyan/magenta warning, the dark olive ground, black): they say
/// nothing about this filter's own style.
const SHARED: [(u8, u8, u8); 6] = [(255, 0, 0), (255, 255, 255), (0, 255, 255), (255, 0, 255), (20, 20, 0), (0, 0, 0)];

/// Hue (0..360), saturation and lightness (0..1).
fn hsl(c: (u8, u8, u8)) -> (f64, f64, f64) {
    let (r, g, b) = (c.0 as f64 / 255.0, c.1 as f64 / 255.0, c.2 as f64 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let l = (mx + mn) / 2.0;
    if mx == mn {
        return (0.0, 0.0, l);
    }
    let d = mx - mn;
    let s = if l > 0.5 { d / (2.0 - mx - mn) } else { d / (mx + mn) };
    let h = if mx == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if mx == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

/// Keep the hue, bring the brightness down to `target` (0..1).
fn to_dark(c: (u8, u8, u8), target: f64) -> (u8, u8, u8) {
    let k = (target / luminance(c).max(0.001)).min(1.0);
    ((c.0 as f64 * k).round() as u8, (c.1 as f64 * k).round() as u8, (c.2 as f64 * k).round() as u8)
}

/// The filter's colour families, most-used first: each a list of
/// (colour, uses), most-used first.
fn families(f: &Filter) -> Vec<Vec<((u8, u8, u8), usize)>> {
    use std::collections::HashMap;
    let mut buckets: HashMap<u32, HashMap<(u8, u8, u8), usize>> = HashMap::new();
    for (c, _, _) in &f.colours {
        if SHARED.contains(c) {
            continue;
        }
        let (h, s, l) = hsl(*c);
        if s < 0.25 || !(0.08..=0.92).contains(&l) {
            continue;
        }
        *buckets.entry((h / 30.0) as u32 % 12).or_default().entry(*c).or_default() += 1;
    }
    let mut fams: Vec<Vec<((u8, u8, u8), usize)>> = buckets
        .into_values()
        .map(|m| {
            let mut v: Vec<_> = m.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            v
        })
        .collect();
    fams.sort_by(|a, b| {
        let (na, nb) = (a.iter().map(|x| x.1).sum::<usize>(), b.iter().map(|x| x.1).sum::<usize>());
        nb.cmp(&na).then(a[0].0.cmp(&b[0].0))
    });
    fams
}

/// A family's most-used colour bright enough to read as a colour.
fn bright(fam: &[((u8, u8, u8), usize)]) -> (u8, u8, u8) {
    fam.iter().find(|(c, _)| luminance(*c) > 0.25).unwrap_or(&fam[0]).0
}

/// Warm hues (red, orange, yellow: 0–60° and 330–360°) make muddy
/// backgrounds.
fn is_warm(c: (u8, u8, u8)) -> bool {
    let h = hsl(c).0;
    !(60.0..330.0).contains(&h)
}

/// The full theme for a filter (the one rule above), plus what the
/// readability check changed.
pub fn filter_theme(f: &Filter) -> (Theme, Vec<String>) {
    let mut notes = Vec::new();
    let fams = families(f);
    let base = theme_zero();
    if fams.is_empty() {
        notes.push("This filter has too few colours of its own to make a theme; using the System theme.".to_string());
        return (Theme { name: "Loot filter", ..system_theme() }, notes);
    }
    let lead = bright(&fams[0]);
    let pick = |i: usize, fallback: (u8, u8, u8)| fams.get(i).map(|fm| bright(fm)).unwrap_or(fallback);
    let (bg, card, deep, sunken, frame, prices);
    if !is_warm(lead) {
        bg = to_dark(lead, 0.045);
        card = to_dark(lead, 0.085);
        deep = to_dark(lead, 0.03);
        sunken = to_dark(lead, 0.022);
        frame = pick(1, base.rgb("accent"));
        prices = pick(2, base.rgb("gold"));
    } else {
        bg = (14, 11, 14);
        deep = (10, 8, 10);
        sunken = (8, 6, 8);
        let fam = &fams[0];
        let in_fam = |c: &(u8, u8, u8)| fam.iter().any(|(x, _)| x == c);
        let voice: Vec<(u8, u8, u8)> = f.colours.iter().filter(|(c, cur, isbg)| *cur && *isbg && in_fam(c) && luminance(*c) > 0.1).map(|x| x.0).collect();
        frame = voice
            .iter()
            .copied()
            .min_by(|a, b| luminance(*a).total_cmp(&luminance(*b)))
            .unwrap_or_else(|| fam.iter().map(|x| x.0).max_by(|a, b| hsl(*a).1.total_cmp(&hsl(*b).1)).unwrap());
        let members: Vec<(u8, u8, u8)> = fam.iter().map(|x| x.0).filter(|c| luminance(*c) > 0.25).collect();
        prices = members.iter().copied().find(|c| *c != frame).unwrap_or(frame);
        let darkest = f
            .colours
            .iter()
            .filter(|(c, cur, isbg)| *cur && *isbg && luminance(*c) > 0.02)
            .map(|x| x.0)
            .min_by(|a, b| luminance(*a).total_cmp(&luminance(*b)))
            .unwrap_or((30, 20, 40));
        card = to_dark(darkest, 0.065);
    }
    let mut fix = |what: &str, c: (u8, u8, u8), against: (u8, u8, u8), ratio: f64| {
        let (c2, moved) = readable(c, against, ratio);
        if moved {
            notes.push(format!("The {what} colour was lightened to stay readable."));
        }
        c2
    };
    let accent = fix("frame", frame, bg, 3.0);
    let gold = fix("price", prices, card, 4.5);
    let mut t = from_palette("Loot filter", &Palette { bg, fg: (235, 232, 225), card: Some(card), accent });
    for (role, c) in [("surface-deep", deep), ("surface-sunken", sunken), ("gold", gold)] {
        t.colors.retain(|(r, _)| *r != role);
        t.colors.push((role, hex_of(c)));
    }
    (t, notes)
}

/// "#rrggbb" for a colour (for markup and stylesheets).
pub fn hex_rgb(c: (u8, u8, u8)) -> &'static str {
    hex_of(c)
}

/// Contrast ratio between two colours (1 = none, 21 = black on white).
pub fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let lin = |c: u8| {
        let c = c as f64 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let l = |c: (u8, u8, u8)| 0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2);
    let (x, y) = (l(a) + 0.05, l(b) + 0.05);
    x.max(y) / x.min(y)
}

/// Nudge `c` away from `bg` until it reaches `ratio`; true if it moved.
pub fn readable(c: (u8, u8, u8), bg: (u8, u8, u8), ratio: f64) -> ((u8, u8, u8), bool) {
    if contrast(c, bg) >= ratio {
        return (c, false);
    }
    let toward = if luminance(bg) < 0.5 { (255, 255, 255) } else { (0, 0, 0) };
    let mut t = 0.0;
    let mut out = c;
    while t < 1.0 && contrast(out, bg) < ratio {
        t += 0.05;
        out = mix(c, toward, t);
    }
    (out, true)
}

thread_local! {
    /// Things to rebuild after a theme change: parts built with colours
    /// written into their text (History entries, Settings cards) don't
    /// follow the stylesheet by themselves (2026-11-21).
    static HOOKS: std::cell::RefCell<Vec<std::rc::Rc<dyn Fn()>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Run `f` after every theme change.
pub fn on_change(f: std::rc::Rc<dyn Fn()>) {
    HOOKS.with(|h| h.borrow_mut().push(f));
}

thread_local! {
    /// The live stylesheet and its template, so a theme change (or the
    /// desktop's colours changing with a new wallpaper) restyles at once.
    static SHEET: std::cell::RefCell<Option<(gtk4::CssProvider, &'static str)>> = const { std::cell::RefCell::new(None) };
}

/// Startup: hand over the stylesheet, styled with the chosen theme.
pub fn install(provider: &gtk4::CssProvider, template: &'static str) {
    SHEET.with(|s| *s.borrow_mut() = Some((provider.clone(), template)));
    let t = chosen(&crate::config::load());
    set_current(t.clone());
    provider.load_from_string(&t.render(template));
    match_gtk_style(&t);
}

thread_local! {
    /// The desktop's own GTK style for this program, as it was at start.
    static DESKTOP_STYLE: std::cell::OnceCell<(Option<String>, bool)> = const { std::cell::OnceCell::new() };
}

/// Buttons, dropdown menus and text boxes get their look from GTK's style,
/// not from the overlay's sheet. On a light theme the overlay switches ONLY
/// its own widgets to GTK's built-in light style (Adwaita), so a dark
/// desktop style doesn't leave white-on-dark controls on paper; on a dark
/// theme it puts the desktop's own style back. The desktop is never touched.
fn match_gtk_style(t: &Theme) {
    let Some(settings) = gtk4::Settings::default() else { return };
    let (name, dark) = DESKTOP_STYLE.with(|d| {
        d.get_or_init(|| (settings.gtk_theme_name().map(|s| s.to_string()), settings.is_gtk_application_prefer_dark_theme()))
            .clone()
    });
    if is_light(t) {
        if settings.gtk_theme_name().as_deref() != Some("Adwaita") {
            settings.set_gtk_theme_name(Some("Adwaita"));
        }
        settings.set_gtk_application_prefer_dark_theme(false);
    } else {
        if settings.gtk_theme_name().map(|s| s.to_string()) != name {
            settings.set_gtk_theme_name(name.as_deref());
        }
        settings.set_gtk_application_prefer_dark_theme(dark);
    }
    // The filter tick: on a dark theme its picture would come from the
    // desktop's style, so the overlay pins its own (`ui_icons::TICK_CSS`).
    TICK.with(|cell| {
        let p = cell.get_or_init(|| {
            let p = gtk4::CssProvider::new();
            if let Some(display) = gtk4::gdk::Display::default() {
                gtk4::style_context_add_provider_for_display(&display, &p, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
            }
            p
        });
        p.load_from_string(if is_light(t) { "" } else { crate::ui_icons::TICK_CSS });
    });
}

thread_local! {
    /// The sheet holding only the filter tick's picture (empty on light themes).
    static TICK: std::cell::OnceCell<gtk4::CssProvider> = const { std::cell::OnceCell::new() };
}

/// A light theme: its window colour is light.
pub fn is_light(t: &Theme) -> bool {
    luminance(t.rgb("surface")) > 0.5
}

/// Re-check the chosen theme (each time the panel opens, and when the
/// setting changes); restyle only if a colour changed.
pub fn refresh() {
    let t = chosen(&crate::config::load());
    if t == current() {
        return;
    }
    eprintln!("[theme] now {}", t.name);
    PREVIOUS.with(|p| *p.borrow_mut() = Some(current()));
    set_current(t.clone());
    SHEET.with(|s| {
        if let Some((p, tpl)) = s.borrow().as_ref() {
            p.load_from_string(&t.render(tpl));
        }
    });
    match_gtk_style(&t);
    // Rebuild the coloured parts once this event is over (the change may
    // come from a widget that's about to be rebuilt).
    let hooks: Vec<_> = HOOKS.with(|h| h.borrow().clone());
    gtk4::glib::idle_add_local_once(move || {
        for h in hooks {
            h();
        }
    });
}

thread_local! {
    /// The theme before the last change, so text already on screen can be
    /// re-coloured in place (`recolour_tree`).
    static PREVIOUS: std::cell::RefCell<Option<Theme>> = const { std::cell::RefCell::new(None) };
}

/// Swap every colour of `old` written in `text` for the same role's colour
/// in `new` (one pass, so a swapped colour is never swapped again).
pub fn swap_colours(text: &str, old: &Theme, new: &Theme) -> String {
    let mut map: Vec<(&str, &str)> = Vec::new();
    for (role, _) in ROLES {
        let o = old.hex(role);
        if !map.iter().any(|(k, _)| *k == o) {
            map.push((o, new.hex(role)));
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('#') {
        out.push_str(&rest[..i]);
        let cand = rest.get(i..i + 7).unwrap_or("");
        match map.iter().find(|(k, _)| k.eq_ignore_ascii_case(cand)) {
            Some((_, n)) => {
                out.push_str(n);
                rest = &rest[i + 7..];
            }
            None => {
                out.push('#');
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// After a theme change: re-colour, in place, every piece of text under
/// `root` that has colours written into it, and redraw the hand-drawn
/// parts. Nothing is rebuilt, so ticked filters and prices on screen stay
/// (2026-11-21: some parts used to wait for a restart).
pub fn recolour_tree(root: &gtk4::Widget) {
    use gtk4::prelude::*;
    let Some(old) = PREVIOUS.with(|p| p.borrow().clone()) else { return };
    let new = current();
    fn walk(w: &gtk4::Widget, old: &Theme, new: &Theme) {
        if let Some(l) = w.downcast_ref::<gtk4::Label>() {
            if l.uses_markup() {
                let before = l.label();
                let after = swap_colours(&before, old, new);
                if after != before.as_str() {
                    l.set_label(&after);
                }
            }
        }
        if w.is::<gtk4::DrawingArea>() {
            w.queue_draw();
        }
        let mut c = w.first_child();
        while let Some(child) = c {
            walk(&child, old, new);
            c = child.next_sibling();
        }
    }
    walk(root, &old, &new);
}

// -------------------------------------------------------------- system --
//
// "System" (2026-11-21, design houseguest rule): the
// overlay wears the desktop's colours. Sources, best first:
// 1. A GTK colour file — DMS writes one from the wallpaper
//    (~/.config/gtk-4.0/dank-colors.css, matugen); any theme that defines
//    GTK's standard names (window_bg_color, accent_bg_color, …) in
//    ~/.config/gtk-4.0/gtk.css works the same way.
// 2. The desktop's standard settings (light/dark and accent colour),
//    through the XDG desktop portal.
// 3. Theme Zero.
// The desktop fills the LOOK roles; roles that carry meaning (gold,
// rarity, warning, up/down) keep their meaning, in darker shades on a
// light background so they stay readable.

/// The few colours a desktop gives us.
#[derive(Debug, Clone, PartialEq)]
pub struct Palette {
    pub bg: (u8, u8, u8),
    pub fg: (u8, u8, u8),
    pub card: Option<(u8, u8, u8)>,
    pub accent: (u8, u8, u8),
}

/// The System theme, read from the desktop now.
pub fn system_theme() -> Theme {
    let gtk = read_gtk_colors();
    let named = |n: &str| gtk.get(n).and_then(|h| parse_hex(h));
    let (dark_pref, portal_accent) = read_portal();
    let zero = theme_zero();
    let palette = match (named("window_bg_color"), named("window_fg_color")) {
        (Some(bg), Some(fg)) => Palette {
            bg,
            fg,
            card: named("card_bg_color"),
            accent: named("accent_bg_color").or(named("accent_color")).or(portal_accent).unwrap_or(zero.rgb("accent")),
        },
        _ => match dark_pref {
            Some(false) => Palette { bg: (0xf6, 0xf5, 0xfa), fg: (0x1e, 0x1a, 0x2e), card: Some((0xff, 0xff, 0xff)), accent: portal_accent.unwrap_or(zero.rgb("accent")) },
            Some(true) => Palette { bg: zero.rgb("surface"), fg: zero.rgb("text"), card: Some(zero.rgb("surface-raised")), accent: portal_accent.unwrap_or(zero.rgb("accent")) },
            None => return Theme { name: "System", ..zero },
        },
    };
    from_palette("System", &palette)
}

/// Every role worked out from a desktop palette.
pub fn from_palette(name: &'static str, p: &Palette) -> Theme {
    let dark = luminance(p.bg) < 0.5;
    let (black, white) = ((0, 0, 0), (255, 255, 255));
    let toward = if dark { white } else { black };
    let deeper = |t: f64| mix(p.bg, black, if dark { t } else { t / 6.0 });
    let text = |t: f64| mix(p.fg, p.bg, t);
    let mut colors: Vec<(&'static str, &'static str)> = vec![
        ("surface", hex_of(p.bg)),
        ("surface-deep", hex_of(deeper(0.30))),
        ("surface-raised", hex_of(p.card.unwrap_or(mix(p.bg, white, if dark { 0.06 } else { 0.6 })))),
        ("surface-sunken", hex_of(deeper(0.42))),
        ("accent", hex_of(p.accent)),
        ("accent-bright", hex_of(mix(p.accent, toward, 0.2))),
        ("accent-hover", hex_of(mix(p.accent, toward, 0.35))),
        ("track", hex_of(mix(p.bg, p.fg, 0.14))),
        ("track-on", hex_of(mix(p.bg, p.accent, 0.4))),
        ("text-strong", hex_of(if dark { white } else { black })),
        ("text", hex_of(p.fg)),
        ("text-body", hex_of(text(0.08))),
        ("text-value", hex_of(text(0.15))),
        ("text-soft", hex_of(text(0.25))),
        ("text-note", hex_of(text(0.33))),
        ("text-dim", hex_of(text(0.40))),
        ("text-faint", hex_of(text(0.50))),
        ("text-off", hex_of(text(0.55))),
        ("grip", hex_of(text(0.45))),
        ("tint", hex_of(if dark { white } else { black })),
        // Shadows: black on dark themes. On light ones a soft, warm-grey
        // shade of the window colour: the stylesheet's shadow strengths
        // were tuned for dark themes and smear grey on paper with black.
        ("shadow", if dark { "#000000" } else { hex_of(mix(p.bg, black, 0.22)) }),
    ];
    // Meaning roles: Theme Zero's on dark backgrounds; darker on light.
    let light_meaning: &[(&str, &str)] = &[
        ("gold", "#9a6a00"),
        ("warning", "#b85a1e"),
        ("limit", "#a8641a"),
        ("held", "#6b6585"),
        ("danger", "#c0392b"),
        ("danger-soft", "#b0453e"),
        ("up", "#2e8b4a"),
        ("down", "#c0453a"),
        ("rarity-normal", "#555555"),
        ("rarity-magic", "#3a3ad0"),
        ("rarity-rare", "#8a7400"),
        ("rarity-unique", "#a0521a"),
        ("rarity-gem", "#127a74"),
        ("rarity-currency", "#7a6e50"),
    ];
    let zero = theme_zero();
    for (role, _) in ROLES {
        if colors.iter().any(|(r, _)| r == role) {
            continue;
        }
        let c = if dark { zero.hex(role) } else { light_meaning.iter().find(|(r, _)| r == role).map_or(zero.hex(role), |(_, c)| *c) };
        colors.push((role, c));
    }
    Theme { name, colors, extra_css: String::new() }
}

/// GTK's named colours from the user's GTK 4 colour files.
fn read_gtk_colors() -> std::collections::HashMap<String, String> {
    let dir = gtk4::glib::user_config_dir().join("gtk-4.0");
    let mut files = vec![dir.join("gtk.css")];
    if let Ok(t) = std::fs::read_to_string(dir.join("gtk.css")) {
        for line in t.lines() {
            if let Some(rest) = line.trim().strip_prefix("@import") {
                let name: String = rest.chars().filter(|c| !matches!(c, '"' | '\'' | '(' | ')' | ';' | ' ')).collect();
                let name = name.trim_start_matches("url");
                files.push(dir.join(name));
            }
        }
    }
    files.push(dir.join("dank-colors.css"));
    let on_kde = *crate::desktop::current() == crate::desktop::Desktop::Kde;
    let mut text = String::new();
    for f in files.into_iter().filter(|f| !(on_kde && is_dms_colours(f))) {
        if let Ok(t) = std::fs::read_to_string(&f) {
            text.push_str(&t);
            text.push('\n');
        }
    }
    parse_define_colors(&text)
}

/// DankMaterialShell's colour file (from the wallpaper). DMS runs on Niri;
/// the same home folder on KDE Plasma still holds it, and reading it there
/// kept the overlay in the Niri wallpaper's dark colours whatever Plasma's
/// light/dark setting said (2026-12-27). On Plasma the
/// desktop's own setting (the portal) decides.
fn is_dms_colours(f: &std::path::Path) -> bool {
    f.file_name().is_some_and(|n| n == "dank-colors.css")
}

/// The desktop's light/dark or accent setting changed (KDE Plasma's
/// colour scheme, GNOME's style, …): wear the new colours at once, not
/// only at the next price check. Main thread, once.
pub fn follow_desktop_setting() {
    use gtk4::gio;
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else { return };
    #[allow(deprecated)]
    let id = conn.signal_subscribe(
        None,
        Some("org.freedesktop.portal.Settings"),
        Some("SettingChanged"),
        Some("/org/freedesktop/portal/desktop"),
        None,
        gio::DBusSignalFlags::NONE,
        |_c, _sender, _path, _iface, _signal, params| {
            let Some(ns) = params.child_value(0).str().map(String::from) else { return };
            let key = params.child_value(1).str().map(String::from).unwrap_or_default();
            if ns == "org.freedesktop.appearance" && (key == "color-scheme" || key == "accent-color") {
                eprintln!("[theme] the desktop's {key} changed");
                refresh();
            }
        },
    );
    // Lives as long as the overlay.
    std::mem::forget(id);
    std::mem::forget(conn);
}

/// `@define-color name #rrggbb;` lines (and `@define-color a @b;`).
pub fn parse_define_colors(css: &str) -> std::collections::HashMap<String, String> {
    let mut raw = std::collections::HashMap::new();
    for line in css.lines() {
        let Some(rest) = line.trim().strip_prefix("@define-color") else { continue };
        let mut parts = rest.trim().trim_end_matches(';').splitn(2, char::is_whitespace);
        if let (Some(name), Some(value)) = (parts.next(), parts.next()) {
            raw.insert(name.trim().to_string(), value.trim().to_string());
        }
    }
    let mut out = std::collections::HashMap::new();
    for (name, value) in &raw {
        let mut v = value.clone();
        for _ in 0..4 {
            match v.strip_prefix('@').and_then(|r| raw.get(r)) {
                Some(next) => v = next.clone(),
                None => break,
            }
        }
        if parse_hex(&v).is_some() {
            out.insert(name.clone(), v.to_lowercase());
        }
    }
    out
}

/// (prefers dark?, accent colour) from the desktop portal; None = unknown.
fn read_portal() -> (Option<bool>, Option<(u8, u8, u8)>) {
    use gtk4::gio;
    use gtk4::glib::prelude::*;
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else { return (None, None) };
    let read = |key: &str| -> Option<gtk4::glib::Variant> {
        let r = conn
            .call_sync(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
                "ReadOne",
                Some(&("org.freedesktop.appearance", key).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                500,
                None::<&gio::Cancellable>,
            )
            .ok()?;
        let v = r.child_value(0);
        Some(v.as_variant().unwrap_or(v))
    };
    let dark = read("color-scheme").and_then(|v| v.get::<u32>()).and_then(|n| match n {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    });
    let accent = read("accent-color").and_then(|v| v.get::<(f64, f64, f64)>()).and_then(|(r, g, b)| {
        let ok = |x: f64| (0.0..=1.0).contains(&x);
        (ok(r) && ok(g) && ok(b)).then(|| ((r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8))
    });
    (dark, accent)
}

fn mix(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> (u8, u8, u8) {
    let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round().clamp(0.0, 255.0) as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// Perceived brightness, 0 (black) to 1 (white).
pub fn luminance(c: (u8, u8, u8)) -> f64 {
    (0.2126 * c.0 as f64 + 0.7152 * c.1 as f64 + 0.0722 * c.2 as f64) / 255.0
}

/// "#rrggbb" for a colour, kept for the life of the app (themes change
/// rarely: a few dozen short strings per change).
fn hex_of(c: (u8, u8, u8)) -> &'static str {
    Box::leak(format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2).into_boxed_str())
}

impl Theme {
    /// A role's colour, "#rrggbb". Unknown roles fall back to Theme Zero's
    /// value, then to white, so a theme missing a role still draws.
    pub fn hex(&self, role: &str) -> &'static str {
        self.colors
            .iter()
            .find(|(r, _)| *r == role)
            .map(|(_, c)| *c)
            .or_else(|| theme_zero().colors.iter().find(|(r, _)| *r == role).map(|(_, c)| *c))
            .unwrap_or("#ffffff")
    }

    /// A role's colour as (r, g, b) in 0..=255.
    pub fn rgb(&self, role: &str) -> (u8, u8, u8) {
        parse_hex(self.hex(role)).unwrap_or((255, 255, 255))
    }

    /// A role's colour as 0..1 floats, for drawing.
    pub fn rgb_f(&self, role: &str) -> (f64, f64, f64) {
        let (r, g, b) = self.rgb(role);
        (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0)
    }

    /// Fill a stylesheet template: `{{role}}` becomes the role's colour and
    /// `{{role/0.5}}` the colour at that opacity.
    pub fn render(&self, template: &str) -> String {
        let mut out = self.fill(template);
        out.push_str(&self.extra_css);
        out
    }

    /// Fill `{{role}}` / `{{role/alpha}}` tokens only (no extra lines).
    pub fn fill(&self, template: &str) -> String {
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(i) = rest.find("{{") {
            out.push_str(&rest[..i]);
            let after = &rest[i + 2..];
            let Some(j) = after.find("}}") else {
                out.push_str(&rest[i..]);
                return out;
            };
            let token = &after[..j];
            match token.split_once('/') {
                Some((role, alpha)) => {
                    let (r, g, b) = self.rgb(role.trim());
                    out.push_str(&format!("rgba({r}, {g}, {b}, {})", alpha.trim()));
                }
                None => out.push_str(self.hex(token.trim())),
            }
            rest = &after[j + 2..];
        }
        out.push_str(rest);
        out
    }
}

/// A role's colour in the current theme, "#rrggbb" (for Pango markup).
pub fn hex(role: &str) -> &'static str {
    current().hex(role)
}

/// A role's colour in the current theme as 0..1 floats (for drawing).
pub fn rgb_f(role: &str) -> (f64, f64, f64) {
    current().rgb_f(role)
}

fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(s, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_zero_has_every_role_and_nothing_else() {
        let t = theme_zero();
        for (role, _) in ROLES {
            assert!(t.colors.iter().any(|(r, _)| r == role), "Theme Zero lacks {role}");
        }
        assert_eq!(t.colors.len(), ROLES.len(), "a colour with no role");
        for (_, c) in &t.colors {
            assert!(parse_hex(c).is_some(), "bad colour {c}");
        }
    }

    #[test]
    fn templates_fill_roles_and_opacity() {
        let t = theme_zero();
        assert_eq!(t.render("color: {{gold}};"), "color: #e6c066;");
        assert_eq!(t.render("background: {{surface/0.98}};"), "background: rgba(20, 16, 32, 0.98);");
        assert_eq!(t.render("a { b: c; }"), "a { b: c; }", "plain CSS braces untouched");
    }

    #[test]
    fn reads_dms_style_gtk_colours() {
        let css = "@define-color accent_bg_color #b6c8e1;\n@define-color window_bg_color #151a20;\n@define-color backdrop @window_bg_color;\n@define-color x alpha(@y, 0.5);";
        let c = parse_define_colors(css);
        assert_eq!(c.get("accent_bg_color").map(String::as_str), Some("#b6c8e1"));
        assert_eq!(c.get("backdrop").map(String::as_str), Some("#151a20"), "references are followed");
        assert!(!c.contains_key("x"), "anything not a plain colour is skipped");
    }

    #[test]
    fn system_palette_fills_every_role_and_keeps_meaning() {
        let dark = from_palette("System", &Palette { bg: (0x15, 0x1a, 0x20), fg: (0xdf, 0xe6, 0xf3), card: Some((0x1a, 0x20, 0x28)), accent: (0xb6, 0xc8, 0xe1) });
        for (role, _) in ROLES {
            assert!(dark.colors.iter().any(|(r, _)| r == role), "System lacks {role}");
        }
        assert_eq!(dark.hex("surface"), "#151a20");
        assert_eq!(dark.hex("accent"), "#b6c8e1");
        assert_eq!(dark.hex("gold"), theme_zero().hex("gold"), "meaning kept on dark");
        // On a light desktop the meaning colours turn darker, to stay readable.
        let light = from_palette("System", &Palette { bg: (0xfa, 0xfa, 0xfa), fg: (0x20, 0x20, 0x20), card: None, accent: (0x35, 0x84, 0xe4) });
        assert!(luminance(light.rgb("rarity-rare")) < 0.6, "rare yellow must be readable on white");
        assert!(luminance(light.rgb("text")) < 0.3);
    }

    // A made-up filter in NeverSink's shape (never anyone's real filter).
    const SAMPLE_FILTER: &str = r#"
Show # $type->exotic $tier->twicecorrupted
    TwiceCorrupted True
    Rarity Rare
    SetTextColor 164 234 166 255
    SetBorderColor 164 234 166 255
    SetBackgroundColor 20 20 0 255
Show # decorator
    Rarity Rare
    ItemLevel >= 82
    SetBorderColor 1 2 3
    Continue
Show # $type->rr $tier->top
    Rarity <= Rare
    Class == "Sceptres"
    SetTextColor 245 175 0
Hide # $type->hide
    Rarity Normal
    AreaLevel >= 65
Show # $type->currency $tier->a
    Class == "Stackable Currency"
    BaseType == "Divine Orb"
    SetTextColor 255 255 255
    SetBackgroundColor 190 30 30
Show # $type->currency $tier->t1
    Class "Currency"
    SetTextColor 255 255 255
    SetBackgroundColor 65 20 80
Show # unknown condition never matches
    UnidentifiedItemTier >= 1
    SetTextColor 9 9 9
"#;

    fn facts(class: &str, base: &str, rarity: &str, ilvl: u32) -> ItemFacts {
        ItemFacts { class: class.into(), base: base.into(), rarity: rarity.into(), item_level: ilvl, stack: 1, ..Default::default() }
    }

    #[test]
    fn every_content_theme_is_complete_readable_and_choosable() {
        for (word, ..) in CONTENT {
            let t = content_theme(word).unwrap();
            for (role, _) in ROLES {
                assert!(t.colors.iter().any(|(r, _)| r == role), "{word} lacks {role}");
            }
            assert!(contrast(t.rgb("accent"), t.rgb("surface")) >= 3.0, "{word} frame");
            assert!(contrast(t.rgb("gold"), t.rgb("surface-raised")) >= 4.5, "{word} prices");
            assert!(CHOICES.iter().any(|c| c.0 == *word), "{word} missing from Settings");
            assert!(word.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "saved as a plain word");
        }
        assert_eq!(content_theme("vaal-temple").unwrap().hex("surface"), "#120807");
        assert!(content_theme("runes-of-aldur").unwrap().extra_css.contains("box-shadow"));
        assert!(content_theme("delirium").unwrap().extra_css.is_empty());
        // Which theme carries which style lines (a mix-up guard).
        let style_of = |w: &str| CONTENT.iter().find(|c| c.0 == w).unwrap().7;
        assert_eq!(style_of("abyss"), STYLE_EDGED, "Wraeclast's borders, no cracks");
        assert_eq!(style_of("breach"), STYLE_EDGED);
        assert_eq!(style_of("runes-of-aldur"), STYLE_EDGED_GLOW);
        assert_eq!(style_of("wraeclast"), STYLE_WRAECLAST);
        assert_eq!(style_of("light"), STYLE_PLAIN);
        assert_eq!(style_of("dark"), STYLE_PLAIN);
        assert_eq!(CONTENT.iter().filter(|c| !c.7.is_empty()).count(), 6);
        let dk = content_theme("dark").unwrap();
        assert!(!is_light(&dk) && dk.hex("accent-bright") == "#3584e4");
        // Light reads as a light theme (GTK's light style, soft shadows).
        let l = content_theme("light").unwrap();
        assert!(is_light(&l) && luminance(l.rgb("shadow")) > 0.6);
        assert_eq!(l.hex("accent"), "#262434");
        assert_eq!(l.hex("accent-bright"), "#3584e4");
        // The top three (2026-11-22), then Wraeclast's overrides.
        assert_eq!(CHOICES[..3].iter().map(|c| c.0).collect::<Vec<_>>(), ["system", "filter", "user"]);
        let w = content_theme("wraeclast").unwrap();
        assert_eq!(w.hex("text-dim"), "#9a8f7a");
        assert_eq!(w.hex("track-on"), "#4d3f22");
        assert_eq!(w.hex("accent"), "#c19a3f");
        assert!(w.extra_css.contains("small-caps") && !w.extra_css.contains("background-image"));
        let mut cfg = crate::config::Config::default();
        cfg.theme = Some("breach".into());
        assert_eq!(chosen(&cfg).name, "Breach");
    }

    #[test]
    fn theme_files_read_colours_and_refuse_everything_else() {
        let light = "name = \"Light\"\nwindow = \"#f4f1ea\"\ncards = \"#ffffff\"\nframe = \"#5b48c8\"\nprices = \"#8a5a00\"\ntext = \"#1e1a2e\"\n";
        let t = user_theme_from_toml(light, "x").unwrap();
        assert_eq!(t.name, "Light");
        assert_eq!(t.hex("surface"), "#f4f1ea");
        for (role, _) in ROLES {
            assert!(t.colors.iter().any(|(r, _)| r == role), "lacks {role}");
        }
        // Light background: meaning colours turn dark enough to read.
        assert!(contrast(t.rgb("rarity-rare"), t.rgb("surface")) >= 3.0);
        assert!(t.extra_css.is_empty());
        assert!(is_light(&t) && !is_light(&theme_zero()));
        // Light themes get a soft shadow, not black.
        assert!(luminance(t.rgb("shadow")) > 0.6, "{}", t.hex("shadow"));
        // Glow and role overrides.
        let more = format!("{light}glow = true\n[roles]\n\"text-dim\" = \"#777777\"\n\"rarity-rare\" = \"#ffff77\"\n");
        let t = user_theme_from_toml(&more, "x").unwrap();
        assert!(t.extra_css.contains("box-shadow"));
        assert_eq!(t.hex("text-dim"), "#777777");
        assert!(contrast(t.rgb("rarity-rare"), t.rgb("surface")) >= 3.0, "an unreadable meaning colour is lifted");
        // Refusals, in plain words.
        let e = user_theme_from_toml(&format!("{light}font = \"Comic\"\n"), "x").unwrap_err();
        assert!(e.contains("font") && e.contains("colours and glow only"), "{e}");
        let e = user_theme_from_toml("window = \"#000000\"\n", "x").unwrap_err();
        assert!(e.contains("missing a colour"), "{e}");
        let e = user_theme_from_toml(&light.replace("#5b48c8", "purple"), "x").unwrap_err();
        assert!(e.contains("frame"), "{e}");
        let e = user_theme_from_toml(&format!("{light}[roles]\nsparkle = \"#ffffff\"\n"), "x").unwrap_err();
        assert!(e.contains("sparkle"), "{e}");
        // Name falls back to the file name.
        let unnamed = light.replace("name = \"Light\"\n", "");
        assert_eq!(user_theme_from_toml(&unnamed, "my-theme").unwrap().name, "my-theme");
    }

    #[test]
    fn style_lines_use_the_themes_own_colours() {
        let t = content_theme("expedition").unwrap();
        let css = theme_style(&t, "#price-panel { border-color: {{accent}}; color: {{text/0.5}}; }");
        assert!(css.contains(t.hex("accent")));
        assert!(css.contains("rgba("));
        assert!(theme_style(&t, "").is_empty());
    }

    #[test]
    fn swapping_colours_follows_roles_once() {
        let old = theme_zero();
        let new = from_palette("X", &Palette { bg: (1, 2, 3), fg: (200, 200, 200), card: None, accent: (9, 9, 9) });
        let text = format!("<span foreground=\"{}\">a</span> #zzzzzz #{}", old.hex("gold"), &old.hex("accent")[1..]);
        let out = swap_colours(&text, &old, &new);
        assert!(out.contains(new.hex("gold")));
        assert!(out.contains(new.hex("accent")));
        assert!(out.contains("#zzzzzz"), "non-colours untouched");
    }

    #[test]
    fn verdict_runs_rules_like_the_game() {
        let f = parse_filter(SAMPLE_FILTER);
        // Continue: the decorator's border carries into the matching rule.
        let v = f.verdict(&facts("Sceptres", "Omen Sceptre", "Rare", 84)).unwrap();
        assert_eq!(v.text, Some((245, 175, 0)));
        assert_eq!(v.border, Some((1, 2, 3)));
        // Below item level 82 the decorator doesn't apply.
        assert_eq!(f.verdict(&facts("Sceptres", "Omen Sceptre", "Rare", 70)).unwrap().border, None);
        // Twice corrupted is caught first.
        let mut tc = facts("Body Armours", "Corsair Coat", "Rare", 81);
        tc.twice_corrupted = true;
        tc.corrupted = true;
        assert_eq!(f.verdict(&tc).unwrap().text, Some((164, 234, 166)));
        // Exact base and class; currency.
        let d = f.verdict(&facts("Stackable Currency", "Divine Orb", "Currency", 0)).unwrap();
        assert_eq!(d.bg, Some((190, 30, 30)));
        // A Hide rule matches too (area level taken as 80): no colours.
        assert_eq!(f.verdict(&facts("Gloves", "Stocky Mitts", "Normal", 10)), Some(Look::default()));
        // Nothing matches a magic ring.
        assert_eq!(f.verdict(&facts("Rings", "Ruby Ring", "Magic", 50)), None);
    }

    #[test]
    fn a_cool_filter_wears_its_lead_colour() {
        // Mint leads (cool): mint-dark house, ice-blue frame, salmon prices.
        let mut text = String::new();
        for (c, n) in [("164 234 166", 6), ("184 205 255", 4), ("255 119 119", 2)] {
            for _ in 0..n {
                text.push_str(&format!("Show\n    Rarity Rare\n    SetTextColor {c}\n"));
            }
        }
        let (t, notes) = filter_theme(&parse_filter(&text));
        assert!(!is_warm(t.rgb("surface")) && luminance(t.rgb("surface")) < 0.1, "dark mint house");
        assert!(t.rgb("surface").1 > t.rgb("surface").0, "the house keeps mint's green");
        assert_eq!(t.hex("accent"), "#b8cdff");
        assert_eq!(t.hex("gold"), "#ff7777");
        assert!(notes.is_empty());
    }

    #[test]
    fn a_warm_filter_gets_a_near_black_house_and_plum_cards() {
        // Vaal's shape: red leads; currency labels blood red and plum.
        let mut text = String::new();
        for _ in 0..5 {
            text.push_str("Show # $type->currency $tier->c\n    SetTextColor 0 0 0\n    SetBackgroundColor 180 76 58\n");
        }
        for _ in 0..3 {
            text.push_str("Show # $type->currency $tier->a\n    SetTextColor 255 255 255\n    SetBackgroundColor 190 30 30\n");
        }
        text.push_str("Show # $type->currency $tier->t1\n    SetBackgroundColor 65 20 80\n");
        let (t, _) = filter_theme(&parse_filter(&text));
        assert_eq!(t.hex("surface"), "#0e0b0e", "near-black house");
        assert_eq!(t.rgb("accent").0, 190.max(t.rgb("accent").0), "blood-red frame (lightened only if needed)");
        let card = t.rgb("surface-raised");
        assert!(card.2 > card.1 && card.0 > card.1, "plum cards");
    }

    #[test]
    fn readability_check_lifts_dark_colours_and_says_so() {
        let mut text = String::new();
        for (c, n) in [("20 160 120", 5), ("120 20 160", 3), ("60 30 10", 2)] {
            for _ in 0..n {
                text.push_str(&format!("Show\n    SetTextColor {c}\n"));
            }
        }
        let (t, notes) = filter_theme(&parse_filter(&text));
        assert!(contrast(t.rgb("gold"), t.rgb("surface-raised")) >= 4.5);
        assert!(!notes.is_empty());
    }

    #[test]
    fn a_theme_missing_a_role_borrows_theme_zero() {
        let t = Theme { name: "Partial", colors: vec![("gold", "#123456")], extra_css: String::new() };
        assert_eq!(t.hex("gold"), "#123456");
        assert_eq!(t.hex("text"), "#eee9ff");
    }
}


