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

/// Looks up an asset by request path (`/index.html` is an alias of `/`).
pub fn find(path: &str) -> Option<&'static Asset> {
    let path = if path == "/index.html" { "/" } else { path };
    ASSETS.iter().find(|a| a.path == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_is_embedded_and_aliased() {
        assert!(find("/").is_some_and(|a| !a.bytes.is_empty()));
        assert!(find("/index.html").is_some());
        assert!(find("/../Cargo.toml").is_none());
        assert!(find("/nope").is_none());
    }
}
