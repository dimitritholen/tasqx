//! Where the webview may go.

/// Whether the webview may navigate to `url`: only the app's own pages, the
/// bundled origin (`tauri://localhost`, or `http(s)://tauri.localhost` on
/// Windows) and, in a dev run, the dev server's origin. A link clicked past
/// `open_url` (a middle click, the context menu) goes nowhere.
pub(crate) fn app_navigation(url: &tauri::Url, dev: Option<&tauri::Url>) -> bool {
    let bundled = match url.scheme() {
        "tauri" => url.host_str() == Some("localhost"),
        "http" | "https" => url.host_str() == Some("tauri.localhost"),
        _ => false,
    };
    bundled || dev.is_some_and(|dev| dev.origin() == url.origin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_webview_stays_on_the_app_origin() {
        let dev = tauri::Url::parse("http://localhost:1420/").unwrap();
        let ok = |raw: &str, dev: Option<&tauri::Url>| {
            app_navigation(&tauri::Url::parse(raw).unwrap(), dev)
        };
        assert!(ok("tauri://localhost/#/notes", None));
        assert!(ok("http://tauri.localhost/index.html", None));
        assert!(ok("https://tauri.localhost/", None));
        assert!(ok("http://localhost:1420/#/notes", Some(&dev)));
        for refused in [
            "https://example.com/",
            "http://localhost:1420/",
            "http://tauri.localhost.evil.com/",
            "tauri://evil/",
            "file:///etc/passwd",
        ] {
            assert!(!ok(refused, None), "{refused}");
        }
        assert!(!ok("http://localhost:1421/", Some(&dev)));
    }
}
