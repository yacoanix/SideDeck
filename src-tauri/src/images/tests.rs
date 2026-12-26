use super::*;
use image::Rgba;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sidedeck-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn encoded(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let picture = RgbaImage::from_pixel(width, height, Rgba([200, 40, 40, 255]));
    let picture = if format == ImageFormat::Jpeg {
        DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(picture).into_rgb8())
    } else {
        DynamicImage::ImageRgba8(picture)
    };
    let mut out = Cursor::new(Vec::new());
    picture.write_to(&mut out, format).unwrap();
    out.into_inner()
}

fn decoded(png: &[u8]) -> RgbaImage {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    image::load_from_memory(png).unwrap().into_rgba8()
}

#[test]
fn ids_are_64_lowercase_hex_and_never_paths() {
    assert!(valid_id(&"a1".repeat(32)));
    for bad in [
        "",
        "abc",
        &"a".repeat(63),
        &"a".repeat(65),
        &"A".repeat(64),
        &"g".repeat(64),
        &format!("..\\{}", "a".repeat(61)),
        &format!("../{}", "a".repeat(61)),
        &format!("{}/x", "a".repeat(62)),
        &format!("C:{}", "a".repeat(62)),
    ] {
        assert!(!valid_id(bad), "{bad:?}");
        assert!(load(Path::new("."), bad).is_none());
    }
}

#[test]
fn every_accepted_format_becomes_a_small_png() {
    for format in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::WebP,
        ImageFormat::Gif,
    ] {
        let out = decoded(&process(&encoded(400, 200, format)).unwrap());
        assert_eq!(out.dimensions(), (192, 96), "{format:?}");
    }
    // Small pictures are not enlarged.
    let out = decoded(&process(&encoded(20, 30, ImageFormat::Png)).unwrap());
    assert_eq!(out.dimensions(), (20, 30));
}

#[test]
fn transparency_survives_downscaling_without_dark_fringes() {
    let picture = RgbaImage::from_fn(384, 384, |x, _| {
        if x < 192 {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png).unwrap();
    let out = decoded(&process(&bytes.into_inner()).unwrap());
    assert_eq!(out.get_pixel(10, 10).0, [255, 255, 255, 255]);
    assert_eq!(out.get_pixel(180, 10)[3], 0);
    for p in out.pixels().filter(|p| p[3] > 16) {
        assert!(p[0] > 230, "dark fringe: {p:?}");
    }
}

#[test]
fn an_animated_gif_keeps_only_its_first_frame() {
    let mut bytes = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
        for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            let frame = RgbaImage::from_pixel(8, 8, Rgba(color));
            encoder.encode_frame(image::Frame::new(frame)).unwrap();
        }
    }
    let out = decoded(&process(&bytes).unwrap());
    assert!(out.get_pixel(0, 0)[0] > 200 && out.get_pixel(0, 0)[2] < 60);
}

#[test]
fn oversized_and_malformed_inputs_are_refused() {
    let huge = vec![0u8; MAX_INPUT_BYTES as usize + 1];
    assert!(process(&huge).is_err());
    let png = encoded(64, 64, ImageFormat::Png);
    assert!(process(&png[..30]).is_err());
    assert!(process(b"").is_err());
    assert!(process(b"just some text").is_err());
    assert!(process(b"BM\0\0\0\0\0\0\0\0").is_err());
    assert!(process(b"<html></html>").is_err());
    // More pixels or a longer side than accepted.
    assert!(process(&encoded(9000, 1, ImageFormat::Png)).is_err());
    assert!(process(&encoded(6000, 5000, ImageFormat::Png)).is_err());
}

#[test]
fn a_header_claiming_huge_dimensions_is_refused_before_decoding() {
    // A GIF screen of 65535x65535 in a few bytes.
    let mut bomb = b"GIF89a".to_vec();
    bomb.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0, 0, 0]);
    bomb.extend_from_slice(&[0x2c, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 2, 0, 0x3b]);
    assert!(process(&bomb).is_err());
}

#[test]
fn svg_is_rasterised_to_the_target_size() {
    let svg =
        br##"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="10" height="5">
        <rect width="10" height="5" fill="#00ff00"/></svg>"##;
    let out = decoded(&process(svg).unwrap());
    assert_eq!(out.dimensions(), (192, 96));
    assert_eq!(out.get_pixel(96, 48).0, [0, 255, 0, 255]);
}

