//! Opening a tasqx release page or a note's link in the default browser.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// The pages the newer-release notice links (D230), and the only URLs the host
/// opens. A fixed prefix and a plain character set, so the string handed to
/// the OS opener can only ever be one of those pages.
const RELEASE_PAGES: &str = "https://github.com/dimitritholen/tasqx/releases/";

fn release_page(url: &str) -> Option<&str> {
    let rest = url.strip_prefix(RELEASE_PAGES)?;
    let plain = !rest.is_empty()
        && !rest.contains("..")
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b));
    plain.then_some(url)
}

/// Open a tasqx release page in the default browser. The app never downloads
/// or installs anything itself (D10); this is the whole of "update".
#[tauri::command]
pub(crate) fn open_release_page(url: String) -> Result<(), String> {
    let url = release_page(&url).ok_or("not a tasqx release page")?;
    open_in_browser(url)
}

/// The longest link `open_url` hands on; a note's link is a page, not a payload.
const MAX_URL_LEN: usize = 2048;

/// A link out of a note body, as the one string the OS opener gets (D241):
/// http or https with a host and no userinfo, no whitespace or control
/// character anywhere (checked before parsing, which would quietly strip
/// some), no backslash once normalised, at most `MAX_URL_LEN` bytes. Answers
/// the parser's serialization, so what is opened is exactly what was validated.
fn link_to_open(raw: &str) -> Result<String, String> {
    if raw.len() > MAX_URL_LEN {
        return Err(format!("link longer than {MAX_URL_LEN} bytes"));
    }
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("link holds whitespace or a control character".into());
    }
    let url = tauri::Url::parse(raw).map_err(|e| format!("not a link: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https links are opened".into());
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err("link has no host".into());
    }
    // `https://google.com@evil.com/` reads as google.com and goes to evil.com.
    if !url.username().is_empty() || url.password().is_some() {
        return Err("link carries a user name or password".into());
    }
    if url.as_str().contains('\\') {
        return Err("link holds a backslash".into());
    }
    Ok(url.into())
}

/// Open a link from a note in the default browser.
#[tauri::command]
pub(crate) fn open_url(url: String) -> Result<(), String> {
    open_in_browser(&link_to_open(&url)?)
}

/// The program and arguments that open `url` on `os` (`std::env::consts::OS`).
/// Never `explorer` on Windows: it splits its argument on commas and honours
/// `/root,<path>` and `/select,`, so a URL could name a local binary.
/// `FileProtocolHandler` hands its whole argument to the URL handler.
fn opener_for<'a>(os: &str, url: &'a str) -> (&'static str, Vec<&'a str>) {
    match os {
        "windows" => ("rundll32", vec!["url.dll,FileProtocolHandler", url]),
        "macos" => ("open", vec![url]),
        _ => ("xdg-open", vec![url]),
    }
}

/// Hand one validated URL to the OS opener as its own argument, no shell.
fn open_in_browser(url: &str) -> Result<(), String> {
    let (program, args) = opener_for(std::env::consts::OS, url);
    let mut child = std::process::Command::new(program)
        .args(args)
        .spawn()
        .map_err(|e| e.to_string())?;
    // Reaped off the command thread; the opener's exit status says nothing
    // useful.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_tasqx_release_page_is_opened() {
        let page = "https://github.com/dimitritholen/tasqx/releases/tag/v0.16.0";
        assert_eq!(release_page(page), Some(page));
        for refused in [
            "https://github.com/dimitritholen/tasqx/releases/",
            "https://github.com/dimitritholen/tasqx/releases/../../evil",
            "https://github.com/dimitritholen/tasqx/releases/tag/v1 & calc",
            "https://github.com/dimitritholen/tasqx/releases/tag/v1?x=\"y\"",
            "https://example.com/dimitritholen/tasqx/releases/tag/v1",
            "file:///etc/passwd",
        ] {
            assert_eq!(release_page(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_plain_http_or_https_link_is_opened() {
        for (given, opened) in [
            ("https://example.com", "https://example.com/"),
            (
                "http://example.com/a/b?q=1#frag",
                "http://example.com/a/b?q=1#frag",
            ),
            ("HTTPS://Example.COM/path", "https://example.com/path"),
            ("https://127.0.0.1:8080/x", "https://127.0.0.1:8080/x"),
            ("https://[::1]/", "https://[::1]/"),
            (
                "https://example.com/caf%C3%A9",
                "https://example.com/caf%C3%A9",
            ),
        ] {
            assert_eq!(link_to_open(given).as_deref(), Ok(opened), "{given}");
        }
    }

    #[test]
    fn anything_but_a_plain_web_link_is_refused() {
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
        for refused in [
            "",
            "example.com",
            "/etc/passwd",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<b>x</b>",
            "mailto:me@example.com",
            "ftp://example.com/",
            "httpx://example.com/",
            "https:",
            "https://",
            "https://exa mple.com/",
            " https://example.com/",
            "https://example.com/ ",
            "https://example.com/\tx",
            "https://example.com/\nx",
            "https://example.com/\u{7f}",
            "https://example.com/\u{85}",
            "https://example.com/\u{a0}",
            "https://example.com/\u{2028}",
            "https://example.com/\0",
            "https://google.com@evil.com/",
            "https://user:pass@example.com/",
            "https://:pass@example.com/",
            "https://example.com/?a=\\b",
            long.as_str(),
        ] {
            assert!(link_to_open(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn the_explorer_comma_payload_never_reaches_explorer() {
        // Explorer splits its argument on commas and honours `/root,<path>`;
        // the URL itself is legal, so the opener is what has to be safe.
        let payload = "https://x/?a,/root,C:\\Windows\\System32\\calc.exe";
        assert!(
            link_to_open(payload).is_err(),
            "a backslash survives in the query"
        );
        let commas = link_to_open("https://x/?a,/root,C:/Windows/calc.exe").unwrap();
        let (program, args) = opener_for("windows", &commas);
        assert_eq!(program, "rundll32");
        assert_eq!(args, ["url.dll,FileProtocolHandler", commas.as_str()]);
        assert_ne!(program, "explorer");
    }

    #[test]
    fn each_platform_hands_the_url_on_as_one_argument() {
        let url = "https://example.com/";
        assert_eq!(opener_for("macos", url), ("open", vec![url]));
        assert_eq!(opener_for("linux", url), ("xdg-open", vec![url]));
        assert_eq!(opener_for("freebsd", url), ("xdg-open", vec![url]));
    }
}
