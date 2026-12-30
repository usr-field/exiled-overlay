use serde::Deserialize;
use std::fmt;
use std::path::PathBuf;

/// Where the panel shows. Tri-mode knob, backward compatible:
///   "auto"  — follow niri's focused output at trigger time. The game is the
///             focused window when the keybind fires, so the panel hooks to
///             whichever monitor the game is on. Default.
///   "DP-3"  — pin to a connector name (list them with `niri msg outputs`).
///   0 / 1   — legacy: raw index into GDK's monitor list.
#[derive(Debug, Clone)]
pub enum MonitorSel {
    Auto,
    Connector(String),
    Index(usize),
}

impl fmt::Display for MonitorSel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MonitorSel::Auto => f.write_str("auto"),
            MonitorSel::Connector(c) => write!(f, "{c}"),
            MonitorSel::Index(i) => write!(f, "{i}"),
        }
    }
}

impl<'de> Deserialize<'de> for MonitorSel {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct MonitorVisitor;
        impl<'de> serde::de::Visitor<'de> for MonitorVisitor {
            type Value = MonitorSel;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(r#""auto", a connector name like "DP-3", or a legacy integer index"#)
            }
            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<MonitorSel, E> {
                if s.eq_ignore_ascii_case("auto") {
                    Ok(MonitorSel::Auto)
                } else {
                    Ok(MonitorSel::Connector(s.to_string()))
                }
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<MonitorSel, E> {
                Ok(MonitorSel::Index(v.max(0) as usize))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<MonitorSel, E> {
                Ok(MonitorSel::Index(v as usize))
            }
        }
        deserializer.deserialize_any(MonitorVisitor)
    }
}

#[derive(Debug, Clone, Deserialize)]
// A setting missing from the file takes its default; the rest are kept
// (2026-12-26: a file missing one line used to count as unreadable).
#[serde(default)]
pub struct Config {
    /// League is DATA, never code: pinned here in config only (the panel's dropdown fills from the leagues endpoint). The default is Standard.
    pub league: String,
    pub category: String,
    /// Which output the panel shows on — see MonitorSel above.
    pub monitor: MonitorSel,
    /// How long poe.ninja data stays fresh before refetch.
    pub refresh_minutes: u64,
    /// Wait after injecting Ctrl+C before reading the clipboard.
    pub inject_delay_ms: u64,
    /// Optional POESESSID cookie — friendlier trade rate limits when set.
    #[serde(default)]
    pub poesessid: Option<String>,
    /// Panel size the user chose with the resize grip (logical pixels):
    /// width of the panel and height of the mod list. Unset = the built-in
    /// layout. Written by the grip on release; never edited by hand needed.
    #[serde(default)]
    pub panel_width: Option<i32>,
    #[serde(default)]
    pub panel_height: Option<i32>,
    /// Height of the Price Results list, set by dragging its title bar.
    #[serde(default)]
    pub results_height: Option<i32>,
    /// Keep the panel's sizes across closes and restarts (Settings →
    /// General). Off: every open starts at the built-in size (2026-11-18).
    #[serde(default)]
    pub remember_size: bool,
    /// How many searches History keeps (Settings → History). Unset = 20.
    #[serde(default)]
    pub history_size: Option<usize>,
    /// Panel opacity in percent, 20–100 (Settings → Appearance and the
    /// bottom-left slider). Unset = 100.
    #[serde(default)]
    pub opacity: Option<u8>,
    /// Never download item pictures (Settings → Storage, 2026-11-18). Off by default: pictures are fetched from results.
    #[serde(default)]
    pub skip_item_pictures: bool,
    /// Where the panel opens: "left", "centre" or "right", along the top
    /// (Settings → General → Default panel position). Unset = centre.
    #[serde(default)]
    pub panel_home: Option<String>,
    /// Which desktop this is (Settings → General → Desktop, 2026-12-27):
    /// unset or "auto" = detected at start; "niri" or "kde" pins it.
    #[serde(default)]
    pub desktop: Option<String>,
    /// Show an icon in the desktop's tray (Settings → Startup). Off by
    /// default (brief item 6). Never means starting with the desktop.
    #[serde(default)]
    pub tray_icon: bool,
    /// Settings → Startup: a small window at the top of the screen for
    /// about three seconds saying the overlay is running
    /// (`crate::started_notice`). On by default.
    #[serde(default = "yes")]
    pub show_started_notice: bool,
    /// Settings → Window (2026-11-20): what the overlay remembers
    /// between opens. All on by default; the remembered state itself lives
    /// in ui-state.json (`crate::ui_state`), not here.
    /// History / Market reopen if they were open when the panel closed.
    #[serde(default = "yes")]
    pub remember_side_panel: bool,
    /// The Market reopens on its last tab and group.
    #[serde(default = "yes")]
    pub remember_market_view: bool,
    /// History folders that were open stay open.
    #[serde(default = "yes")]
    pub remember_history_folders: bool,
    /// Settings → History (2026-11-20): search cards opened
    /// inside a History folder stay open.
    #[serde(default = "yes")]
    pub remember_history_searches: bool,
    /// Settings → History (2026-12-23): after a search, History
    /// opens that item's folder (and closes the one it opened before).
    #[serde(default = "yes")]
    pub history_open_latest: bool,
    /// Settings → Price check (2026-12-23): when your filters find
    /// nothing, search again looser (numbers dropped, then the base type
    /// alone). Off: only your filters, and nothing found says ZERO.
    #[serde(default = "yes")]
    pub relax_search: bool,
    /// Settings → Window (2026-12-25): a middle click anywhere on
    /// the panel closes it, like Ctrl+Alt+x. A mouse click, so the game
    /// still keeps the keyboard. Inside a text box it pastes as usual.
    #[serde(default = "yes")]
    pub middle_click_close: bool,
    /// Settings → Window, declutter (2026-11-20 law): the Market
    /// and History buttons can be hidden by someone who only wants
    /// press-key-see-price. On by default.
    /// The first install guide has been seen (finished, skipped or closed).
    /// Until then it shows at start (`crate::first_install`).
    #[serde(default)]
    pub first_install_done: bool,
    #[serde(default = "yes")]
    pub show_market: bool,
    #[serde(default = "yes")]
    pub show_history: bool,
    /// Settings → Notifications (2026-11-21). The main switch:
    /// off silences every notice (the test button still works).
    #[serde(default = "yes")]
    pub notify_all: bool,
    /// Key bind notices (saved, undone, clashes): on by default — they
    /// rescue a user whose key change went wrong.
    #[serde(default = "yes")]
    pub notify_keybinds: bool,
    /// Trade account notices (the POESESSID stopped working): on by default.
    #[serde(default = "yes")]
    pub notify_trade_account: bool,
    /// Market alerts (a starred item moves more than `market_alert_pct`):
    /// off by default. Not active yet: it needs background poe.ninja
    /// checks, which wait on the design background rule.
    #[serde(default)]
    pub notify_market_alerts: bool,
    /// Sales notices (2026-12-21): off by default; only with a
    /// POESESSID. While on and the game is closed, the overlay checks the
    /// trade site for your own sales (`sales::Watcher`).
    #[serde(default)]
    pub notify_sales: bool,
    /// Market alerts' threshold, percent. Unset = 25.
    #[serde(default)]
    pub market_alert_pct: Option<i64>,
    /// Settings → Appearance → Theme: "zero" or "system" (`crate::theme`).
    /// Unset = System (2026-11-21).
    #[serde(default)]
    pub theme: Option<String>,
    /// The loot filter applied as a theme: a file name in the filters
    /// folder (`crate::theme::filters_dir`).
    #[serde(default)]
    pub theme_filter: Option<String>,
    /// The user theme file applied: a file name in the themes folder
    /// (`crate::theme::themes_dir`).
    #[serde(default)]
    pub theme_user: Option<String>,
    /// Settings → Market (2026-11-20). The tab the Market opens
    /// on: "last", "movers", "busiest", "watchlist", "all". Unset = last.
    #[serde(default)]
    pub market_start: Option<String>,
    /// Prices in: "auto" (div, or ex when under 1 div), "div", "ex",
    /// "chaos". Unset = auto.
    #[serde(default)]
    pub market_prices: Option<String>,
    /// Rows in Movers and Busiest: 10, 15 or 25. Unset = 15.
    #[serde(default)]
    pub market_rows: Option<usize>,
    /// Movers' minimum traded: "half", "1", "5", "10" (divines). Unset = 1.
    #[serde(default)]
    pub market_threshold: Option<String>,
}

fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            league: "Standard".into(),
            category: "Currency".into(),
            monitor: MonitorSel::Auto,
            refresh_minutes: 30,
            // 250 was an early-development value; 100 since 2026-11-18. Settings → Price check changes it.
            inject_delay_ms: 100,
            poesessid: None,
            panel_width: None,
            panel_height: None,
            results_height: None,
            remember_size: false,
            history_size: None,
            opacity: None,
            skip_item_pictures: false,
            panel_home: None,
            desktop: None,
            tray_icon: false,
            show_started_notice: true,
            remember_side_panel: true,
            remember_market_view: true,
            remember_history_folders: true,
            remember_history_searches: true,
            history_open_latest: true,
            relax_search: true,
            middle_click_close: true,
            show_market: true,
            first_install_done: false,
            show_history: true,
            notify_all: true,
            notify_keybinds: true,
            notify_trade_account: true,
            notify_market_alerts: false,
            notify_sales: false,
            market_alert_pct: None,
            theme: None,
            theme_filter: None,
            theme_user: None,
            market_start: None,
            market_prices: None,
            market_rows: None,
            market_threshold: None,
        }
    }
}

