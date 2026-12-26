//! The tablet panel (`panel/`), embedded in the binary and served by the local server.

/// An embedded static file.
pub struct Asset {
    pub path: &'static str,
    pub mime: &'static str,
    pub bytes: &'static [u8],
}

macro_rules! asset {
    ($path:literal, $mime:literal, $file:literal) => {
        Asset {
            path: $path,
            mime: $mime,
            bytes: include_bytes!(concat!("../../panel/", $file)),
        }
    };
}

static ASSETS: &[Asset] = &[
    asset!("/", "text/html; charset=utf-8", "index.html"),
    asset!("/panel.css", "text/css; charset=utf-8", "panel.css"),
    asset!("/themes.css", "text/css; charset=utf-8", "themes.css"),
    asset!("/faces.js", "text/javascript; charset=utf-8", "faces.js"),
    asset!("/core.js", "text/javascript; charset=utf-8", "core.js"),
    asset!(
        "/indicators.js",
        "text/javascript; charset=utf-8",
        "indicators.js"
    ),
    asset!("/panel.js", "text/javascript; charset=utf-8", "panel.js"),
    asset!(
        "/manifest.webmanifest",
        "application/manifest+json",
        "manifest.webmanifest"
    ),
    asset!("/icons/favicon-32.png", "image/png", "icons/favicon-32.png"),
    asset!(
        "/icons/apple-touch-icon.png",
        "image/png",
        "icons/apple-touch-icon.png"
    ),
    asset!("/icons/icon-192.png", "image/png", "icons/icon-192.png"),
    asset!("/icons/icon-512.png", "image/png", "icons/icon-512.png"),
];

/// Identifies this exact set of panel files (a hash of every path and byte). It changes whenever
/// the app is rebuilt with a different panel, so the device can tell its loaded copy went stale
/// and reload. It is also the ETag of every asset.
pub fn build_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for asset in ASSETS {
            asset.path.hash(&mut hasher);
            asset.bytes.hash(&mut hasher);
        }
        format!("{:016x}", hasher.finish())
    })
}

/// Looks up an asset by request path (`/index.html` is an alias of `/`).
pub fn find(path: &str) -> Option<&'static Asset> {
    let path = if path == "/index.html" { "/" } else { path };
    ASSETS.iter().find(|a| a.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_id_is_stable_and_hex() {
        let id = build_id();
        assert_eq!(id, build_id());
        assert_eq!(id.len(), 16);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn every_panel_script_the_page_loads_is_embedded() {
        let html = std::str::from_utf8(find("/").unwrap().bytes).unwrap();
        for src in html.split("src=\"").skip(1) {
            let file = src.split('"').next().unwrap();
            assert!(find(&format!("/{file}")).is_some(), "{file}");
        }
    }

    #[test]
    fn every_panel_stylesheet_the_page_loads_is_embedded() {
        let html = std::str::from_utf8(find("/").unwrap().bytes).unwrap();
        for file in ["panel.css", "themes.css"] {
            assert!(html.contains(file) && find(&format!("/{file}")).is_some());
        }
    }

    #[test]
    fn index_is_embedded_and_aliased() {
        assert!(find("/").is_some_and(|a| !a.bytes.is_empty()));
        assert!(find("/index.html").is_some());
        assert!(find("/../Cargo.toml").is_none());
        assert!(find("/nope").is_none());
    }
}
