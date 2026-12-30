// "An update is available".
//
// Asks GitHub for the newest release of Exiled Overlay at start and once a
// day, and compares it with the running version. It only tells the user and
// copies the update command for them: it never downloads or installs
// anything. No reply (offline, GitHub down, no release yet) is silent.
//
//   * a desktop notification, once per new version;
//   * a small "!" beside the Settings cog until they update;
//   * Settings → Updates: the new version and a button that copies the
//     command for how it was installed (git, or the AUR).
//
// To see all of it without a real release, start the overlay with
// EXILED_OVERLAY_TEST_UPDATE=0.3.0 (nothing is sent or remembered).
//
// Hardened (security review item 7, 2026-12-26):
//   * the question goes only to https://api.github.com: plain http is
//     refused, and a redirect is followed only to GitHub's own API (a
//     renamed repository answers with one), at most twice;
//   * only a plain "200 OK" reply counts, and a reply over 256 KB is not
//     read (a release answer is a few KB);
//   * only the version number is taken from the reply (digits and dots),
//     so nothing else GitHub sends is ever shown;
//   * the update command pulls with `--ff-only`: if the project's history
//     was rewritten (a force-push) or the user's copy was changed, git
//     stops and changes nothing, instead of mixing the two;
//   * install.sh builds with `--locked`: exactly the library versions in
//     Cargo.lock, never newer ones picked up on the user's machine.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

/// How often it checks while the overlay stays open.
pub const EVERY: Duration = Duration::from_secs(24 * 3600);
const RELEASE_URL: &str = "https://api.github.com/repos/usr-field/exiled-overlay/releases/latest";
const TEST_VAR: &str = "EXILED_OVERLAY_TEST_UPDATE";
/// The only host the check talks to (redirects included).
const API_HOST: &str = "api.github.com";
/// A release reply is a few KB; anything bigger isn't one.
const MAX_REPLY: u64 = 256 * 1024;
/// Redirects followed at most (a renamed repository needs one).
const MAX_REDIRECTS: usize = 2;
/// The notification's (and the "!" button's) link inside the overlay.
pub const LINK: &str = "overlay:updates";

type Version = (u64, u64, u64);

/// The newest release this run heard of.
static LATEST: Mutex<Option<Version>> = Mutex::new(None);

/// "v0.3.0" or "0.3.0". Anything else (a beta, a stray tag) is ignored.
fn parse(tag: &str) -> Option<Version> {
    let t = tag.trim();
    let mut parts = t.strip_prefix('v').unwrap_or(t).split('.').map(|p| p.parse::<u64>().ok());
    let v = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(v)
}

fn words(v: Version) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

pub fn running() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// The version in GitHub's reply, unless it's a draft or a pre-release.
fn release_version(body: &str) -> Option<Version> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    if v["draft"] == true || v["prerelease"] == true {
        return None;
    }
    parse(v["tag_name"].as_str()?)
}

/// `found` when it's newer than `running`.
fn newer(found: Option<Version>, running: &str) -> Option<String> {
    found.filter(|f| parse(running).is_some_and(|r| *f > r)).map(words)
}

/// Ask GitHub (blocking: call off the main thread). Quiet on any failure.
pub fn check() {
    let found = match std::env::var(TEST_VAR) {
        Ok(t) => parse(&t),
        Err(_) => match fetch() {
            Ok(f) => {
                if let Some(v) = f {
                    crate::ui_state::update(|s| s.update_latest = Some(words(v)));
                }
                f
            }
            Err(e) => {
                eprintln!("[update] no answer from GitHub ({e:#})");
                None
            }
        },
    };
    if found.is_some() {
        *LATEST.lock().unwrap() = found;
    }
    eprintln!("[update] running {}, newest release {}", running(), found.map_or("unknown".into(), words));
}

fn fetch() -> anyhow::Result<Option<Version>> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("exiled-overlay/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(15))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if redirect_ok(a.url(), a.previous().len()) { a.follow() } else { a.stop() }
        }))
        .build()?;
    let resp = client.get(RELEASE_URL).header(reqwest::header::ACCEPT, "application/vnd.github+json").send()?;
    if resp.status() != reqwest::StatusCode::OK {
        anyhow::bail!("GitHub answered {}", resp.status());
    }
    let body = read_capped(resp, MAX_REPLY)?;
    Ok(release_version(&body))
}

/// A redirect is followed only to GitHub's API over https, and not often.
/// `hops`: redirects already followed.
fn redirect_ok(url: &reqwest::Url, hops: usize) -> bool {
    url.scheme() == "https" && url.host_str() == Some(API_HOST) && url.port().is_none() && hops < MAX_REDIRECTS
}

/// Read a reply, but no more than `max` bytes: a bigger one is refused.
fn read_capped(reply: impl std::io::Read, max: u64) -> anyhow::Result<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    reply.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        anyhow::bail!("reply over {max} bytes: not a release answer");
    }
    Ok(String::from_utf8(bytes)?)
}

