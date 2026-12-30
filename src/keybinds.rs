// Key binds: record and apply (design locked 2026-11-19).
//
// The overlay keeps its two binds in a file of its own,
// ~/.config/exiled-overlay/niri-binds.kdl, and adds ONE line to the top of
// the user's Niri config, once, with permission, that pulls that file in.
// After that only our own file is ever rewritten.
//
// Why the top: Niri lets the LAST bind it reads win, silently (tested 2026-11-19). At the top, any clash we fail to spot goes the user's way:
// their bind works, ours goes quiet, the confirm test fails and the change
// reverts by itself. The overlay yields; the user never does.
//
// This file is the logic only: read the config (following includes), find
// clashes, check with `niri validate`, write safely, and undo. The Settings
// page lives in keybinds_ui.rs.
//
// KDE Plasma (2026-12-27): the same flow, the same 20-second confirm test
// and the same undo, but the keys are registered with KDE's own shortcut
// service instead of a file (`kde_keys.rs`). The steps below that differ
// say so; the pages don't need to know which desktop it is, apart from
// their wording (`where_keys_live`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Which of the overlay's two keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Price,
    Close,
}

impl Kind {
    pub fn flag(self) -> &'static str {
        match self {
            Kind::Price => "--price-check",
            Kind::Close => "--dismiss",
        }
    }
    /// "price-check key" / "close key", for messages.
    pub fn words(self) -> &'static str {
        match self {
            Kind::Price => "price-check key",
            Kind::Close => "close key",
        }
    }
    pub fn other(self) -> Kind {
        match self {
            Kind::Price => Kind::Close,
            Kind::Close => Kind::Price,
        }
    }
}

/// The program Niri runs for our binds.
const PROGRAM: &str = "exiled-overlay";

/// What the keys call. The plain name when it finds THIS program on the
/// search path (it survives rebuilds and moves); otherwise this program's
/// full location, so keys written from an app-launcher start still find it
/// when ~/.local/bin isn't on Niri's search path (2026-11-22).
fn program() -> String {
    if cfg!(test) {
        return PROGRAM.to_string();
    }
    let exe = std::env::current_exe().ok();
    let on_path = std::env::var_os("PATH")
        .and_then(|p| std::env::split_paths(&p).map(|d| d.join(PROGRAM)).find(|f| f.is_file()));
    choose_program(exe.as_deref(), on_path.as_deref())
}

/// The choice itself: the name when the search path's copy is this very
/// program (links followed), else this program's full location.
fn choose_program(exe: Option<&Path>, on_path: Option<&Path>) -> String {
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    };
    match (exe, on_path) {
        (Some(e), Some(p)) if same(e, p) => PROGRAM.to_string(),
        (Some(e), _) => kdl_escape(&e.display().to_string()),
        (None, _) => PROGRAM.to_string(),
    }
}

/// A path inside a KDL string: backslashes and quotes escaped.
fn kdl_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// On KDE Plasma the keys live in KDE's shortcut service. Tests always
/// take the Niri road (they must never change the desktop's keys).
pub fn on_kde() -> bool {
    !cfg!(test) && *crate::desktop::current() == crate::desktop::Desktop::Kde
}

/// Where the keys are kept, for messages: "your Niri config" / "KDE's
/// shortcut settings".
pub fn where_keys_live() -> &'static str {
    if on_kde() {
        "KDE's shortcut settings"
    } else {
        "your Niri config"
    }
}

/// The desktop the keys are set up in, for messages.
pub fn desktop_name() -> &'static str {
    if on_kde() {
        "KDE Plasma"
    } else {
        "Niri"
    }
}

/// How long the user has to confirm a new key before it changes back.
// 2026-11-19: 20 s, not 2 min — the whole test takes about 5 s, and a
// key that doesn't work should come back quickly.
pub const CONFIRM_SECS: u64 = 20;
/// Built-in keys, used when nothing is bound yet.
pub const DEFAULT_PRICE: &str = "d";
pub const DEFAULT_CLOSE: &str = "x";

// ------------------------------------------------------------------ paths --

/// Where everything lives. A struct so tests can point it at a scratch folder.
#[derive(Debug, Clone)]
pub struct Paths {
    /// The user's main Niri config.
    pub niri_config: PathBuf,
    /// The overlay's own config folder.
    pub our_dir: PathBuf,
    pub home: PathBuf,
}

impl Paths {
    /// Gate 2, "detect, never assume": NIRI_CONFIG if set (that is what
    /// Niri itself reads), else the standard place. Niri 26.04 has no way
    /// to report the loaded path (probe 2026-11-19), so the page shows it.
    pub fn detect() -> Paths {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let niri_config = match std::env::var("NIRI_CONFIG") {
            Ok(p) if !p.trim().is_empty() => PathBuf::from(p),
            _ => dirs::config_dir().unwrap_or_else(|| home.join(".config")).join("niri").join("config.kdl"),
        };
        let our_dir = crate::config::config_path().parent().map(Path::to_path_buf).unwrap_or_else(|| home.join(".config/exiled-overlay"));
        Paths { niri_config, our_dir, home }
    }
    pub fn binds_file(&self) -> PathBuf {
        self.our_dir.join("niri-binds.kdl")
    }
    fn pending_file(&self) -> PathBuf {
        self.our_dir.join("keybind-pending.json")
    }
    fn backup_file(&self) -> PathBuf {
        self.our_dir.join("niri-config-backup.kdl")
    }
    /// The path as written in the include line: "~/…" when under home.
    pub fn include_path(&self) -> String {
        let f = self.binds_file();
        match f.strip_prefix(&self.home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => f.display().to_string(),
        }
    }
    /// The two lines we put at the top of the user's config.
    pub fn include_block(&self) -> String {
        format!(
            "// Exiled Overlay key binds (exiled-overlay, Settings → Key binds). Delete the next line to undo.\ninclude optional=true \"{}\"\n\n",
            self.include_path()
        )
    }
}

// ------------------------------------------------------------- KDL reader --
// Not a full KDL interpreter (design gate 3): enough to read nodes, strings,
// properties, children and comments, so that `include` and `binds` can be
// found anywhere. Anything it doesn't understand is an error, and the
// caller stops ("couldn't fully read your config").

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub args: Vec<String>,
    pub props: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Open,
    Close,
    End, // ; or newline
    Eq,
    SlashDash,
}

fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let c: Vec<char> = src.chars().collect();
    let mut out = vec![];
    let (mut i, mut line) = (0usize, 1usize);
    while i < c.len() {
        let ch = c[i];
        let next = c.get(i + 1).copied();
        match ch {
            '\n' => {
                out.push((Tok::End, line));
                line += 1;
                i += 1;
            }
            ';' => {
                out.push((Tok::End, line));
                i += 1;
            }
            ' ' | '\t' | '\r' | '\u{feff}' => i += 1,
            '{' => {
                out.push((Tok::Open, line));
                i += 1;
            }
            '}' => {
                out.push((Tok::Close, line));
                i += 1;
            }
            '=' => {
                out.push((Tok::Eq, line));
                i += 1;
            }
            '/' if next == Some('/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            '/' if next == Some('*') => {
                let mut depth = 0;
                loop {
                    if i >= c.len() {
                        return Err(format!("line {line}: a /* comment never ends"));
                    }
                    if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        if c[i] == '\n' {
                            line += 1;
                        }
                        i += 1;
                    }
                }
            }
            '/' if next == Some('-') => {
                out.push((Tok::SlashDash, line));
                i += 2;
            }
            '\\' => {
                // Line continuation: skip to the end of the line, newline too.
                i += 1;
                while i < c.len() && c[i] != '\n' {
                    if c[i] == '/' && c.get(i + 1) == Some(&'/') {
                        while i < c.len() && c[i] != '\n' {
                            i += 1;
                        }
                        break;
                    }
                    if !c[i].is_whitespace() {
                        return Err(format!("line {line}: unexpected text after \\"));
                    }
                    i += 1;
                }
                if i < c.len() {
                    line += 1;
                    i += 1;
                }
            }
            '"' => {
                // """multi-line""" strings (KDL 2): taken as they are.
                if next == Some('"') && c.get(i + 2) == Some(&'"') {
                    i += 3;
                    let start = i;
                    while i + 2 < c.len() && !(c[i] == '"' && c[i + 1] == '"' && c[i + 2] == '"') {
                        if c[i] == '\n' {
                            line += 1;
                        }
                        i += 1;
                    }
                    if i + 2 >= c.len() {
                        return Err(format!("line {line}: a \"\"\" string never ends"));
                    }
                    out.push((Tok::Str(c[start..i].iter().collect()), line));
                    i += 3;
                    continue;
                }
                i += 1;
                let mut s = String::new();
                loop {
                    let Some(&ch) = c.get(i) else {
                        return Err(format!("line {line}: a quoted string never ends"));
                    };
                    i += 1;
                    match ch {
                        '"' => break,
                        '\\' => {
                            let Some(&e) = c.get(i) else { continue };
                            i += 1;
                            match e {
                                'n' => s.push('\n'),
                                't' => s.push('\t'),
                                'r' => s.push('\r'),
                                '"' => s.push('"'),
                                '\\' => s.push('\\'),
                                '/' => s.push('/'),
                                _ => {
                                    s.push('\\');
                                    s.push(e);
                                }
                            }
                        }
                        '\n' => {
                            line += 1;
                            s.push('\n');
                        }
                        _ => s.push(ch),
                    }
                }
                out.push((Tok::Str(s), line));
            }
            // Raw strings: r"…", r#"…"# (KDL 1) and #"…"# (KDL 2).
            'r' | '#' if {
                let mut j = if ch == 'r' { i + 1 } else { i };
                while c.get(j) == Some(&'#') {
                    j += 1;
                }
                c.get(j) == Some(&'"') && (ch == 'r' || j > i)
            } =>
            {
                let mut j = if ch == 'r' { i + 1 } else { i };
                let mut hashes = 0;
                while c.get(j) == Some(&'#') {
                    hashes += 1;
                    j += 1;
                }
                j += 1; // the opening quote
                let start = j;
                let close: Vec<char> = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                loop {
                    if j + close.len() > c.len() {
                        return Err(format!("line {line}: a raw string never ends"));
                    }
                    if c[j..j + close.len()] == close[..] {
                        break;
                    }
                    if c[j] == '\n' {
                        line += 1;
                    }
                    j += 1;
                }
                out.push((Tok::Str(c[start..j].iter().collect()), line));
                i = j + close.len();
            }
            '(' | ')' | '[' | ']' => return Err(format!("line {line}: unexpected '{ch}'")),
            _ => {
                let start = i;
                while i < c.len() {
                    let d = c[i];
                    if d.is_whitespace() || "{}();=\"\\[]".contains(d) || (d == '/' && matches!(c.get(i + 1), Some('/') | Some('*'))) {
                        break;
                    }
                    i += 1;
                }
                out.push((Tok::Word(c[start..i].iter().collect()), line));
            }
        }
    }
    Ok(out)
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.0)
    }
    fn line(&self) -> usize {
        self.toks.get(self.pos).map(|t| t.1).unwrap_or(0)
    }
    fn skip_ends(&mut self) {
        while self.peek() == Some(&Tok::End) {
            self.pos += 1;
        }
    }
    fn nodes(&mut self, nested: bool) -> Result<Vec<Node>, String> {
        let mut out = vec![];
        loop {
            self.skip_ends();
            match self.peek() {
                None if nested => return Err("a { block never closes".into()),
                None => return Ok(out),
                Some(Tok::Close) if nested => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(Tok::Close) => return Err(format!("line {}: an extra }}", self.line())),
                Some(Tok::SlashDash) => {
                    self.pos += 1;
                    self.skip_ends();
                    self.node()?; // commented out: read and dropped
                }
                _ => out.push(self.node()?),
            }
        }
    }
    fn value(&mut self) -> Result<String, String> {
        let line = self.line();
        match self.toks.get(self.pos).map(|t| t.0.clone()) {
            Some(Tok::Word(w)) | Some(Tok::Str(w)) => {
                self.pos += 1;
                Ok(w)
            }
            other => Err(format!("line {line}: expected a value, found {other:?}")),
        }
    }
    fn node(&mut self) -> Result<Node, String> {
        let line = self.line();
        let name = self.value()?;
        let mut n = Node { name, args: vec![], props: vec![], children: vec![], line };
        loop {
            match self.peek() {
                None | Some(Tok::End) => {
                    if self.peek().is_some() {
                        self.pos += 1;
                    }
                    return Ok(n);
                }
                Some(Tok::Close) => return Ok(n), // the parent's }
                Some(Tok::Open) => {
                    self.pos += 1;
                    n.children = self.nodes(true)?;
                }
                Some(Tok::SlashDash) => {
                    self.pos += 1;
                    if self.peek() == Some(&Tok::Open) {
                        self.pos += 1;
                        self.nodes(true)?;
                    } else {
                        self.value()?;
                        if self.peek() == Some(&Tok::Eq) {
                            self.pos += 1;
                            self.value()?;
                        }
                    }
                }
                Some(Tok::Eq) => return Err(format!("line {}: unexpected =", self.line())),
                _ => {
                    let v = self.value()?;
                    if self.peek() == Some(&Tok::Eq) {
                        self.pos += 1;
                        let val = self.value()?;
                        n.props.push((v, val));
                    } else {
                        n.args.push(v);
                    }
                }
            }
        }
    }
}

/// Read a KDL document into nodes, or say why not.
pub fn parse(src: &str) -> Result<Vec<Node>, String> {
    let toks = tokenize(src)?;
    Parser { toks, pos: 0 }.nodes(false)
}

// ----------------------------------------------------------------- chords --

/// A key combination, compared the way Niri does: modifiers in any order,
/// names in any case ("Ctrl+Alt+D" == "alt+ctrl+d").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub mods: BTreeSet<String>,
    pub key: String,
}

impl Chord {
    pub fn parse(s: &str) -> Chord {
        let parts: Vec<&str> = s.split('+').collect();
        let (key, mods) = parts.split_last().map(|(k, m)| (*k, m)).unwrap_or((s, &[]));
        let mods = mods
            .iter()
            .map(|m| match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => "ctrl".to_string(),
                "super" | "win" => "super".to_string(),
                other => other.to_string(),
            })
            .collect();
        Chord { mods, key: key.to_ascii_lowercase() }
    }
    /// Ctrl+Alt+<key>, from the recorder.
    pub fn ctrl_alt(key: &str) -> Chord {
        Chord::parse(&format!("Ctrl+Alt+{key}"))
    }
    /// As written into the KDL file: "Ctrl+Alt+d".
    pub fn kdl(&self) -> String {
        let mut parts: Vec<String> = vec![];
        for (m, w) in [("ctrl", "Ctrl"), ("alt", "Alt"), ("shift", "Shift"), ("super", "Super"), ("mod", "Mod")] {
            if self.mods.contains(m) {
                parts.push(w.into());
            }
        }
        for m in &self.mods {
            if !["ctrl", "alt", "shift", "super", "mod"].contains(&m.as_str()) {
                parts.push(m.clone());
            }
        }
        parts.push(self.key.clone());
        parts.join("+")
    }
    /// For people: "Ctrl+Alt+D", "Ctrl+Alt+`".
    pub fn display(&self) -> String {
        let k = key_label(&self.key);
        let mut s = self.kdl();
        let cut = s.len() - self.key.len();
        s.truncate(cut);
        s + &k
    }
}

