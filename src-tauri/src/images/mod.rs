//! Button images. Every input (a file picked by the user, a program icon, a bundled pack icon)
//! is decoded and re-encoded here as a small PNG; original bytes are never stored or served.
//!
//! Files live in `<data dir>/images/<sha256 of the PNG>.png`. The id is the only thing the config
//! and the panel ever carry, and it is strictly 64 lowercase hex characters, so it can never be
//! used as a path.

pub mod exe;
pub mod pack;

use crate::error::{AppError, Result};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use resvg::{tiny_skia, usvg};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// Longest side of a stored image, in pixels.
pub const MAX_SIDE: u32 = 192;
/// Largest input file accepted.
pub const MAX_INPUT_BYTES: u64 = 10 * 1024 * 1024;
/// Largest SVG accepted.
pub const MAX_SVG_BYTES: usize = 1024 * 1024;
/// Deepest element nesting accepted in an SVG (deeper documents could exhaust the stack).
const MAX_SVG_DEPTH: u32 = 64;
/// Largest width or height of an input bitmap.
const MAX_DIMENSION: u32 = 8192;
/// Largest number of pixels of an input bitmap (decompression bombs).
const MAX_PIXELS: u64 = 24_000_000;
/// Memory a decoder may allocate.
const MAX_ALLOC: u64 = 128 * 1024 * 1024;
/// Largest stored file that is read back; a 192x192 RGBA PNG stays well below it.
pub(crate) const MAX_STORED_BYTES: u64 = 256 * 1024;
/// Unreferenced files younger than this are kept: they may belong to an unsaved editor draft.
pub const GC_MIN_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Whether `id` has the shape of an image id: 64 lowercase hex characters.
pub fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Folder holding the stored images.
pub fn images_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("images")
}

pub(crate) fn id_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn refused(reason: &str) -> AppError {
    AppError::Input(format!("image: {reason}"))
}

/// Reads a file picked by the user, refusing anything larger than [`MAX_INPUT_BYTES`].
pub fn read_input(path: &Path) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_INPUT_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(refused("the file is too large"));
    }
    Ok(bytes)
}

/// Converts an input file (PNG, JPEG, WebP, GIF or SVG, told apart by content) to the stored PNG.
pub fn process(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(refused("the file is too large"));
    }
    match image::guess_format(bytes) {
        Ok(
            format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif),
        ) => process_bitmap(bytes, format),
        _ if looks_like_svg(bytes) => render_svg(bytes),
        _ => Err(refused(
            "unsupported format (use PNG, JPG, WebP, GIF or SVG)",
        )),
    }
}

/// Decodes a bitmap (the first frame of an animation) and downscales it.
fn process_bitmap(bytes: &[u8], format: ImageFormat) -> Result<Vec<u8>> {
    let unreadable = |_| refused("the file is damaged or too large");
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_ALLOC);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
        || decoder.total_bytes() > MAX_ALLOC
    {
        return Err(refused("the picture has too many pixels"));
    }
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    encode_png(downscale(picture.into_rgba8()))
}

/// Shrinks to at most [`MAX_SIDE`], keeping the aspect ratio. Colors are premultiplied by alpha
/// while resampling so transparent pixels do not bleed into the edges.
fn downscale(mut picture: RgbaImage) -> RgbaImage {
    if picture.width() <= MAX_SIDE && picture.height() <= MAX_SIDE {
        return picture;
    }
    for p in picture.pixels_mut() {
        let a = u16::from(p[3]);
        for c in 0..3 {
            p[c] = ((u16::from(p[c]) * a + 127) / 255) as u8;
        }
    }
    let mut small = DynamicImage::ImageRgba8(picture)
        .resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
        .into_rgba8();
    unpremultiply(&mut small);
    small
}

