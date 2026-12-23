//! "Is this under Program Files?", for everything that runs elevated.

use std::path::{Path, PathBuf};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

/// Asked to the shell, not to an environment variable a parent process could set.
pub fn program_files() -> Option<PathBuf> {
    // SAFETY: the returned string is NUL-terminated and freed with CoTaskMemFree.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(PathBuf::from)
    }
}

/// Compares whole components, ignoring case. Both paths must already be canonical (or at least
/// free of `..`).
pub fn is_inside(path: &Path, folder: &Path) -> bool {
    let lower = |p: &Path| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    };
    let (path, folder) = (lower(path), lower(folder));
    path.len() > folder.len() && path.starts_with(&folder)
}

/// The canonical form of `path` (links and junctions resolved) if it is inside Program Files.
pub fn under_program_files(path: &Path) -> Option<PathBuf> {
    let path = std::fs::canonicalize(path).ok()?;
    let folder = std::fs::canonicalize(program_files()?).ok()?;
    is_inside(&path, &folder).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paths_inside_the_folder_count() {
        let folder = Path::new(r"C:\Program Files");
        let inside = |p: &str| is_inside(Path::new(p), folder);
        assert!(inside(r"C:\Program Files\SideDeck\sidedeck-sensors.exe"));
        assert!(inside(r"c:\PROGRAM FILES\x.exe"));
        assert!(!inside(r"C:\Program Files"));
        assert!(!inside(r"C:\Program Files (x86)\x.exe"));
        assert!(!inside(r"C:\Program FilesEvil\x.exe"));
        assert!(!inside(r"D:\Program Files\x.exe"));
        assert!(!inside(r"C:\Users\a\AppData\Local\SideDeck\x.exe"));
    }

    #[test]
    fn a_build_output_is_refused() {
        assert_eq!(under_program_files(&std::env::current_exe().unwrap()), None);
    }
}