/// A key name as people read it.
pub fn key_label(key: &str) -> String {
    let named = match key.to_ascii_lowercase().as_str() {
        "grave" => "`",
        "minus" => "-",
        "equal" => "=",
        "comma" => ",",
        "period" => ".",
        "slash" => "/",
        "backslash" => "\\",
        "semicolon" => ";",
        "apostrophe" => "'",
        "bracketleft" => "[",
        "bracketright" => "]",
        "space" => "Space",
        "return" => "Enter",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    let mut c = key.chars();
    match c.next() {
        Some(f) if key.chars().count() == 1 => f.to_ascii_uppercase().to_string(),
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

/// Ctrl+Alt+(a key) only, and a few keys that can never work.
/// `key` is the key's name (xkb, as GTK reports it).
pub fn check_recorded(ctrl: bool, alt: bool, other_mods: bool, key: &str) -> Result<(), String> {
    const RULE: &str = "Must be Ctrl+Alt+(a key) — the same family as the game's advanced copy (Ctrl+Alt+C).";
    if !ctrl || !alt || other_mods {
        return Err(RULE.into());
    }
    let k = key.to_ascii_lowercase();
    if k == "c" {
        return Err("Ctrl+Alt+C is the game's advanced copy: the overlay presses it itself, so it can't open the overlay too. Pick another key.".into());
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=12).contains(&n) {
            return Err(format!("Ctrl+Alt+F{n} switches to a text console. Pick another key."));
        }
    }
    if k == "delete" {
        return Err("Ctrl+Alt+Delete is taken by your desktop. Pick another key.".into());
    }
    Ok(())
}

// ------------------------------------------------------- reading the config --

/// One bind found in the config.
#[derive(Debug, Clone)]
pub struct Bind {
    pub chord: Chord,
    pub file: PathBuf,
    pub line: usize,
    /// What it does, short: `spawn "kitty"`.
    pub action: String,
    /// Some(kind) when it runs the overlay itself.
    pub overlay: Option<Kind>,
}

/// Everything the page needs to know about the user's config.
#[derive(Debug, Clone)]
pub struct ConfigScan {
    pub binds: Vec<Bind>,
    /// The main config already has our include line.
    pub has_include: bool,
}

fn expand(path: &str, from_dir: &Path, home: &Path) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        home.join(rest)
    } else if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        from_dir.join(path)
    }
}

fn overlay_kind(action: &Node) -> Option<Kind> {
    let all = action.args.join(" ");
    if !all.contains(PROGRAM) {
        return None;
    }
    if all.contains("--price-check") {
        Some(Kind::Price)
    } else if all.contains("--dismiss") {
        Some(Kind::Close)
    } else {
        None
    }
}

/// Gate 3: read the main config and every file it includes, at any depth.
/// On KDE: the keys KDE has saved for the overlay, shaped the same way.
pub fn scan(paths: &Paths) -> Result<ConfigScan, String> {
    if on_kde() {
        return kde_scan(paths);
    }
    let mut out = ConfigScan { binds: vec![], has_include: false };
    let mut seen = vec![];
    let our = paths.binds_file();
    scan_file(&paths.niri_config, paths, &our, &mut seen, &mut out, 0, true)?;
    Ok(out)
}