/// The newer version to tell the user about, if any. Remembered between
/// starts, so the "!" stays even when GitHub can't be reached.
pub fn available() -> Option<String> {
    let heard = *LATEST.lock().unwrap();
    let found = heard.or_else(|| crate::ui_state::load().update_latest.as_deref().and_then(parse));
    newer(found, running())
}

/// The desktop notification, once per version.
pub fn notify_once() {
    let Some(v) = available() else { return };
    if crate::ui_state::load().update_notified.as_deref() == Some(v.as_str()) {
        return;
    }
    let shown = crate::notify::send_as(
        crate::notify::Kind::AppUpdate,
        "An update is available",
        &format!("Exiled Overlay {v} is out. Settings → Updates has the command."),
        Some(LINK),
    );
    if shown && std::env::var(TEST_VAR).is_err() {
        crate::ui_state::update(|s| s.update_notified = Some(v));
    }
}

/// How this copy was installed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Route {
    Git,
    Aur,
}

/// A package puts the program under /usr; the install script never does.
fn route_of(exe: &Path) -> Route {
    if exe.starts_with("/usr") && !exe.starts_with("/usr/local") { Route::Aur } else { Route::Git }
}

pub fn route() -> Route {
    route_of(&std::env::current_exe().unwrap_or_default())
}

/// The git command. `folder`: the user's own copy of the project, when
/// install.sh recorded it (`install_folder`); otherwise the user goes to
/// that folder themselves.
fn git_command(folder: Option<&str>) -> String {
    // --ff-only: a rewritten history (a force-push) or local changes make
    // git stop without changing anything, instead of merging the two.
    let update = "git pull --ff-only && bash install.sh";
    // A folder name with control characters (a line break) is never put
    // into a command to paste.
    let folder = folder.filter(|f| !f.chars().any(char::is_control));
    match folder {
        Some(f) if f.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)) => format!("cd {f} && {update}"),
        // A single quote can't be quoted the same way in every shell.
        Some(f) if !f.contains('\'') && !f.contains('\\') => format!("cd '{f}' && {update}"),
        _ => update.to_string(),
    }
}

/// The command that updates a copy installed by `route`.
pub fn command(route: Route) -> String {
    match route {
        Route::Git => git_command(install_folder().as_deref()),
        Route::Aur => {
            let has = |p: &str| Path::new("/usr/bin").join(p).exists();
            format!("{} -Syu", if !has("paru") && has("yay") { "yay" } else { "paru" })
        }
    }
}

// Where to update from (2026-12-26). The folder used to be the one the
// program was BUILT in, written into the program at build time: on the
// developer's machine that put a private path into the copied command,
// and into the program file. Nothing about a folder is built in now:
// install.sh writes the folder it was run from (the user's own clone)
// into a small file in the user's data folder, and the command uses it
// only while it is still a git copy with its install script.

/// The file install.sh writes: one line, the folder it was run from.
fn install_folder_file() -> Option<std::path::PathBuf> {
    Some(dirs::data_dir()?.join("exiled-overlay").join("install-folder"))
}

/// The user's own copy of the project, if install.sh recorded it and it is
/// still there.
fn install_folder() -> Option<String> {
    install_folder_from(&install_folder_file()?)
}

fn install_folder_from(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let folder = text.strip_suffix('\n').unwrap_or(&text);
    let p = Path::new(folder);
    let usable = p.is_absolute() && !folder.contains('\n') && p.join(".git").exists() && p.join("install.sh").is_file();
    usable.then(|| folder.to_string())
}

