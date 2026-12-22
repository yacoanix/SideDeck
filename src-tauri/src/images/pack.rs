//! The bundled icon pack: a subset of Tabler Icons (MIT), vendored by
//! `scripts/vendor-tabler-icons.mjs`. The license text travels inside the file.

use crate::error::{AppError, Result};
use crate::layout::valid_color;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// One icon of the pack.
#[derive(Debug, Serialize, Deserialize)]
pub struct PackIcon {
    pub name: String,
    /// Words the picker searches besides the name.
    pub tags: Vec<String>,
    /// Outline SVG that draws with `currentColor`.
    pub svg: String,
}

#[derive(Deserialize)]
struct Pack {
    license: String,
    icons: Vec<PackIcon>,
}

fn pack() -> &'static Pack {
    static PACK: OnceLock<Pack> = OnceLock::new();
    PACK.get_or_init(|| {
        serde_json::from_str(include_str!("../../assets/tabler-icons.json")).unwrap_or(Pack {
            license: String::new(),
            icons: Vec::new(),
        })
    })
}

/// Every icon of the pack, sorted by name.
pub fn icons() -> &'static [PackIcon] {
    &pack().icons
}

/// The license of the pack.
pub fn license() -> &'static str {
    &pack().license
}

/// Rasterises the icon `name` in `color` (`#rgb` or `#rrggbb`) to a PNG.
pub fn render(name: &str, color: &str) -> Result<Vec<u8>> {
    if !valid_color(color) {
        return Err(AppError::Input("image: invalid color".into()));
    }
    let icon = icons()
        .iter()
        .find(|i| i.name == name)
        .ok_or_else(|| AppError::Input("image: unknown icon".into()))?;
    super::render_svg(icon.svg.replace("currentColor", color).as_bytes())
}