#[test]
fn svg_never_reads_files_or_embedded_images() {
    let dir = temp_dir("images-svg-href");
    std::fs::create_dir_all(&dir).unwrap();
    let secret = dir.join("secret.png");
    std::fs::write(&secret, encoded(8, 8, ImageFormat::Png)).unwrap();
    let nested = dir.join("secret.svg");
    std::fs::write(
        &nested,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8"/></svg>"#,
    )
    .unwrap();
    let path = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let data = {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(std::fs::read(&secret).unwrap())
    };
    for href in [
        path(&secret),
        format!("file:///{}", path(&secret)),
        path(&nested),
        "https://example.com/x.png".to_owned(),
        format!("data:image/png;base64,{data}"),
    ] {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
               width="8" height="8"><image width="8" height="8" xlink:href="{href}"/></svg>"#
        );
        let out = decoded(&process(svg.as_bytes()).unwrap());
        assert!(out.pixels().all(|p| p[3] == 0), "{href} was drawn");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn dangerous_svg_features_are_refused() {
    let wrap = |body: &str| {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">{body}</svg>"#)
    };
    let entity = format!(
        r#"<!DOCTYPE svg [<!ENTITY a "aaaaaaaaaa">]>{}"#,
        wrap("<title>&a;</title>")
    );
    assert!(process(entity.as_bytes()).is_err());
    let pattern = wrap(
        r#"<pattern id="p" width="100000" height="100000" patternUnits="userSpaceOnUse">
           <rect width="1" height="1"/></pattern><rect width="8" height="8" fill="url(#p)"/>"#,
    );
    assert!(process(pattern.as_bytes()).is_err());
    let filter = wrap(
        r#"<filter id="f"><feGaussianBlur stdDeviation="5000"/></filter>
           <rect width="8" height="8" filter="url(#f)"/>"#,
    );
    assert!(process(filter.as_bytes()).is_err());
    let big = wrap(&" ".repeat(MAX_SVG_BYTES));
    assert!(process(big.as_bytes()).is_err());
    assert!(process(b"<svg").is_err());
}

#[test]
fn stored_images_are_named_by_their_hash_and_checked_on_load() {
    let dir = temp_dir("images-store");
    let png = process(&encoded(16, 16, ImageFormat::Png)).unwrap();
    let id = store(&dir, &png).unwrap();
    assert!(valid_id(&id));
    assert_eq!(store(&dir, &png).unwrap(), id);
    assert_eq!(&*load(&dir, &id).unwrap(), png.as_slice());
    assert_eq!(std::fs::read_dir(images_dir(&dir)).unwrap().count(), 1);
    std::fs::write(images_dir(&dir).join(format!("{id}.png")), b"tampered").unwrap();
    assert!(load(&dir, &id).is_none());
    assert!(load(&dir, &"0".repeat(64)).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn garbage_collection_removes_only_old_unreferenced_images() {
    let dir = temp_dir("images-gc");
    let used = store(&dir, b"used").unwrap();
    let unused = store(&dir, b"unused").unwrap();
    let other = images_dir(&dir).join("notes.txt");
    std::fs::write(&other, "keep").unwrap();
    let referenced = HashSet::from([used.as_str()]);
    // Too young: it may belong to an unsaved draft.
    assert_eq!(collect_garbage(&dir, &referenced, GC_MIN_AGE), 0);
    assert_eq!(collect_garbage(&dir, &referenced, Duration::ZERO), 1);
    assert!(images_dir(&dir).join(format!("{used}.png")).exists());
    assert!(!images_dir(&dir).join(format!("{unused}.png")).exists());
    assert!(other.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_pack_icon_renders_and_the_license_ships() {
    let icons = pack::icons();
    assert!((100..=150).contains(&icons.len()), "{}", icons.len());
    assert!(pack::license().contains("MIT License"));
    for icon in icons {
        let out = decoded(&pack::render(&icon.name, "#ff0000").unwrap());
        assert_eq!(out.dimensions(), (192, 192), "{}", icon.name);
        assert!(
            out.pixels().any(|p| p.0 == [255, 0, 0, 255]),
            "{}",
            icon.name
        );
    }
    assert!(pack::render("no-such-icon", "#fff").is_err());
    assert!(pack::render(&icons[0].name, "red\" onload=\"x").is_err());
}
