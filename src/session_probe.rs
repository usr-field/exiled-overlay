// Session-cookie probe (POESESSID), 2026-11-19. A one-off check of
// what GGG does when the overlay sends a session cookie: does it add the
// Account rate rules, and what are they?
//
//   Settings → Trade account                (saves the cookie)
//   exiled-overlay --probe-session       (two searches: with and without;
//                                            a developer build only)
//
// Privacy, all binding:
// - The cookie is read from ~/.config/exiled-overlay/poesessid (only the
//   user can read it: permissions 600). It is never printed: only "set" and
//   its length.
// - It goes only to www.pathofexile.com, over HTTPS, as the Cookie header.
// - The saved capture keeps the status and the rate-limit lines only. Every
//   Set-Cookie line is dropped (GGG may send a renewed session). The file
//   is then checked for the cookie value, and deleted if it's found.
// - Two search requests in all, far inside every published rule.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// Where the capture is saved: beside the cookie file.
fn capture_path() -> PathBuf {
    crate::session::file().with_file_name("session-probe-run.txt")
}

/// The lines worth keeping from a reply: status and rate limits. Never a
/// cookie, never Set-Cookie, never anything else.
pub fn keep_lines(status: u16, headers: &[(String, String)]) -> Vec<String> {
    let mut out = vec![format!("status: {status}")];
    for (k, v) in headers {
        let k = k.to_ascii_lowercase();
        if k.starts_with("x-rate-limit") || k == "retry-after" {
            out.push(format!("{k}: {v}"));
        }
    }
    out
}

/// True when the text contains the secret (the self-check before keeping a
/// capture).
pub fn leaks(text: &str, secret: &str) -> bool {
    !secret.is_empty() && text.contains(secret)
}

fn read_cookie(path: &Path) -> Result<String> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).with_context(|| {
        format!("no cookie file at {} — save a POESESSID in Settings → Trade account first", path.display())
    })?;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o077 != 0 {
        bail!("{} can be read by others (permissions {mode:o}); it must be 600. Fix: chmod 600 {}", path.display(), path.display());
    }
    let v = std::fs::read_to_string(path)?.trim().to_string();
    if v.is_empty() {
        bail!("the cookie file is empty");
    }
    Ok(v)
}

/// What GGG's Set-Cookie lines did with the session, in words (never the
/// value): it answers "does the POESESSID get refreshed?"
pub fn session_change(set_cookies: &[String], sent: Option<&str>) -> &'static str {
    let new = set_cookies.iter().find_map(|c| {
        let v = c.split(';').next()?.trim().strip_prefix("POESESSID=")?;
        Some(v.to_string())
    });
    match (new, sent) {
        (None, _) if set_cookies.is_empty() => "no Set-Cookie at all",
        (None, _) => "cookies set, but not POESESSID",
        (Some(_), None) => "GGG handed out a new POESESSID (anonymous)",
        (Some(v), Some(s)) if v == s => "the SAME POESESSID sent back (session kept, not replaced)",
        (Some(v), Some(_)) if v.is_empty() || v.eq_ignore_ascii_case("deleted") => "GGG cleared the POESESSID (session ended)",
        (Some(_), Some(_)) => "a DIFFERENT POESESSID (GGG replaced the session)",
    }
}

fn one_search(client: &reqwest::blocking::Client, league: &str, cookie: Option<&str>) -> Result<(u16, Vec<(String, String)>, &'static str)> {
    let url = format!(
        "https://www.pathofexile.com/api/trade2/search/{}",
        url_encode(league)
    );
    let body = serde_json::json!({
        "query": { "status": { "option": crate::trade::SEARCH_STATUS }, "type": "Heavy Belt" },
        "sort": { "price": "asc" }
    });
    let mut req = client.post(url).json(&body);
    if let Some(c) = cookie {
        req = req.header("Cookie", format!("POESESSID={c}"));
    }
    let resp = req.send().context("sending the search")?;
    let status = resp.status().as_u16();
    let set_cookies: Vec<String> = resp
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(str::to_string))
        .collect();
    let set_cookie = session_change(&set_cookies, cookie);
    let headers = resp
        .headers()
        .iter()
        .filter(|(k, _)| *k != reqwest::header::SET_COOKIE)
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("?").to_string()))
        .collect();
    Ok((status, headers, set_cookie))
}

fn url_encode(s: &str) -> String {
    crate::trade::url_part(s)
}

/// Plain-English reading of the rules header.
fn rules_of(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("x-rate-limit-rules"))
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| "(none sent)".into())
}