pub(crate) const DEFAULT_TOML: &str = r#"# exiled-overlay configuration
# The league lives here, never in code. The panel's league dropdown
# sets it, so you won't need to edit this file for it.
league = "Standard"
category = "Currency"

# Where the panel shows:
#   "auto"  — follow the monitor the game is on (resolved via niri's focused
#             output at keybind time — recommended)
#   "DP-3"  — pin to a specific output connector (list: `niri msg outputs`)
#   0 / 1   — legacy: raw index into the monitor list
monitor = "auto"

# poe.ninja data freshness window.
refresh_minutes = 30

# Milliseconds to wait before the overlay presses the copy keys, so the
# price-check key bind is let go first.
inject_delay_ms = 100

# Optional: your POESESSID (visible in pathofexile.com cookies when logged in)
# buys friendlier trade-rate limits. Save it in Settings → Trade account,
# which keeps it in its own private file. A line here still works, but it
# is moved into that file the next time the overlay starts.
# poesessid = ""
"#;

pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join("exiled-overlay")
        .join("config.toml")
}

pub fn load() -> Config {
    let path = config_path();
    match std::fs::read(&path) {
        // First run: drop a default file so the user can see/edit it (owner
        // only, in a folder closed to others: `crate::private_files`). The
        // only time the overlay writes a whole settings file of its own.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = crate::private_files::write(&path, DEFAULT_TOML.as_bytes());
            note_problem(None);
            Config::default()
        }
        Err(e) => {
            note_problem(Some(problem_text(&[FileProblem { line: None, key: None, why: Why::Unopenable(e.to_string()) }], true)));
            existing_user(Config::default())
        }
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => {
                note_problem(Some(problem_text(&[FileProblem { line: None, key: None, why: Why::NotText }], true)));
                existing_user(Config::default())
            }
            Ok(text) => {
                let read = read_settings(&text);
                if read.problems.is_empty() {
                    note_problem(None);
                    read.config
                } else {
                    note_problem(Some(problem_text(&read.problems, read.all_defaults)));
                    existing_user(read.config)
                }
            }
        },
    }
}