/// The note under the version in Settings → Updates.
pub fn settings_note() -> String {
    let Some(v) = available() else {
        return "Checked on GitHub when the overlay starts and once a day. It never installs anything by itself.".into();
    };
    let here = route();
    let (other, how) = match here {
        Route::Git => (Route::Aur, "from the AUR"),
        Route::Aur => (Route::Git, "with git, in the overlay's folder"),
    };
    let other_cmd = if other == Route::Git { git_command(None) } else { command(other) };
    let cmd = command(here);
    // Without a recorded folder the command has no "cd": say where to run it.
    let place = if here == Route::Git && !cmd.starts_with("cd ") { " in the folder you installed Exiled Overlay from" } else { "" };
    format!("Version {v} is out. Copy the command and run it in a terminal{place}, then quit the overlay and open it again.\n{cmd}\nInstalled {how}? Use: {other_cmd}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_proper_release_counts() {
        let rel = |tag: &str, more: &str| format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false{more}}}"#);
        let seen = |body: &str| newer(release_version(body), "0.1.0");
        assert_eq!(seen(&rel("v0.3.0", "")).as_deref(), Some("0.3.0"));
        assert_eq!(seen(&rel("0.1.1", "")).as_deref(), Some("0.1.1"));
        // Numbers, not letters: 0.10 is newer than 0.9.
        assert_eq!(newer(parse("0.10.0"), "0.9.0").as_deref(), Some("0.10.0"));
        assert_eq!(seen(&rel("v0.1.0", "")), None, "the same version");
        assert_eq!(seen(&rel("v0.0.9", "")), None, "an older one");
        assert_eq!(seen(&rel("v0.3.0-beta", "")), None);
        assert_eq!(seen(&rel("nightly", "")), None);
        assert_eq!(seen(r#"{"tag_name":"v0.3.0","prerelease":true}"#), None);
        // GitHub's reply while the repo is private or has no release.
        assert_eq!(seen(r#"{"message":"Not Found","status":"404"}"#), None);
        assert_eq!(seen("<html>"), None);
        assert!(parse(running()).is_some(), "our own version must be readable");
    }

    #[test]
    fn only_githubs_api_over_https_is_followed() {
        let ok = |u: &str, hops| redirect_ok(&reqwest::Url::parse(u).unwrap(), hops);
        assert!(ok("https://api.github.com/repositories/123/releases/latest", 0), "a renamed repository");
        assert!(ok("https://api.github.com/repositories/123/releases/latest", 1));
        assert!(!ok("https://api.github.com/repositories/123/releases/latest", 2), "not over and over");
        assert!(!ok("http://api.github.com/repos/x/y/releases/latest", 0), "never plain http");
        assert!(!ok("https://api.github.com.example.net/x", 0), "a look-alike host");
        assert!(!ok("https://evil.example/releases/latest", 0));
        assert!(!ok("https://api.github.com:8443/x", 0), "another port");
        assert!(RELEASE_URL.starts_with("https://api.github.com/"));
    }

    /// One real question to GitHub through the hardened client (not run
    /// by default): `cargo test live_github_answer -- --ignored --nocapture`.
    /// While the repository is private GitHub answers 404: an error here,
    /// which check turns into silence.
    #[test]
    #[ignore]
    fn live_github_answer() {
        println!("GitHub: {:?}", fetch().map_err(|e| e.to_string()));
    }

    #[test]
    fn an_oversized_reply_is_not_read() {
        let small = br#"{"tag_name":"v0.3.0","draft":false,"prerelease":false}"#;
        assert_eq!(read_capped(&small[..], 1024).unwrap().len(), small.len());
        let big = vec![b' '; 2048];
        assert!(read_capped(&big[..], 1024).is_err());
        assert!(read_capped(&[0xffu8, 0xfe][..], 1024).is_err(), "not text");
        // Exactly at the limit is fine.
        assert!(read_capped(&vec![b'x'; 1024][..], 1024).is_ok());
    }

    #[test]
    fn the_folder_comes_from_install_sh_never_from_the_build() {
        let d = std::env::temp_dir().join(format!("overlay-install-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let clone = d.join("my clone");
        std::fs::create_dir_all(clone.join(".git")).unwrap();
        std::fs::write(clone.join("install.sh"), "").unwrap();
        let file = d.join("install-folder");
        assert_eq!(install_folder_from(&file), None, "no file: no folder");
        std::fs::write(&file, format!("{}\n", clone.display())).unwrap();
        assert_eq!(install_folder_from(&file).as_deref(), Some(clone.to_str().unwrap()));
        assert!(git_command(install_folder_from(&file).as_deref()).starts_with("cd '"), "quoted: the name has a space");
        // Gone, not a git copy, relative, or two lines: not used.
        std::fs::write(&file, "relative/path\n").unwrap();
        assert_eq!(install_folder_from(&file), None);
        std::fs::write(&file, format!("{}\nmore\n", clone.display())).unwrap();
        assert_eq!(install_folder_from(&file), None);
        std::fs::write(&file, format!("{}\n", d.display())).unwrap();
        assert_eq!(install_folder_from(&file), None, "no .git there");
        // Nothing about the build folder is in the program's update code.
        let src = include_str!("app_update.rs");
        let built_in = ["CARGO", "MANIFEST", "DIR"].join("_");
        assert!(!src.contains(&built_in), "the build folder is never used");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_command_fits_how_it_was_installed() {
        assert_eq!(route_of(Path::new("/usr/bin/exiled-overlay")), Route::Aur);
        assert_eq!(route_of(Path::new("/home/u/.local/bin/exiled-overlay")), Route::Git);
        assert_eq!(route_of(Path::new("/home/u/exiled-overlay/target/release/exiled-overlay")), Route::Git);
        assert_eq!(git_command(Some("/home/u/exiled-overlay")), "cd /home/u/exiled-overlay && git pull --ff-only && bash install.sh");
        assert_eq!(git_command(Some("/home/u/my games/eo")), "cd '/home/u/my games/eo' && git pull --ff-only && bash install.sh");
        assert_eq!(git_command(Some("/home/u/it's")), "git pull --ff-only && bash install.sh");
        assert_eq!(git_command(Some("/home/u/a\nrm -rf x")), "git pull --ff-only && bash install.sh", "no line breaks");
        assert_eq!(git_command(Some("/home/u/$(x)")), "cd '/home/u/$(x)' && git pull --ff-only && bash install.sh", "quoted: never run");
        assert!(command(Route::Aur).ends_with(" -Syu"));
    }
}