pub fn run() -> Result<()> {
    let path = crate::session::file();
    let cookie = read_cookie(&path)?;
    println!("Cookie file: {} — set, {} characters, private (600).", path.display(), cookie.len());
    let league = crate::config::load().league;
    let client = reqwest::blocking::ClientBuilder::new()
        .user_agent(crate::trade::UA)
        .timeout(std::time::Duration::from_secs(20))
        .build()?;

    let (s1, h1, sc1) = one_search(&client, &league, None)?;
    std::thread::sleep(std::time::Duration::from_secs(2));
    let (s2, h2, sc2) = one_search(&client, &league, Some(&cookie))?;

    let mut text = String::new();
    text.push_str(&format!(
        "Session-cookie probe, {} — league {league}\nOne search without the cookie, one with it. Cookie values and Set-Cookie lines are never saved.\n\n",
        crate::history::now_utc()
    ));
    text.push_str("== without the cookie\n");
    text.push_str(&keep_lines(s1, &h1).join("\n"));
    text.push_str(&format!("\nSet-Cookie (values never saved): {sc1}\n\n== with the cookie\n"));
    text.push_str(&keep_lines(s2, &h2).join("\n"));
    text.push_str(&format!("\nSet-Cookie (values never saved): {sc2}\n"));

    // Self-check: the secret must not be in what we're about to keep.
    if leaks(&text, &cookie) {
        bail!("SAFETY STOP: the capture contained the cookie, so nothing was saved");
    }
    let out = capture_path();
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&out, &text)?;
    let saved = std::fs::read_to_string(&out)?;
    if leaks(&saved, &cookie) {
        let _ = std::fs::remove_file(&out);
        bail!("SAFETY STOP: the saved file contained the cookie, so it was deleted");
    }

    println!();
    println!("Without the cookie: status {s1}, rules: {}", rules_of(&h1));
    println!("With the cookie:    status {s2}, rules: {}", rules_of(&h2));
    let account = rules_of(&h2).to_ascii_lowercase().contains("account");
    println!();
    println!(
        "{}",
        if account {
            "GGG added Account rules: the cookie was accepted as a logged-in session."
        } else {
            "No Account rules: GGG treated the cookie as anonymous (expected for a dummy or expired cookie)."
        }
    );
    println!("Session after the search: {sc2}.");
    println!("Saved (cookie-free, checked): {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_status_and_rate_lines_are_kept() {
        let h = vec![
            ("X-Rate-Limit-Rules".to_string(), "Ip,Account".to_string()),
            ("X-Rate-Limit-Ip".to_string(), "5:10:60".to_string()),
            ("Retry-After".to_string(), "60".to_string()),
            ("Set-Cookie".to_string(), "POESESSID=abc; path=/".to_string()),
            ("Cookie".to_string(), "POESESSID=abc".to_string()),
            ("Server".to_string(), "x".to_string()),
        ];
        let kept = keep_lines(200, &h).join("\n");
        assert!(kept.contains("x-rate-limit-rules: Ip,Account") && kept.contains("retry-after: 60"));
        assert!(!kept.to_lowercase().contains("cookie") && !kept.contains("abc"), "{kept}");
        assert!(!kept.contains("server"));
    }

    #[test]
    fn set_cookie_is_described_never_shown() {
        let sent = Some("aaaa1111");
        let same = vec!["POESESSID=aaaa1111; path=/; secure".to_string()];
        let diff = vec!["POESESSID=bbbb2222; path=/".to_string()];
        assert!(session_change(&same, sent).contains("SAME"));
        assert!(session_change(&diff, sent).contains("DIFFERENT"));
        assert!(!session_change(&diff, sent).contains("bbbb"));
        assert_eq!(session_change(&[], sent), "no Set-Cookie at all");
        assert!(session_change(&["cf_bm=x; path=/".into()], sent).contains("not POESESSID"));
        assert!(session_change(&diff, None).contains("anonymous"));
    }

    #[test]
    fn the_self_check_finds_the_secret() {
        assert!(leaks("x POESESSID=s3cr3t y", "s3cr3t"));
        assert!(!leaks("nothing here", "s3cr3t"));
        assert!(!leaks("anything", ""), "an empty secret is never 'found'");
    }

    #[test]
    fn a_readable_cookie_file_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!("poe2-cookie-test-{}", std::process::id()));
        std::fs::write(&p, "dummy\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        let e = read_cookie(&p).unwrap_err().to_string();
        assert!(e.contains("must be 600") && !e.contains("dummy"), "{e}");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read_cookie(&p).unwrap(), "dummy");
        let _ = std::fs::remove_file(&p);
    }
}
