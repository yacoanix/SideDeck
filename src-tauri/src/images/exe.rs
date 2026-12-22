//! The icon of a program, asked to the Windows shell. All `unsafe` of the image code lives here.

#![allow(unsafe_code)]

use super::{MAX_SIDE, downscale, encode_png, unpremultiply};
use crate::error::{AppError, Result};
use image::RgbaImage;
use std::path::{Component, Path, Prefix};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::core::PCWSTR;

/// Only a full local path to an existing `.exe` is accepted: network paths would make Windows
/// contact another machine just to draw an icon.
fn checked(path: &str) -> Option<&Path> {
    let path = Path::new(path);
    let local = matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_))
    );
    let is_exe = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    (local && path.is_absolute() && is_exe && path.is_file()).then_some(path)
}

/// The icon of the program at `path` as a PNG. Blocking.
pub fn icon_png(path: &str) -> Result<Vec<u8>> {
    let failed = || AppError::Input("image: could not read the program icon".into());
    let path = checked(path)
        .ok_or_else(|| AppError::Input("image: pick a local .exe file with a full path".into()))?;
    let wide: Vec<u16> = path
        .to_string_lossy()
        .replace('/', "\\")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: COM is initialized for this thread and balanced; every interface is released
    // before `CoUninitialize` (the inner function owns them).
    let picture = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let picture = shell_icon(PCWSTR(wide.as_ptr()));
        if com.is_ok() {
            CoUninitialize();
        }
        picture
    };
    encode_png(downscale(picture.ok_or_else(failed)?))
}

/// SAFETY: `path` must be a nul-terminated wide string and COM must be initialized.
unsafe fn shell_icon(path: PCWSTR) -> Option<RgbaImage> {
    // SAFETY: see above; the bitmap returned by the shell is owned here and deleted.
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(path, None).ok()?;
        let side = MAX_SIDE as i32;
        let bitmap = factory
            .GetImage(
                SIZE { cx: side, cy: side },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let picture = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        picture
    }
}

/// SAFETY: `bitmap` must be a valid bitmap not selected into a device context.
unsafe fn bitmap_pixels(bitmap: HBITMAP) -> Option<RgbaImage> {
    // SAFETY: the structures are sized as declared and `pixels` holds width*height*4 bytes, what
    // a 32-bit top-down request writes; the device context is released.
    unsafe {
        let mut info = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        if GetObjectW(bitmap.into(), size, Some((&raw mut info).cast())) != size {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight);
        if !(1..=1024).contains(&width) || !(1..=1024).contains(&height) {
            return None;
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let screen = GetDC(None);
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        if lines != height {
            return None;
        }
        // BGRA to RGBA; the shell premultiplies by alpha.
        let (quads, _) = pixels.as_chunks_mut::<4>();
        let has_alpha = quads.iter().any(|p| p[3] != 0);
        for p in quads {
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        let mut picture = RgbaImage::from_raw(width as u32, height as u32, pixels)?;
        if has_alpha {
            unpremultiply(&mut picture);
        }
        Some(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_full_local_exe_paths_are_accepted() {
        for bad in [
            "notepad.exe",
            r"..\x.exe",
            r"\\server\share\x.exe",
            r"\\?\UNC\server\share\x.exe",
            "//server/share/x.exe",
            "https://example.com/x.exe",
            r"C:\Windows\win.ini",
            r"C:\does\not\exist.exe",
        ] {
            assert!(checked(bad).is_none(), "{bad}");
            assert!(icon_png(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn extracts_the_icon_of_a_system_program() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        let png = icon_png(&format!(r"{root}\explorer.exe")).unwrap();
        let picture = image::load_from_memory(&png).unwrap().into_rgba8();
        assert!(picture.width() <= MAX_SIDE && picture.height() <= MAX_SIDE);
        assert!(picture.pixels().any(|p| p[3] == 255), "empty icon");
    }
}
