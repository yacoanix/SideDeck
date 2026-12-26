//! What the installer and the app know about the bundled PawnIO setup: the pinned release, the
//! installed version, and whether a file is the pinned one.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::w;

const PIN: &str = include_str!("../pawnio.pin");

/// Where the bundled setup lives, relative to the folder of the app and the service.
pub const BUNDLED_SETUP: &str = r"pawnio\PawnIO_setup.exe";
/// The only arguments the setup is ever run with.
pub const SETUP_ARGS: [&str; 2] = ["-install", "-silent"];
/// Where to get PawnIO when there is no bundled copy.
pub const WEBSITE: &str = "https://pawnio.eu";
/// Exit code of the setup when Windows must be restarted to finish.
pub const EXIT_REBOOT_REQUIRED: u32 = 3010;

fn pin(key: &str) -> &'static str {
    PIN.lines()
        .filter_map(|line| line.split_once('='))
        .find(|(name, _)| *name == key)
        .map_or("", |(_, value)| value.trim())
}

/// Version of the bundled setup.
pub fn bundled_version() -> &'static str {
    pin("version")
}

/// The bundled setup next to `folder`.
pub fn bundled_setup(folder: &Path) -> PathBuf {
    folder.join(BUNDLED_SETUP)
}

/// The installed PawnIO, as compared with the bundled one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    Missing,
    Outdated,
    /// Same version or newer.
    Current,
}

/// Up to four dotted numbers, missing ones being zero.
fn parse_version(text: &str) -> Option<[u32; 4]> {
    let mut version = [0; 4];
    let mut parts = text.trim().split('.');
    for (slot, part) in version.iter_mut().zip(&mut parts) {
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(version)
}

/// `installed` is `None` without an uninstall entry. A version that cannot be read is left alone.
pub fn compare(installed: Option<&str>, bundled: &str) -> Installed {
    let Some(installed) = installed else {
        return Installed::Missing;
    };
    match (parse_version(installed), parse_version(bundled)) {
        (Some(have), Some(want)) if have < want => Installed::Outdated,
        _ => Installed::Current,
    }
}

/// `DisplayVersion` of PawnIO's uninstall entry, `None` when it is not installed. Only HKLM: a
/// user cannot write it.
fn installed_version() -> Option<String> {
    let mut buffer = [0u16; 64];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `buffer` holds `size` bytes; the strings are NUL-terminated literals.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO"),
            w!("DisplayVersion"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then(|| {
        String::from_utf16_lossy(&buffer)
            .trim_end_matches('\0')
            .to_owned()
    })
}

/// The state of PawnIO on this machine.
pub fn installed() -> Installed {
    compare(installed_version().as_deref(), bundled_version())
}

fn hex_digest(mut reader: impl Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match reader.read(&mut buffer)? {
            0 => break,
            read => hasher.update(&buffer[..read]),
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// True if the content is exactly the pinned setup.
pub fn is_pinned_setup(reader: impl Read) -> bool {
    hex_digest(reader).is_ok_and(|digest| digest == pin("sha256"))
}

/// How a run of the setup ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupResult {
    Installed,
    RebootRequired,
    Failed(u32),
}

pub fn setup_result(exit_code: u32) -> SetupResult {
    match exit_code {
        0 => SetupResult::Installed,
        EXIT_REBOOT_REQUIRED => SetupResult::RebootRequired,
        code => SetupResult::Failed(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_is_complete() {
        assert!(parse_version(bundled_version()).is_some());
        assert_eq!(pin("sha256").len(), 64);
        assert!(
            pin("url").starts_with("https://github.com/namazso/PawnIO.Setup/releases/download/")
        );
        assert!(pin("url").contains(bundled_version()));
    }

    #[test]
    fn versions_are_compared_by_number() {
        for (have, expected) in [
            (None, Installed::Missing),
            (Some("2.2.0.0"), Installed::Current),
            (Some("2.2.0"), Installed::Current),
            (Some("2.10.0"), Installed::Current),
            (Some("3.0"), Installed::Current),
            (Some("2.1.9.9"), Installed::Outdated),
            (Some("1"), Installed::Outdated),
            (Some("beta"), Installed::Current),
            (Some(""), Installed::Current),
        ] {
            assert_eq!(compare(have, "2.2.0"), expected, "{have:?}");
        }
    }

    #[test]
    fn exit_codes() {
        assert_eq!(setup_result(0), SetupResult::Installed);
        assert_eq!(setup_result(3010), SetupResult::RebootRequired);
        assert_eq!(setup_result(1), SetupResult::Failed(1));
    }

    #[test]
    fn only_the_pinned_content_passes() {
        assert!(!is_pinned_setup(&b"MZ not the setup"[..]));
        // SHA-256 of nothing, to check the digest itself.
        assert_eq!(
            hex_digest(&b""[..]).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