fn unpremultiply(picture: &mut RgbaImage) {
    for p in picture.pixels_mut() {
        let a = u32::from(p[3]);
        if a == 0 {
            p.0 = [0; 4];
            continue;
        }
        for c in 0..3 {
            p[c] = ((u32::from(p[c]) * 255 + a / 2) / a).min(255) as u8;
        }
    }
}

fn encode_png(picture: RgbaImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(picture)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|_| refused("could not encode the picture"))?;
    Ok(out.into_inner())
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    bytes.trim_ascii_start().starts_with(b"<")
}

/// Rasterises an SVG. Nothing outside the document is ever read: no files, URLs, embedded
/// images or system fonts (text is not drawn). Entity definitions, patterns and filters are
/// refused because they can make a tiny file use huge amounts of memory.
pub fn render_svg(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() > MAX_SVG_BYTES {
        return Err(refused("the SVG is too large"));
    }
    if bytes.windows(8).any(|w| w == b"<!ENTITY") {
        return Err(refused("SVG entity definitions are not supported"));
    }
    let options = usvg::Options {
        resources_dir: None,
        max_depth: MAX_SVG_DEPTH,
        ..usvg::Options::default()
    };
    // The default resolvers read local files named by `<image href>`: resolve nothing.
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let text = std::str::from_utf8(bytes).map_err(|_| refused("the SVG is not valid text"))?;
    let tree = usvg::Tree::from_data(text.as_bytes(), &options, &resolvers)
        .map_err(|_| refused("the SVG could not be read"))?;
    if !tree.patterns().is_empty() || !tree.filters().is_empty() {
        return Err(refused("SVG patterns and filters are not supported"));
    }
    let size = tree.size();
    let scale = MAX_SIDE as f32 / size.width().max(size.height());
    if !scale.is_finite() || scale <= 0.0 {
        return Err(refused("the SVG has no usable size"));
    }
    let side = |v: f32| ((v * scale).round() as u32).clamp(1, MAX_SIDE);
    let mut pixmap = tiny_skia::Pixmap::new(side(size.width()), side(size.height()))
        .ok_or_else(|| refused("the SVG has no usable size"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let (width, height) = (pixmap.width(), pixmap.height());
    let mut picture = RgbaImage::from_raw(width, height, pixmap.take())
        .ok_or_else(|| refused("could not render the SVG"))?;
    unpremultiply(&mut picture);
    encode_png(picture)
}

/// Stores a PNG produced by this module and returns its id. Rewriting an existing file renews
/// its age, so a re-imported picture is not collected before the config is saved.
pub fn store(data_dir: &Path, png: &[u8]) -> Result<String> {
    if png.len() as u64 > MAX_STORED_BYTES {
        return Err(refused("the result is too large"));
    }
    let id = id_of(png);
    let dir = images_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!("{id}.{n}.tmp"));
    std::fs::write(&tmp, png)?;
    std::fs::rename(&tmp, dir.join(format!("{id}.png"))).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(id)
}

/// The stored PNG of `id`, or `None` when the id is invalid, the file is missing or its content
/// no longer matches the id.
pub fn load(data_dir: &Path, id: &str) -> Option<Arc<[u8]>> {
    if !valid_id(id) {
        return None;
    }
    let file = std::fs::File::open(images_dir(data_dir).join(format!("{id}.png"))).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_STORED_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let intact = bytes.len() as u64 <= MAX_STORED_BYTES && id_of(&bytes) == id;
    intact.then(|| bytes.into())
}

/// Deletes stored images that are not `referenced` and are at least `min_age` old. Only files
/// named like an image id are ever touched. Returns how many were removed.
pub fn collect_garbage(data_dir: &Path, referenced: &HashSet<&str>, min_age: Duration) -> usize {
    let Ok(entries) = std::fs::read_dir(images_dir(data_dir)) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".png")) else {
            continue;
        };
        if !valid_id(id) || referenced.contains(id) {
            continue;
        }
        let old_enough = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age >= min_age);
        if old_enough && std::fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests;