// ------------------------------------------- a settings file with a problem --
// 2026-12-26: a config.toml that couldn't be read used to be replaced by the
// default file at start, losing every other setting. Now the user's file is
// NEVER written while it has a problem:
// - a missing line takes that setting's default, the rest are kept;
// - a line that is badly written (opacity = high) or whose value can't be
//   used (opacity = "high") is set aside: that setting takes its default,
//   the rest are kept (so the league and the tray icon stay);
// - a file that can't be opened, isn't text, or has more than 32 bad
//   lines runs on the defaults, this start only;
// - every save (Settings, league, window size) is held back until the file
//   reads cleanly again (`editable_text`);
// - the user is told which line and setting: a desktop notification at
//   start, a card in Settings → General, a log line.

/// One thing wrong in the settings file.
#[derive(Debug, Clone, PartialEq)]
pub struct FileProblem {
    /// Line number in the file (from 1), when known.
    pub line: Option<usize>,
    /// The setting's name on that line, when it has a plain one.
    pub key: Option<String>,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Why {
    /// Not written the way a settings file is (quotes, the = sign).
    Written,
    /// The value can't be used; what it should be, in plain words.
    Value(String),
    /// The file is there but couldn't be opened.
    Unopenable(String),
    /// Not plain text.
    NotText,
}

/// What reading a settings file gave: the settings to use, what was wrong,
/// and whether everything fell back to the defaults.
pub struct ReadSettings {
    pub config: Config,
    pub problems: Vec<FileProblem>,
    pub all_defaults: bool,
}

/// Read settings text, setting aside lines that can't be used. Pure (no
/// file, no writing), for testing.
pub fn read_settings(text: &str) -> ReadSettings {
    // One line at a time is set aside, whatever is wrong with it: badly
    // written (`opacity = high`, a missing quote) or a value that can't be
    // used (`opacity = "high"`). Only that setting takes its default; the
    // rest, the tray icon and the league included, are kept (2026-12-26:
    // a badly written line used to send the WHOLE file to the defaults,
    // and the tray icon, off by default, disappeared).
    // (line number in the file, line) still in use.
    let mut kept: Vec<(usize, &str)> = text.lines().enumerate().map(|(i, l)| (i + 1, l)).collect();
    let mut problems = Vec::new();
    for _ in 0..32 {
        let now: String = kept.iter().map(|(_, l)| format!("{l}\n")).collect();
        match toml::from_str::<Config>(&now) {
            Ok(config) => return ReadSettings { config, problems, all_defaults: false },
            Err(e) => {
                let why = if now.parse::<toml::Table>().is_err() { Why::Written } else { Why::Value(should_be(e.message())) };
                let at = e.span().map(|s| line_of(&now, s.start) - 1).filter(|&i| i < kept.len());
                let Some(i) = at else {
                    problems.push(FileProblem { line: None, key: None, why });
                    break;
                };
                let (line, l) = kept.remove(i);
                problems.push(FileProblem { line: Some(line), key: key_of(l), why });
            }
        }
    }
    ReadSettings { config: Config::default(), problems, all_defaults: true }
}

/// Which line (from 1) a byte position falls on.
fn line_of(text: &str, byte: usize) -> usize {
    let end = (0..=byte.min(text.len())).rev().find(|&b| text.is_char_boundary(b)).unwrap_or(0);
    text[..end].matches('\n').count() + 1
}

/// The setting's name on a line, if it is a plain one (never the value:
/// a broken cookie line must not end up in a message or a log).
fn key_of(line: &str) -> Option<String> {
    let k = line.split('=').next()?.trim();
    (line.contains('=') && !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')).then(|| k.to_string())
}

/// What the value should be, in plain words, from the reader's message.
/// Never repeats the value itself.
fn should_be(message: &str) -> String {
    let first = message.lines().next().unwrap_or("").trim();
    let expected = first.rsplit_once("expected ").map(|(_, e)| e.trim()).unwrap_or("");
    let numbers = ["u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize"];
    if numbers.contains(&expected) {
        "a whole number".into()
    } else if expected == "f32" || expected == "f64" {
        "a number".into()
    } else if expected == "a boolean" {
        "true or false".into()
    } else if expected == "a string" {
        "text in quotes".into()
    } else if let Some(list) = expected.strip_prefix("one of ") {
        format!("one of {}", list.replace('`', "\""))
    } else if !expected.is_empty() {
        expected.to_string()
    } else {
        "something else".into()
    }
}

/// The message the user sees (notification, Settings, log).
pub fn problem_text(problems: &[FileProblem], all_defaults: bool) -> String {
    let file = config_path().display().to_string();
    let home = std::env::var("HOME").unwrap_or_default();
    let file = match file.strip_prefix(&home) {
        Some(rest) if !home.is_empty() => format!("~{rest}"),
        _ => file,
    };
    let what = |p: &FileProblem| -> String {
        let place = match (p.line, &p.key) {
            (Some(n), Some(k)) => format!("line {n} ({k})"),
            (Some(n), None) => format!("line {n}"),
            (None, Some(k)) => k.clone(),
            (None, None) => "one line".into(),
        };
        match &p.why {
            Why::Written => format!("{place} isn't written correctly: check its quotes and the = sign"),
            Why::Value(v) => format!("{place} should be {v}"),
            Why::Unopenable(e) => format!("it can't be opened ({e})"),
            Why::NotText => "it holds characters that aren't plain text".into(),
        }
    };
    let mut list: Vec<String> = problems.iter().take(3).map(what).collect();
    if problems.len() > 3 {
        list.push(format!("and {} more lines", problems.len() - 3));
    }
    let mut out = format!("Your settings file ({file}) has a problem: {}.", list.join("; "));
    if all_defaults {
        out.push_str(" The overlay is using its default settings this time.");
    } else if problems.len() == 1 {
        out.push_str(" That setting uses its default this time; your other settings are kept.");
    } else {
        out.push_str(" Those settings use their defaults this time; your other settings are kept.");
    }
    out.push_str(" Your file was not changed, and changes made in Settings aren't saved until it's fixed. Fix it, then restart the overlay.");
    out
}

/// A user whose settings file exists isn't new: the first-install guide
/// stays closed even when the line saying so couldn't be read.
fn existing_user(mut c: Config) -> Config {
    c.first_install_done = true;
    c
}

static PROBLEM: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Remember the latest reading's problem; log it once (not on every read).
fn note_problem(p: Option<String>) {
    let mut now = PROBLEM.lock().unwrap_or_else(|e| e.into_inner());
    if *now != p {
        match &p {
            Some(m) => eprintln!("[config] {m}"),
            None if now.is_some() => eprintln!("[config] the settings file reads cleanly again"),
            None => {}
        }
        *now = p;
    }
}

/// The settings file's problem, in plain words, if it has one.
pub fn problem() -> Option<String> {
    PROBLEM.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The settings text a save may change: the file as it is, or the default
/// text when there is no file yet. None (nothing saved) while the file has
/// a problem: the user's file is never written then.
fn editable_text(what: &str) -> Option<String> {
    editable_text_at(&config_path(), what)
}

fn editable_text_at(path: &std::path::Path, what: &str) -> Option<String> {
    match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(DEFAULT_TOML.to_string()),
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) if read_settings(&text).problems.is_empty() => Some(text),
            _ => {
                eprintln!("[config] {what} not saved: the settings file has a problem (Settings → General says which line)");
                None
            }
        },
        Err(_) => {
            eprintln!("[config] {what} not saved: the settings file can't be opened");
            None
        }
    }
}