fn scan_file(
    file: &Path,
    paths: &Paths,
    our: &Path,
    seen: &mut Vec<PathBuf>,
    out: &mut ConfigScan,
    depth: usize,
    main: bool,
) -> Result<(), String> {
    if depth > 16 {
        return Err("includes go more than 16 deep".into());
    }
    let canon = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    if seen.contains(&canon) {
        return Ok(()); // a loop; Niri reports those itself
    }
    seen.push(canon);
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let nodes = parse(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let dir = file.parent().unwrap_or(Path::new("/"));
    for n in &nodes {
        match n.name.as_str() {
            "include" => {
                let Some(p) = n.args.first() else { continue };
                let target = expand(p, dir, &paths.home);
                let optional = n.props.iter().any(|(k, v)| k == "optional" && (v == "true" || v == "#true"));
                if main && target == our {
                    out.has_include = true;
                }
                if !target.exists() {
                    if optional {
                        continue;
                    }
                    return Err(format!("{} includes {}, which doesn't exist", file.display(), target.display()));
                }
                scan_file(&target, paths, our, seen, out, depth + 1, false)?;
            }
            "binds" => {
                for b in &n.children {
                    let action = b.children.first();
                    out.binds.push(Bind {
                        chord: Chord::parse(&b.name),
                        file: file.to_path_buf(),
                        line: b.line,
                        action: action
                            .map(|a| {
                                let args: Vec<String> = a.args.iter().map(|x| format!("\"{x}\"")).collect();
                                format!("{} {}", a.name, args.join(" ")).trim().to_string()
                            })
                            .unwrap_or_default(),
                        overlay: action.and_then(overlay_kind),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn kde_scan(paths: &Paths) -> Result<ConfigScan, String> {
    let mut binds = vec![];
    for kind in [Kind::Price, Kind::Close] {
        if let Some(chord) = crate::kde_keys::saved(kind)? {
            binds.push(Bind { chord, file: paths.binds_file(), line: 0, action: String::new(), overlay: Some(kind) });
        }
    }
    // Nothing to ask permission for: KDE keeps the keys itself.
    Ok(ConfigScan { binds, has_include: true })
}

/// KDE: is the key free (or already ours)?
fn kde_free(chord: &Chord) -> Result<(), String> {
    if crate::kde_keys::qt_key(chord).is_none() {
        return Err(format!("{} can't be used as a KDE shortcut. Pick another key.", chord.display()));
    }
    match crate::kde_keys::owner(chord) {
        Some(who) => Err(format!("{} is already used in KDE ({who}). Pick another key.", chord.display())),
        None => Ok(()),
    }
}

/// KDE: the two keys as they stand, written down so an undo can put them
/// back ("price=Ctrl+Alt+d" / "price=" when there was none).
fn kde_snapshot() -> String {
    [Kind::Price, Kind::Close]
        .iter()
        .map(|k| {
            let c = crate::kde_keys::saved(*k).ok().flatten().map(|c| c.kdl()).unwrap_or_default();
            format!("{}={c}\n", if *k == Kind::Price { "price" } else { "close" })
        })
        .collect()
}

fn kde_restore(snapshot: &str) {
    for line in snapshot.lines() {
        let Some((name, chord)) = line.split_once('=') else { continue };
        let kind = if name == "price" { Kind::Price } else { Kind::Close };
        if chord.is_empty() {
            crate::kde_keys::remove(kind);
        } else if let Err(e) = crate::kde_keys::set(kind, &Chord::parse(chord)) {
            eprintln!("[keybinds] couldn't put back the old KDE key: {e}");
        }
    }
}

/// The overlay's two keys as they stand.
#[derive(Debug, Clone, PartialEq)]
pub struct Keys {
    pub price: Chord,
    pub close: Chord,
}

impl Keys {
    pub fn get(&self, k: Kind) -> &Chord {
        match k {
            Kind::Price => &self.price,
            Kind::Close => &self.close,
        }
    }
    fn with(&self, k: Kind, c: Chord) -> Keys {
        let mut n = self.clone();
        match k {
            Kind::Price => n.price = c,
            Kind::Close => n.close = c,
        }
        n
    }
}

/// Our keys: from our own file when it's in use, else whatever overlay
/// binds the config already has (pasted by hand), else the built-in pair.
pub fn current_keys(paths: &Paths, scan: &ConfigScan) -> Keys {
    let our = paths.binds_file();
    let find = |k: Kind| {
        let mine = scan.binds.iter().find(|b| b.file == our && b.overlay == Some(k));
        let elsewhere = scan.binds.iter().find(|b| b.overlay == Some(k));
        mine.or(elsewhere).map(|b| b.chord.clone())
    };
    Keys {
        price: find(Kind::Price).unwrap_or_else(|| Chord::ctrl_alt(DEFAULT_PRICE)),
        close: find(Kind::Close).unwrap_or_else(|| Chord::ctrl_alt(DEFAULT_CLOSE)),
    }
}

fn short_place(paths: &Paths, b: &Bind) -> String {
    let f = match b.file.strip_prefix(&paths.home) {
        Ok(r) => format!("~/{}", r.display()),
        Err(_) => b.file.display().to_string(),
    };
    format!("{f}, line {}", b.line)
}

/// Gate 4: is `chord` free for `kind`? Plain-English reason if not.
pub fn check_conflict(paths: &Paths, scan: &ConfigScan, keys: &Keys, kind: Kind, chord: &Chord) -> Result<(), String> {
    // "Already yours" only when Niri really has that bind. With no overlay
    // bind anywhere (the switch-over: pasted lines removed, nothing written
    // yet), the default key is just a default, and picking it installs it.
    let really_bound = scan.binds.iter().any(|b| b.overlay == Some(kind) && &b.chord == chord);
    if keys.get(kind) == chord && really_bound {
        return Err(format!("{} is already your {}.", chord.display(), kind.words()));
    }
    if keys.get(kind.other()) == chord {
        return Err(format!("{} is your {} — pick another.", chord.display(), kind.other().words()));
    }
    let our = paths.binds_file();
    for b in &scan.binds {
        if b.file == our || &b.chord != chord {
            continue;
        }
        if b.overlay == Some(kind) {
            continue; // already runs this same overlay action: harmless
        }
        return Err(format!(
            "{} is already used in your Niri config ({}: {}). Pick another key.",
            chord.display(),
            short_place(paths, b),
            if b.action.is_empty() { "another action".to_string() } else { b.action.clone() }
        ));
    }
    Ok(())
}

/// Binds elsewhere in the config that take one of our keys (and
/// so win over ours). Read-only.
pub fn clashes(paths: &Paths, scan: &ConfigScan) -> Vec<String> {
    if !scan.has_include {
        return vec![];
    }
    let keys = current_keys(paths, scan);
    let our = paths.binds_file();
    let mut out = vec![];
    for kind in [Kind::Price, Kind::Close] {
        let c = keys.get(kind);
        for b in &scan.binds {
            if b.file != our && &b.chord == c && b.overlay != Some(kind) {
                out.push(format!(
                    "{} (your {}) is also bound in {}, so it no longer reaches the overlay.",
                    c.display(),
                    kind.words(),
                    short_place(paths, b)
                ));
            }
        }
    }
    out
}

// --------------------------------------------------------------- writing --

/// Our binds file. `testing` adds a confirm code to the key being tried,
/// so only a press of THAT bind confirms it.
pub fn binds_text(keys: &Keys, testing: Option<(Kind, &str)>) -> String {
    binds_text_codes(keys, testing, false)
}

/// The binds file; `both`: the testing code goes on both keys (setup).
fn binds_text_codes(keys: &Keys, testing: Option<(Kind, &str)>, both: bool) -> String {
    let line = |k: Kind| {
        let extra = match testing {
            Some((t, code)) if t == k || both => format!(" \"--confirm\" \"{code}\""),
            _ => String::new(),
        };
        // repeat=false (security review 2026-12-26): holding the key
        // down runs it once, not over and over.
        format!("    {} repeat=false {{ spawn \"{}\" \"{}\"{extra}; }}\n", keys.get(k).kdl(), program(), k.flag())
    };
    format!(
        "// Exiled Overlay key binds. Written by exiled-overlay (Settings → Key binds);\n// changes made here are replaced the next time keys are changed there.\nbinds {{\n{}{}}}\n",
        line(Kind::Price),
        line(Kind::Close)
    )
}

/// Temp file + rename: a reader sees the old file or the new one, never
/// half of one. The file keeps its permissions.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".{}.poe2-overlay-tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// The user's config with our include lines taken out (for checking a
/// candidate, and for undoing).
fn without_include(text: &str, paths: &Paths) -> String {
    let block = paths.include_block();
    if let Some(rest) = text.strip_prefix(&block) {
        return rest.to_string();
    }
    let file = paths.binds_file().display().to_string();
    let short = paths.include_path();
    text.lines()
        .filter(|l| {
            let t = l.trim_start();
            !(t.starts_with("include") && (l.contains(&short) || l.contains(&file)))
                && !t.starts_with("// Exiled Overlay key binds (exiled-overlay")
        })
        .map(|l| format!("{l}\n"))
        .collect()
}

/// Gate 5: does Niri accept the config with these binds? A copy of the
/// user's config sits beside it for a moment (so its relative includes
/// still resolve), pointing at a candidate copy of our file.
pub fn validate_with(paths: &Paths, binds: &str, niri_validate: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let dir = paths.niri_config.parent().ok_or("no config folder")?;
    let cand_binds = paths.our_dir.join("niri-binds.candidate.kdl");
    std::fs::create_dir_all(&paths.our_dir).map_err(|e| e.to_string())?;
    std::fs::write(&cand_binds, binds).map_err(|e| e.to_string())?;
    let main = std::fs::read_to_string(&paths.niri_config).map_err(|e| e.to_string())?;
    let cand_main = format!("include \"{}\"\n{}", cand_binds.display(), without_include(&main, paths));
    let cand_main_path = dir.join(".exiled-overlay-check.kdl");
    let r = std::fs::write(&cand_main_path, cand_main).map_err(|e| e.to_string()).and_then(|_| niri_validate(&cand_main_path));
    let _ = std::fs::remove_file(&cand_main_path);
    let _ = std::fs::remove_file(&cand_binds);
    r
}

/// `niri validate -c <file>`: Ok, or Niri's own complaint in brief.
pub fn niri_validate(file: &Path) -> Result<(), String> {
    let out = std::process::Command::new("niri")
        .args(["validate", "-c"])
        .arg(file)
        .output()
        .map_err(|e| format!("couldn't run niri: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    let clean: String = text
        .lines()
        .map(|l| l.replace(|c: char| c == '\u{1b}', ""))
        .filter(|l| l.contains('×') || l.contains("error") || l.contains("Error"))
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");
    Err(if clean.is_empty() { "Niri didn't accept the change.".into() } else { clean })
}

/// Tell Niri to read its config again (it also notices by itself).
pub fn reload_niri() {
    if cfg!(test) || on_kde() {
        return; // tests never touch the running Niri
    }
    let _ = std::process::Command::new("niri").args(["msg", "action", "load-config-file"]).output();
}

// ------------------------------------------------------------- the flow --

/// A change waiting for its confirm test (kept on disk: gate 7 survives a
/// restart of the overlay).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pending {
    pub kind: Kind,
    /// The new key, as KDL ("Ctrl+Alt+j").
    pub new_key: String,
    /// The code a press of the new bind carries.
    pub code: String,
    /// Our binds file before the change (None: there wasn't one).
    pub old_binds: Option<String>,
    /// The include line was added by this change (undo takes it out).
    pub added_include: bool,
    /// The user's config right after we added the line (to restore the
    /// backup byte for byte when nothing else changed since).
    pub config_after: Option<String>,
    pub deadline: u64,
    /// The new key has been pressed (price key: Keep may be pressed now).
    #[serde(default)]
    pub tested: bool,
    /// First install's setup: both keys written at once, both carrying the
    /// code; `tested` is the price key, `close_tested` the close key. Kept
    /// as soon as both were pressed.
    #[serde(default)]
    pub both: bool,
    #[serde(default)]
    pub close_tested: bool,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// Settings → Key binds is listening for a key. Niri catches the overlay's
/// own keys before the panel hears them, so while this is on those presses
/// are told to the recorder instead of starting a price check.
pub static RECORDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn recording() -> bool {
    RECORDING.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Waiting for a confirm test? (Read from the socket thread.)
pub fn pending() -> Option<Pending> {
    PENDING.lock().ok().and_then(|p| p.clone())
}

fn set_pending(paths: &Paths, p: Option<Pending>) {
    match &p {
        Some(v) => {
            let _ = write_atomic(&paths.pending_file(), &serde_json::to_string_pretty(v).unwrap_or_default());
        }
        None => {
            let _ = std::fs::remove_file(paths.pending_file());
        }
    }
    if let Ok(mut g) = PENDING.lock() {
        *g = p;
    }
}

/// Startup: pick up a change left waiting when the overlay last stopped.
pub fn load_pending(paths: &Paths) -> Option<Pending> {
    let p: Option<Pending> = std::fs::read_to_string(paths.pending_file()).ok().and_then(|t| serde_json::from_str(&t).ok());
    if let Ok(mut g) = PENDING.lock() {
        *g = p.clone();
    }
    p
}

/// First install's setup: the close key was pressed.
pub fn mark_close_tested(paths: &Paths) {
    if let Some(mut p) = pending() {
        p.close_tested = true;
        set_pending(paths, Some(p));
    }
}

pub fn mark_tested(paths: &Paths) {
    if let Some(mut p) = pending() {
        p.tested = true;
        set_pending(paths, Some(p));
    }
}

fn new_code() -> String {
    let mut bytes = [0u8; 6];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut bytes);
    }
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
    bytes.iter().map(|b| format!("{b:02x}")).collect::<String>() + &format!("{:02x}", t & 0xff)
}

/// What Update will do, worked out before anything is written.
#[derive(Debug, Clone)]
pub struct Plan {
    pub kind: Kind,
    pub chord: Chord,
    pub keys_after: Keys,
    /// The include line isn't there yet: the permission ask comes first.
    pub needs_include: bool,
    /// First install's setup: write both keys (see `plan_setup`).
    pub both: bool,
}

/// Gates 2–4. Nothing is written.
pub fn plan(paths: &Paths, kind: Kind, key: &str) -> Result<Plan, String> {
    if pending().is_some() {
        return Err("A key change is already waiting to be confirmed.".into());
    }
    if on_kde() {
        let scan = scan(paths).map_err(|e| format!("Couldn't read your keys from KDE ({e}). Nothing was changed."))?;
        let keys = current_keys(paths, &scan);
        let chord = Chord::ctrl_alt(key);
        check_conflict(paths, &scan, &keys, kind, &chord)?;
        kde_free(&chord)?;
        return Ok(Plan { kind, chord: chord.clone(), keys_after: keys.with(kind, chord), needs_include: false, both: false });
    }
    let meta = std::fs::symlink_metadata(&paths.niri_config)
        .map_err(|_| format!("Couldn't find your Niri config at {}. Nothing was changed.", paths.niri_config.display()))?;
    let text = std::fs::read_to_string(&paths.niri_config).unwrap_or_default();
    if text.trim().is_empty() {
        return Err(format!("Your Niri config at {} is empty. Nothing was changed.", paths.niri_config.display()));
    }
    let scan = scan(paths).map_err(|e| format!("Couldn't fully read your Niri config ({e}). Nothing was changed; please check it by hand."))?;
    let keys = current_keys(paths, &scan);
    let chord = Chord::ctrl_alt(key);
    check_conflict(paths, &scan, &keys, kind, &chord)?;
    if !scan.has_include {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Your Niri config is a link to a file managed elsewhere, so the overlay won't edit it. Add this line at its top yourself:\ninclude optional=true \"{}\"",
                paths.include_path()
            ));
        }
        if meta.permissions().readonly() {
            return Err("Your Niri config is read-only, so the overlay can't add its line. Nothing was changed.".into());
        }
    }
    Ok(Plan { kind, chord: chord.clone(), keys_after: keys.with(kind, chord), needs_include: !scan.has_include, both: false })
}

/// Both keys are bound in Niri already (in our file or pasted by hand).
pub fn is_set_up(scan: &ConfigScan) -> bool {
    [Kind::Price, Kind::Close].iter().all(|k| scan.binds.iter().any(|b| b.overlay == Some(*k)))
}

/// First install: set up both keys at once (the current pair, or the
/// built-in Ctrl+Alt+D / Ctrl+Alt+X) with the same care as a change: the
/// permission ask for the include line, Niri's own check, a backup, and
/// the 20-second confirm test (both keys pressed), else it all goes back.
pub fn plan_setup(paths: &Paths) -> Result<Plan, String> {
    if pending().is_some() {
        return Err("A key change is already waiting to be confirmed.".into());
    }
    if on_kde() {
        let scan = scan(paths).map_err(|e| format!("Couldn't read your keys from KDE ({e}). Nothing was changed."))?;
        let keys = current_keys(paths, &scan);
        for kind in [Kind::Price, Kind::Close] {
            check_conflict(paths, &scan, &keys, kind, keys.get(kind))?;
            kde_free(keys.get(kind))?;
        }
        return Ok(Plan { kind: Kind::Price, chord: keys.price.clone(), keys_after: keys, needs_include: false, both: true });
    }
    let meta = std::fs::symlink_metadata(&paths.niri_config)
        .map_err(|_| format!("Couldn't find your Niri config at {}. Nothing was changed.", paths.niri_config.display()))?;
    let text = std::fs::read_to_string(&paths.niri_config).unwrap_or_default();
    if text.trim().is_empty() {
        return Err(format!("Your Niri config at {} is empty. Nothing was changed.", paths.niri_config.display()));
    }
    let scan = scan(paths).map_err(|e| format!("Couldn't fully read your Niri config ({e}). Nothing was changed; please check it by hand."))?;
    let keys = current_keys(paths, &scan);
    for kind in [Kind::Price, Kind::Close] {
        check_conflict(paths, &scan, &keys, kind, keys.get(kind))?;
    }
    if !scan.has_include {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Your Niri config is a link to a file managed elsewhere, so the overlay won't edit it. Add this line at its top yourself:\ninclude optional=true \"{}\"",
                paths.include_path()
            ));
        }
        if meta.permissions().readonly() {
            return Err("Your Niri config is read-only, so the overlay can't add its line. Nothing was changed.".into());
        }
    }
    Ok(Plan { kind: Kind::Price, chord: keys.price.clone(), keys_after: keys, needs_include: !scan.has_include, both: true })
}

/// Gates 5–7: check with Niri, back up, write, and start the countdown.
/// `plan.needs_include` must only be acted on after the user said yes.
pub fn apply(paths: &Paths, plan: &Plan, niri_validate: &dyn Fn(&Path) -> Result<(), String>) -> Result<Pending, String> {
    if on_kde() {
        return kde_apply(paths, plan);
    }
    let code = new_code();
    let text = binds_text_codes(&plan.keys_after, Some((plan.kind, &code)), plan.both);
    validate_with(paths, &text, niri_validate).map_err(|e| format!("Niri didn't accept the change, so nothing was written. ({e})"))?;

    let old_binds = std::fs::read_to_string(paths.binds_file()).ok();
    let mut config_after = None;
    // Our file first: the include line is optional=true, so the order
    // can't break the config even for a moment.
    write_atomic(&paths.binds_file(), &text).map_err(|e| format!("Couldn't write {}: {e}", paths.binds_file().display()))?;
    if plan.needs_include {
        let before = std::fs::read_to_string(&paths.niri_config).map_err(|e| e.to_string())?;
        write_atomic(&paths.backup_file(), &before).map_err(|e| format!("Couldn't save a backup ({e}). Nothing else was changed."))?;
        let after = paths.include_block() + &before;
        if let Err(e) = write_atomic(&paths.niri_config, &after) {
            restore_binds(paths, &old_binds);
            return Err(format!("Couldn't add the line to your Niri config ({e}). Nothing was changed."));
        }
        config_after = Some(after);
    }
    reload_niri();
    let p = Pending {
        kind: plan.kind,
        new_key: plan.chord.kdl(),
        code,
        old_binds,
        added_include: plan.needs_include,
        config_after,
        deadline: now() + CONFIRM_SECS,
        tested: false,
        both: plan.both,
        close_tested: false,
    };
    set_pending(paths, Some(p.clone()));
    Ok(p)
}

/// KDE: register the new key(s) with KDE and start the same countdown.
/// The old keys are written down first, for the undo.
fn kde_apply(paths: &Paths, plan: &Plan) -> Result<Pending, String> {
    let old = kde_snapshot();
    let kinds: &[Kind] = if plan.both { &[Kind::Price, Kind::Close] } else { std::slice::from_ref(&plan.kind) };
    for k in kinds {
        if let Err(e) = crate::kde_keys::set(*k, plan.keys_after.get(*k)) {
            kde_restore(&old);
            return Err(format!("{e} Nothing was changed."));
        }
    }
    let p = Pending {
        kind: plan.kind,
        new_key: plan.chord.kdl(),
        code: new_code(),
        old_binds: Some(old),
        added_include: false,
        config_after: None,
        deadline: now() + CONFIRM_SECS,
        tested: false,
        both: plan.both,
        close_tested: false,
    };
    set_pending(paths, Some(p.clone()));
    Ok(p)
}

fn restore_binds(paths: &Paths, old: &Option<String>) {
    match old {
        Some(t) => {
            let _ = write_atomic(&paths.binds_file(), t);
        }
        None => {
            let _ = std::fs::remove_file(paths.binds_file());
        }
    }
}

/// Startup (security review 2026-12-26): a binds file written before
/// binds carried repeat=false is written again with it, through the same
/// Niri check as any change. Only our own file, only when no key change
/// is waiting; the keys themselves stay as they are. True when rewritten.
pub fn add_no_repeat(paths: &Paths) -> bool {
    add_no_repeat_with(paths, &niri_validate)
}

fn add_no_repeat_with(paths: &Paths, niri_validate: &dyn Fn(&Path) -> Result<(), String>) -> bool {
    if pending().is_some() || on_kde() {
        return false;
    }
    let Ok(old) = std::fs::read_to_string(paths.binds_file()) else { return false };
    if !old.starts_with("// Exiled Overlay key binds. Written by") || old.contains("repeat=false") {
        return false;
    }
    let Ok(scan) = scan(paths) else { return false };
    let text = binds_text(&current_keys(paths, &scan), None);
    if validate_with(paths, &text, niri_validate).is_err() || write_atomic(&paths.binds_file(), &text).is_err() {
        eprintln!("[keybinds] couldn't add repeat=false to the binds file; left as it was");
        return false;
    }
    reload_niri();
    eprintln!("[keybinds] binds file now has repeat=false");
    true
}

/// Confirmed: write the binds without the confirm code, and finish.
pub fn keep(paths: &Paths) -> Result<(), String> {
    let Some(p) = pending() else { return Ok(()) };
    if on_kde() {
        // The keys are already registered; KDE saves them itself.
        set_pending(paths, None);
        return Ok(());
    }
    let scan = scan(paths).ok();
    let keys = scan.as_ref().map(|s| current_keys(paths, s)).unwrap_or(Keys {
        price: Chord::ctrl_alt(DEFAULT_PRICE),
        close: Chord::ctrl_alt(DEFAULT_CLOSE),
    });
    let keys = keys.with(p.kind, Chord::parse(&p.new_key));
    let text = binds_text(&keys, None);
    // A bind with the code works just as well, so a failure here only
    // leaves the code in place.
    if validate_with(paths, &text, &niri_validate).is_ok() {
        write_atomic(&paths.binds_file(), &text)?;
        reload_niri();
    }
    set_pending(paths, None);
    Ok(())
}

/// Not confirmed (countdown ran out, or Undo): put everything back.
/// The user's config goes back to its backup byte for byte when nothing
/// else changed it since; otherwise only our two lines come out.
pub fn revert(paths: &Paths) {
    let Some(p) = pending() else { return };
    if on_kde() {
        kde_restore(p.old_binds.as_deref().unwrap_or(""));
        set_pending(paths, None);
        return;
    }
    restore_binds(paths, &p.old_binds);
    if p.added_include {
        let now_text = std::fs::read_to_string(&paths.niri_config).unwrap_or_default();
        let backup = std::fs::read_to_string(paths.backup_file()).ok();
        let restored = match (&p.config_after, backup) {
            (Some(after), Some(b)) if *after == now_text => b,
            _ => without_include(&now_text, paths),
        };
        if restored != now_text {
            let _ = write_atomic(&paths.niri_config, &restored);
        }
    }
    reload_niri();
    set_pending(paths, None);
}

/// Seconds left on the countdown.
pub fn seconds_left(p: &Pending) -> u64 {
    p.deadline.saturating_sub(now())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The waiting change is one shared state: tests that use it take turns.
    static TURN: Mutex<()> = Mutex::new(());
    fn turn() -> std::sync::MutexGuard<'static, ()> {
        let g = TURN.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(mut p) = PENDING.lock() {
            *p = None;
        }
        g
    }

    fn scratch(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("poe2-kb-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("niri/dms")).unwrap();
        std::fs::create_dir_all(root.join("ours")).unwrap();
        Paths { niri_config: root.join("niri/config.kdl"), our_dir: root.join("ours"), home: root.clone() }
    }

    const MAIN: &str = r#"// my config
input {
    keyboard { xkb { layout "us"; }; }
}
/-output "eDP-1" { scale 2.0; }
binds {
    Mod+T hotkey-overlay-title="Open a Terminal" { spawn "kitty"; }
    Ctrl+Alt+j { spawn-sh "notify-send hi"; }
    /-Ctrl+Alt+k { spawn "gone"; }
    Mod+Shift+Slash { show-hotkey-overlay; }
}
include optional=true "dms/binds.kdl"
include optional=true "dms/missing.kdl"
"#;
    const DMS: &str = r#"binds {
    Alt+Space { spawn "dms" "ipc" "call" "spotlight" "toggle"; }
    Ctrl+Alt+d { spawn "exiled-overlay" "--price-check"; }
    Ctrl+Alt+x { spawn "exiled-overlay" "--dismiss"; }
}
"#;

    fn setup(name: &str) -> Paths {
        let p = scratch(name);
        std::fs::write(&p.niri_config, MAIN).unwrap();
        std::fs::write(p.niri_config.parent().unwrap().join("dms/binds.kdl"), DMS).unwrap();
        p
    }

    #[test]
    fn reader_handles_niri_style_kdl() {
        let n = parse(MAIN).unwrap();
        let names: Vec<&str> = n.iter().map(|n| n.name.as_str()).collect();
        // The slashdashed output is gone; the includes are there.
        assert_eq!(names, ["input", "binds", "include", "include"]);
        let binds = &n[1].children;
        assert_eq!(binds.len(), 3, "the /- bind is dropped");
        assert_eq!(binds[0].name, "Mod+T");
        assert_eq!(binds[0].props[0], ("hotkey-overlay-title".into(), "Open a Terminal".into()));
        assert_eq!(binds[0].children[0].args, ["kitty"]);
        assert_eq!(n[2].props[0], ("optional".into(), "true".into()));
        // Raw strings, both kinds, and block comments.
        let n = parse("a r#\"x \"y\"\"# /* c /* nested */ */ #\"z\"# b=1").unwrap();
        assert_eq!(n[0].args, ["x \"y\"", "z"]);
        assert_eq!(n[0].props, [("b".into(), "1".into())]);
        // Unknown structure is an error, never a guess.
        assert!(parse("binds { (type)x }").is_err());
        assert!(parse("binds { a {").is_err());
    }

    #[test]
    fn chords_compare_like_niri() {
        assert_eq!(Chord::parse("Ctrl+Alt+D"), Chord::parse("alt+control+d"));
        assert_ne!(Chord::parse("Ctrl+Alt+d"), Chord::parse("Ctrl+Alt+Shift+d"));
        assert_eq!(Chord::ctrl_alt("j").kdl(), "Ctrl+Alt+j");
        assert_eq!(Chord::ctrl_alt("d").display(), "Ctrl+Alt+D");
        assert_eq!(Chord::ctrl_alt("grave").display(), "Ctrl+Alt+`");
        assert_eq!(Chord::ctrl_alt("F5").display(), "Ctrl+Alt+F5");
    }

    #[test]
    fn recorder_takes_ctrl_alt_only() {
        assert!(check_recorded(true, true, false, "j").is_ok());
        assert!(check_recorded(true, false, false, "j").unwrap_err().contains("Must be Ctrl+Alt+(a key)"));
        assert!(check_recorded(true, true, true, "j").is_err(), "Shift or Super added");
        assert!(check_recorded(true, true, false, "c").unwrap_err().contains("advanced copy"));
        assert!(check_recorded(true, true, false, "F3").unwrap_err().contains("text console"));
        assert!(check_recorded(true, true, false, "F13").is_ok());
    }

    #[test]
    fn scan_follows_includes_and_finds_pasted_overlay_binds() {
        let p = setup("scan");
        let s = scan(&p).unwrap();
        assert!(!s.has_include);
        let chords: Vec<String> = s.binds.iter().map(|b| b.chord.kdl()).collect();
        assert!(chords.contains(&"Alt+space".to_string()), "read from the included file: {chords:?}");
        let keys = current_keys(&p, &s);
        assert_eq!(keys.price.display(), "Ctrl+Alt+D", "the hand-pasted binds count");
        assert_eq!(keys.close.display(), "Ctrl+Alt+X");
    }

    #[test]
    fn clash_checks_speak_plainly() {
        let p = setup("clash");
        let s = scan(&p).unwrap();
        let keys = current_keys(&p, &s);
        let e = check_conflict(&p, &s, &keys, Kind::Price, &Chord::ctrl_alt("x")).unwrap_err();
        assert!(e.contains("your close key"), "{e}");
        let e = check_conflict(&p, &s, &keys, Kind::Price, &Chord::ctrl_alt("j")).unwrap_err();
        assert!(e.contains("~/niri/config.kdl, line 8") && e.contains("spawn-sh"), "{e}");
        assert!(check_conflict(&p, &s, &keys, Kind::Price, &Chord::ctrl_alt("k")).is_ok(), "a /- bind is not a bind");
        let e = check_conflict(&p, &s, &keys, Kind::Price, &Chord::ctrl_alt("d")).unwrap_err();
        assert!(e.contains("already your price-check key"), "{e}");
        // Switch-over: no overlay bind anywhere. The defaults are only
        // defaults, so Ctrl+Alt+D can be set (and installs it).
        let mut bare = s.clone();
        bare.binds.retain(|b| b.overlay.is_none());
        let keys = current_keys(&p, &bare);
        assert_eq!(keys.price.display(), "Ctrl+Alt+D");
        assert!(check_conflict(&p, &bare, &keys, Kind::Price, &Chord::ctrl_alt("d")).is_ok());
        let e = check_conflict(&p, &bare, &keys, Kind::Price, &Chord::ctrl_alt("x")).unwrap_err();
        assert!(e.contains("your close key"), "x stays kept for closing: {e}");
    }

    #[test]
    fn apply_keep_and_the_file_written() {
        let _t = turn();
        let p = setup("keep");
        let plan = plan(&p, Kind::Price, "k").unwrap();
        assert!(plan.needs_include);
        let before = std::fs::read_to_string(&p.niri_config).unwrap();
        let pend = apply(&p, &plan, &|_| Ok(())).unwrap();
        let after = std::fs::read_to_string(&p.niri_config).unwrap();
        assert!(after.starts_with("// Exiled Overlay key binds"), "our line goes at the TOP");
        assert_eq!(after, p.include_block() + &before, "nothing else in the user's file changes");
        let ours = std::fs::read_to_string(p.binds_file()).unwrap();
        assert!(ours.contains(&format!("Ctrl+Alt+k repeat=false {{ spawn \"exiled-overlay\" \"--price-check\" \"--confirm\" \"{}\"; }}", pend.code)));
        assert!(ours.contains("Ctrl+Alt+x repeat=false { spawn \"exiled-overlay\" \"--dismiss\"; }"), "the other key is kept");
        // The include is now seen, and our own binds aren't clashes.
        let s = scan(&p).unwrap();
        assert!(s.has_include);
        assert_eq!(pending().unwrap().kind, Kind::Price);
        // Another change while one waits: refused.
        assert!(super::plan(&p, Kind::Close, "l").is_err());
        // Keep (validation needs real niri: falls back to leaving the code).
        set_pending(&p, Some(pend));
        keep(&p).unwrap();
        assert!(pending().is_none());
        let _ = std::fs::remove_dir_all(&p.home);
    }

    #[test]
    fn an_old_binds_file_gets_repeat_false_once() {
        let _t = turn();
        let p = scratch("norepeat");
        let ours = "// Exiled Overlay key binds. Written by exiled-overlay (Settings → Key binds);\n// changes made here are replaced the next time keys are changed there.\nbinds {\n    Ctrl+Alt+j { spawn \"exiled-overlay\" \"--price-check\"; }\n    Ctrl+Alt+x { spawn \"exiled-overlay\" \"--dismiss\"; }\n}\n";
        std::fs::write(&p.niri_config, p.include_block() + MAIN).unwrap();
        std::fs::write(p.binds_file(), ours).unwrap();
        // Niri refuses: nothing changes.
        assert!(!add_no_repeat_with(&p, &|_| Err("no".into())));
        assert_eq!(std::fs::read_to_string(p.binds_file()).unwrap(), ours);
        // Niri accepts: the same keys, now with repeat=false.
        assert!(add_no_repeat_with(&p, &|_| Ok(())));
        let now = std::fs::read_to_string(p.binds_file()).unwrap();
        assert!(now.contains("Ctrl+Alt+j repeat=false { spawn \"exiled-overlay\" \"--price-check\"; }"), "{now}");
        assert!(now.contains("Ctrl+Alt+x repeat=false { spawn \"exiled-overlay\" \"--dismiss\"; }"), "{now}");
        let keys = current_keys(&p, &scan(&p).unwrap());
        assert_eq!(keys.price.display(), "Ctrl+Alt+J", "the keys read back the same");
        // Already done: left alone.
        assert!(!add_no_repeat_with(&p, &|_| Ok(())));
        // A file the user wrote by hand isn't ours to rewrite.
        std::fs::write(p.binds_file(), "binds {\n    Ctrl+Alt+j { spawn \"exiled-overlay\" \"--price-check\"; }\n}\n").unwrap();
        assert!(!add_no_repeat_with(&p, &|_| Ok(())));
        let _ = std::fs::remove_dir_all(&p.home);
    }

    #[test]
    fn first_install_sets_up_both_keys_and_tests_each() {
        let _t = turn();
        let p = scratch("setup");
        // A config with no overlay binds at all (a new user).
        std::fs::write(&p.niri_config, MAIN).unwrap();
        let s = scan(&p).unwrap();
        assert!(!is_set_up(&s));
        let plan = plan_setup(&p).unwrap();
        assert!(plan.both && plan.needs_include);
        let pend = apply(&p, &plan, &|_| Ok(())).unwrap();
        assert!(pend.both && !pend.tested && !pend.close_tested);
        let ours = std::fs::read_to_string(p.binds_file()).unwrap();
        let code = format!("\"--confirm\" \"{}\"", pend.code);
        assert!(ours.contains(&format!("Ctrl+Alt+d repeat=false {{ spawn \"exiled-overlay\" \"--price-check\" {code}; }}")), "{ours}");
        assert!(ours.contains(&format!("Ctrl+Alt+x repeat=false {{ spawn \"exiled-overlay\" \"--dismiss\" {code}; }}")), "{ours}");
        assert!(is_set_up(&scan(&p).unwrap()), "both keys are bound now");
        // A second setup while one waits: refused.
        assert!(plan_setup(&p).is_err());
        mark_tested(&p);
        mark_close_tested(&p);
        let now = pending().unwrap();
        assert!(now.tested && now.close_tested);
        keep(&p).unwrap();
        assert!(pending().is_none());
        // Not finished in time instead: everything goes back.
        std::fs::write(&p.niri_config, MAIN).unwrap();
        let _ = std::fs::remove_file(p.binds_file());
        let plan = plan_setup(&p).unwrap();
        apply(&p, &plan, &|_| Ok(())).unwrap();
        revert(&p);
        assert_eq!(std::fs::read_to_string(&p.niri_config).unwrap(), MAIN);
        assert!(!p.binds_file().exists());
        let _ = std::fs::remove_dir_all(&p.home);
    }

    #[test]
    fn revert_puts_the_config_back_byte_for_byte() {
        let _t = turn();
        let p = setup("revert");
        let before = std::fs::read_to_string(&p.niri_config).unwrap();
        let plan = plan(&p, Kind::Close, "l").unwrap();
        apply(&p, &plan, &|_| Ok(())).unwrap();
        assert!(load_pending(&p).is_some(), "the waiting change is on disk (survives a restart)");
        revert(&p);
        assert_eq!(std::fs::read_to_string(&p.niri_config).unwrap(), before);
        assert!(!p.binds_file().exists(), "our file didn't exist before, so it's gone again");
        assert!(pending().is_none() && load_pending(&p).is_none());

        // The user edited their config meanwhile: only our lines come out.
        let plan = super::plan(&p, Kind::Close, "l").unwrap();
        apply(&p, &plan, &|_| Ok(())).unwrap();
        let edited = std::fs::read_to_string(&p.niri_config).unwrap() + "// my own edit\n";
        std::fs::write(&p.niri_config, &edited).unwrap();
        revert(&p);
        assert_eq!(std::fs::read_to_string(&p.niri_config).unwrap(), before + "// my own edit\n");
        let _ = std::fs::remove_dir_all(&p.home);
    }

    #[test]
    fn niri_refusing_means_nothing_is_written() {
        let _t = turn();
        let p = setup("refuse");
        let before = std::fs::read_to_string(&p.niri_config).unwrap();
        let plan = plan(&p, Kind::Price, "k").unwrap();
        let e = apply(&p, &plan, &|_| Err("bad".into())).unwrap_err();
        assert!(e.contains("nothing was written"), "{e}");
        assert_eq!(std::fs::read_to_string(&p.niri_config).unwrap(), before);
        assert!(!p.binds_file().exists() && pending().is_none());
        assert!(!p.niri_config.parent().unwrap().join(".exiled-overlay-check.kdl").exists(), "the check copy is cleaned up");
        let _ = std::fs::remove_dir_all(&p.home);
    }

    #[test]
    fn our_include_is_seen_and_clashes_found() {
        let p = setup("seen");
        let text = p.include_block() + MAIN;
        std::fs::write(&p.niri_config, text).unwrap();
        // Our file says price = Ctrl+Alt+j, which the user's config also binds.
        let keys = Keys { price: Chord::ctrl_alt("j"), close: Chord::ctrl_alt("x") };
        std::fs::write(p.binds_file(), binds_text(&keys, None)).unwrap();
        let s = scan(&p).unwrap();
        assert!(s.has_include);
        assert_eq!(current_keys(&p, &s), keys, "our own file wins for the current keys");
        let c = clashes(&p, &s);
        assert_eq!(c.len(), 1, "{c:?}"); // the pasted Ctrl+Alt+x runs the same action: harmless
        assert!(c[0].starts_with("Ctrl+Alt+J (your price-check key) is also bound"), "{c:?}");
        let _ = std::fs::remove_dir_all(&p.home);
    }
}

/// Read-only check against the real config on this machine:
/// `cargo test real_config_reads -- --ignored --nocapture`.
#[cfg(test)]
mod real_config {
    use super::*;
    #[test]
    #[ignore]
    fn real_config_reads() {
        let p = Paths::detect();
        println!("config: {}", p.niri_config.display());
        let s = scan(&p).expect("reads");
        println!("binds found: {}, our include present: {}", s.binds.len(), s.has_include);
        let k = current_keys(&p, &s);
        println!("price: {}  close: {}", k.price.display(), k.close.display());
        for b in s.binds.iter().filter(|b| b.overlay.is_some()) {
            println!("overlay bind: {} at {}:{}", b.chord.display(), b.file.display(), b.line);
        }
        println!("Ctrl+Alt+J free for price: {:?}", check_conflict(&p, &s, &k, Kind::Price, &Chord::ctrl_alt("j")));
        println!("Ctrl+Alt+M free for price: {:?}", check_conflict(&p, &s, &k, Kind::Price, &Chord::ctrl_alt("m")));
    }

    #[test]
    fn keys_name_the_program_or_its_full_location() {
        let dir = std::env::temp_dir().join(format!("poe2-overlay-prog-test-{}", std::process::id()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let real = dir.join("real-exiled-overlay");
        std::fs::write(&real, b"x").unwrap();
        let link = bin.join(PROGRAM);
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        // The search path's copy IS this program (through a link): the name.
        assert_eq!(choose_program(Some(&real), Some(&link)), PROGRAM);
        // Not on the search path, or a different copy: the full location.
        assert_eq!(choose_program(Some(&real), None), real.display().to_string());
        let other = dir.join("other");
        std::fs::write(&other, b"y").unwrap();
        assert_eq!(choose_program(Some(&real), Some(&other)), real.display().to_string());
        // A full location is still recognised as one of our keys.
        assert!(format!("spawn \"{}\" \"--dismiss\"", real.display()).contains(PROGRAM));
        assert_eq!(kdl_escape(r#"/a "b"\c"#), r#"/a \"b\"\\c"#);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