/// Save the whole settings file, readable by its owner only (written to a
/// temporary copy, then swapped in).
fn write_config(text: &str) -> std::io::Result<()> {
    crate::private_files::write(&config_path(), text.as_bytes())
}

// ------------------------------------------------------ panel size (grip) --
// Same rules as the league save below: rewrite only our own lines, keep
// every comment and key, atomic write, never panic, never block a check.

/// Set top-level `key = value` lines in TOML text. Existing lines are
/// replaced in place; missing keys are PREPENDED (appending could land
/// them inside a [table] if one is ever added). Pure, for testing.
pub fn upsert_toml_keys<T: std::fmt::Display>(text: &str, pairs: &[(&str, T)]) -> String {
    let is_key = |line: &str, key: &str| {
        let t = line.trim_start();
        t.strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('='))
    };
    let mut out = String::with_capacity(text.len() + 64);
    let mut done = vec![false; pairs.len()];
    for line in text.lines() {
        match pairs.iter().position(|(k, _)| is_key(line, k)) {
            Some(i) if !done[i] => {
                out.push_str(&format!("{} = {}\n", pairs[i].0, pairs[i].1));
                done[i] = true;
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    let missing: String = pairs
        .iter()
        .zip(&done)
        .filter(|(_, d)| !**d)
        .map(|((k, v), _)| format!("{k} = {v}\n"))
        .collect();
    missing + &out
}

/// Height is optional: resizing while the panel shows a one-line message
/// (no mod list) changes the width only.
pub fn save_panel_size(width: i32, height: Option<i32>) {
    let mut pairs = vec![("panel_width", width as i64)];
    if let Some(h) = height {
        pairs.push(("panel_height", h as i64));
    }
    save_numbers(&pairs);
}

/// Write one on/off setting into config.toml.
pub fn save_bool(key: &str, value: bool) {
    let Some(text) = editable_text(key) else { return };
    let out = upsert_toml_keys(&text, &[(key, value)]);
    if let Err(e) = write_config(&out) {
        eprintln!("warning: saving {key} failed: {e}");
    }
}

/// Write one word setting into config.toml, quoted (`panel_home = "right"`).
/// Only plain words: anything else is refused, so the file stays valid.
pub fn save_word(key: &str, value: &str) {
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return;
    }
    let Some(text) = editable_text(key) else { return };
    let out = upsert_toml_keys(&text, &[(key, format!("\"{value}\""))]);
    if let Err(e) = write_config(&out) {
        eprintln!("warning: saving {key} failed: {e}");
    }
}

/// Write one free-text setting (a file name) into config.toml, properly
/// quoted so any name keeps the file valid.
pub fn save_text(key: &str, value: &str) {
    let Some(text) = editable_text(key) else { return };
    let out = upsert_toml_keys(&text, &[(key, toml::Value::String(value.to_string()).to_string())]);
    if let Err(e) = write_config(&out) {
        eprintln!("warning: saving {key} failed: {e}");
    }
}

/// Write whole-number layout settings into config.toml (other lines and
/// comments untouched; written to a temporary file, then swapped in).
pub fn save_numbers(pairs: &[(&str, i64)]) {
    let Some(text) = editable_text("the window size") else { return };
    let out = upsert_toml_keys(&text, pairs);
    if let Err(e) = write_config(&out) {
        eprintln!("warning: panel size save failed: {e}");
    }
}

#[cfg(test)]
mod settings_problem_tests {
    use super::*;

    #[test]
    fn a_missing_line_takes_its_default_and_the_rest_are_kept() {
        let text: String = DEFAULT_TOML
            .lines()
            .filter(|l| !l.starts_with("inject_delay_ms") && !l.starts_with("league") && !l.starts_with("refresh_minutes"))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
            + "remember_size = true\nrefresh_minutes = 45\n";
        let r = read_settings(&text);
        assert!(r.problems.is_empty(), "a missing line is not a problem");
        assert_eq!(r.config.inject_delay_ms, 100, "missing: its default");
        assert_eq!(r.config.league, "Standard", "missing: its default");
        assert!(r.config.remember_size, "the rest kept");
        assert_eq!(r.config.refresh_minutes, 45, "the rest kept");
        // Even a file with a single line reads.
        let r = read_settings("league = \"Rise of the Abyssal\"\n");
        assert!(r.problems.is_empty());
        assert_eq!(r.config.league, "Rise of the Abyssal");
    }

    #[test]
    fn a_wrong_value_sets_only_that_setting_aside() {
        // A badly written line (no quotes) is set aside on its own too:
        // a real case, `opacity = high` on line 18, took the tray
        // icon away with the rest of the file.
        let text = "league = \"Rise of the Abyssal\"\ntray_icon = true\nopacity = high\nremember_size = true\n";
        let r = read_settings(text);
        assert!(!r.all_defaults);
        assert_eq!(r.problems, vec![FileProblem { line: Some(3), key: Some("opacity".into()), why: Why::Written }]);
        assert!(r.config.tray_icon, "the tray icon stays");
        assert_eq!(r.config.league, "Rise of the Abyssal");
        assert!(r.config.remember_size);
        assert_eq!(r.config.opacity, None);
        // A missing quote on the last line: only that line goes.
        let r = read_settings("league = \"Rise of the Abyssal\"\ntray_icon = true\npanel_home = \"right\n");
        assert_eq!(r.problems, vec![FileProblem { line: Some(3), key: Some("panel_home".into()), why: Why::Written }]);
        assert!(r.config.tray_icon);
        assert_eq!(r.config.league, "Rise of the Abyssal");
        // A mix of both kinds.
        let r = read_settings("opacity = high\ntray_icon = 1\nremember_size = true\n");
        assert_eq!(r.problems.len(), 2);
        assert!(r.config.remember_size);

        let text = "league = \"Rise of the Abyssal\"\nopacity = \"high\"\nremember_size = true\ntray_icon = 1\n";
        let r = read_settings(text);
        assert!(!r.all_defaults);
        assert_eq!(
            r.problems,
            vec![
                FileProblem { line: Some(2), key: Some("opacity".into()), why: Why::Value("a whole number".into()) },
                FileProblem { line: Some(4), key: Some("tray_icon".into()), why: Why::Value("true or false".into()) },
            ]
        );
        assert_eq!(r.config.league, "Rise of the Abyssal", "the league is kept");
        assert!(r.config.remember_size, "the rest kept");
        assert_eq!(r.config.opacity, None, "the bad one takes its default");
        assert!(!r.config.tray_icon);
    }

    #[test]
    fn the_message_names_the_line_and_never_shows_a_value() {
        let cookie = "abcdef0123456789abcdef0123456789";
        // A broken cookie line (no closing quote): the value stays out.
        let r = read_settings(&format!("league = \"Standard\"\npoesessid = \"{cookie}\n"));
        let m = problem_text(&r.problems, r.all_defaults);
        assert!(!m.contains(cookie), "{m}");
        assert!(m.contains("line 2 (poesessid) isn't written correctly"), "{m}");
        assert!(m.contains("That setting uses its default this time"), "{m}");
        // A cookie written as a number: still never shown.
        let r = read_settings("poesessid = 1234567890123456\n");
        let m = problem_text(&r.problems, r.all_defaults);
        assert!(!m.contains("1234567890123456"), "{m}");
        assert!(m.contains("line 1 (poesessid) should be text in quotes"), "{m}");
        assert!(m.contains("your other settings are kept"), "{m}");
        assert!(m.contains("Your file was not changed"), "{m}");
    }

    #[test]
    fn saves_are_held_back_while_the_file_has_a_problem() {
        let d = std::env::temp_dir().join(format!("overlay-config-hold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("config.toml");
        assert_eq!(editable_text_at(&f, "x").as_deref(), Some(DEFAULT_TOML), "no file yet: the default text");
        std::fs::write(&f, "league = \"A\"\n").unwrap();
        assert_eq!(editable_text_at(&f, "x").as_deref(), Some("league = \"A\"\n"), "a short file is fine");
        std::fs::write(&f, "league = \"A\nopacity = 5\n").unwrap();
        assert_eq!(editable_text_at(&f, "x"), None, "broken: nothing is saved");
        std::fs::write(&f, "opacity = \"high\"\n").unwrap();
        assert_eq!(editable_text_at(&f, "x"), None, "a wrong value: nothing is saved");
        std::fs::write(&f, [0xff, 0xfe, b'\n']).unwrap();
        assert_eq!(editable_text_at(&f, "x"), None, "not text: nothing is saved");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_that_is_not_settings_at_all_runs_on_the_defaults() {
        let junk: String = (0..40).map(|i| format!("this is line {i} of something else\n")).collect();
        let r = read_settings(&junk);
        assert!(r.all_defaults);
        let m = problem_text(&r.problems, r.all_defaults);
        assert!(m.contains("and 29 more lines"), "{m}");
        assert!(m.contains("default settings this time"), "{m}");
    }

    #[test]
    fn plain_words_for_what_a_value_should_be() {
        assert_eq!(should_be("invalid type: string \"x\", expected u64"), "a whole number");
        assert_eq!(should_be("invalid type: integer `1`, expected a boolean"), "true or false");
        assert_eq!(should_be("invalid type: integer `1`, expected a string"), "text in quotes");
        assert_eq!(should_be("weird"), "something else");
        // The monitor setting's own wording passes through.
        let r = read_settings("monitor = true\n");
        assert_eq!(r.problems.len(), 1);
        let Why::Value(v) = &r.problems[0].why else { panic!() };
        assert!(v.contains("auto"), "{v}");
    }
}

#[cfg(test)]
mod panel_size_save_tests {
    use super::*;

    #[test]
    fn replaces_in_place_and_keeps_comments() {
        let text = "# hi\nleague = \"Standard\"\npanel_width = 500\n# tail\npanel_height = 300\n";
        let out = upsert_toml_keys(text, &[("panel_width", 720), ("panel_height", 410)]);
        assert_eq!(out, "# hi\nleague = \"Standard\"\npanel_width = 720\n# tail\npanel_height = 410\n");
    }

    #[test]
    fn missing_keys_go_on_top_and_the_file_still_parses() {
        let out = upsert_toml_keys(DEFAULT_TOML, &[("panel_width", 640), ("panel_height", 380)]);
        assert!(out.starts_with("panel_width = 640\npanel_height = 380\n"));
        let c: Config = toml::from_str(&out).expect("still valid config");
        assert_eq!((c.panel_width, c.panel_height), (Some(640), Some(380)));
        // A look-alike key is not touched.
        let out = upsert_toml_keys("panel_width_old = 1\n", &[("panel_width", 2)]);
        assert_eq!(out, "panel_width = 2\npanel_width_old = 1\n");
        // On/off settings write the same way and read back.
        let out = upsert_toml_keys(DEFAULT_TOML, &[("remember_size", true)]);
        let c: Config = toml::from_str(&out).expect("still valid config");
        assert!(c.remember_size);
        assert!(!Config::default().remember_size, "off unless the user turns it on");
        // Item pictures are fetched unless the user switches them off.
        assert!(!Config::default().skip_item_pictures);
        assert!(!Config::default().tray_icon, "tray icon off by default");
        // Copy delay: 100 ms for new installs (2026-11-18), in the
        // built-in default and the starter file alike.
        assert_eq!(Config::default().inject_delay_ms, 100);
        assert_eq!(toml::from_str::<Config>(DEFAULT_TOML).unwrap().inject_delay_ms, 100);
        let out = upsert_toml_keys(DEFAULT_TOML, &[("skip_item_pictures", true)]);
        assert!(toml::from_str::<Config>(&out).unwrap().skip_item_pictures);
        // A word setting is written quoted and reads back.
        let out = upsert_toml_keys(DEFAULT_TOML, &[("panel_home", "\"right\"".to_string())]);
        assert_eq!(toml::from_str::<Config>(&out).unwrap().panel_home.as_deref(), Some("right"));
    }
}

// ------------------------------------------------------- league switcher --
// Persistence for the panel league dropdown.
// Rewrites ONLY the `league = "..."` line of config.toml — every comment
// and every other key survives untouched. Atomic write (tmp + rename),
// the same pattern as the stats catalog cache. Never panics: a failed
// save logs a warning and degrades to "pick the league again", because
// persistence failure must never kill a price check.

pub fn save_league(league: &str) {
    // League names come from the live GGG endpoint. Strip the two
    // characters that could break TOML rather than trying to escape them
    // (probe first, code second; no escaping layer needed here).
    let league: String = league
        .chars()
        .filter(|c| *c != '"' && *c != '\\')
        .collect();
    let Some(text) = editable_text("the league") else { return };

    let mut out = String::with_capacity(text.len() + 32);
    let mut replaced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if !replaced && trimmed.starts_with("league") && trimmed.contains('=') {
            out.push_str("league = \"");
            out.push_str(&league);
            out.push_str("\"\n");
            replaced = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !replaced {
        // Config predates the league key entirely — prepend it.
        out.insert_str(0, &format!("league = \"{league}\"\n"));
    }

    if let Err(e) = write_config(&out) {
        eprintln!("warning: league save failed: {e}");
    }
}
