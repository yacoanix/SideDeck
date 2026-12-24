//! Keeps the downloaded installer unchanged between its verification and its elevated launch.
//!
//! The installer must be written where any program of the user can write. So:
//!
//! 1. it goes into a new folder with a random name;
//! 2. the file is created with a permission list that lets nobody open it for writing, not even
//!    its owner: the handle that created it is the only writer that ever exists (this also rules
//!    out a writable memory mapping left open by another program);
//! 3. it is reopened sharing only reads, so it cannot be written, renamed or deleted, and neither
//!    can the folders above it; it must be the very file that was created;
//! 4. the signature is checked on the bytes read through that handle;
//! 5. the handle is held until the elevated installer has loaded itself, which keeps its own
//!    file open the same way while it runs.

use super::failed;
use crate::error::Result;
use crate::sensors::setup::{exit_code, start_program};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_CANCELLED, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_MODE,
    FILE_SHARE_READ, GetFileInformationByHandle,
};
use windows::Win32::System::Threading::WaitForInputIdle;
use windows::core::{PCWSTR, w};

const FOLDER_PREFIX: &str = "sidedeck-update-";
const FILE_NAME: &str = "SideDeck-setup.exe";
/// Passive progress window, update in place (service and firewall rules stay), start the app
/// again as the user. The install folder comes from the registry of the installed copy.
const ARGUMENTS: &str = "/P /UPDATE /R";
/// Read and execute for the owner, read, execute and delete for administrators, everything for
/// SYSTEM. The `OW` entry also takes away the owner's right to change this list.
const FILE_PERMISSIONS: PCWSTR = w!("D:P(A;;FRFX;;;OW)(A;;FA;;;SY)(A;;FRFXSD;;;BA)");
const LOAD_TIMEOUT_MS: u32 = 30 * 1000;
const GRACE_MS: u32 = 15 * 1000;

/// How starting the installer ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Started,
    /// The Windows permission prompt was declined.
    Declined,
}

/// A verified installer, locked against changes while this value lives. Dropping it removes it.
#[derive(Debug)]
pub struct Staged {
    folder: PathBuf,
    lock: Option<File>,
}

impl Staged {
    /// Writes `bytes` to a new folder under `parent` and locks the file, then asks `verify`
    /// about what is really on disk.
    pub fn new(
        parent: &Path,
        bytes: &[u8],
        verify: impl FnOnce(&[u8]) -> Result<()>,
    ) -> Result<Self> {
        if !bytes.starts_with(b"MZ") {
            return Err(failed("the download is not a Windows installer"));
        }
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(failed)?;
        let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let folder = parent.join(format!("{FOLDER_PREFIX}{name}"));
        // Fails if anything with that name exists.
        std::fs::create_dir(&folder)?;
        // From here on, an error drops `staged`, which removes what was written.
        let mut staged = Self { folder, lock: None };
        let path = staged.path();

        let mut writer = create_read_only(&path)?;
        writer.write_all(bytes)?;
        writer.sync_all()?;
        let created = identity(&writer)?;
        drop(writer);

        let mut reader = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(&path)?;
        if identity(&reader)? != created {
            return Err(failed("the installer file was replaced"));
        }
        let mut on_disk = Vec::with_capacity(bytes.len());
        reader.read_to_end(&mut on_disk)?;
        staged.lock = Some(reader);
        verify(&on_disk)?;
        Ok(staged)
    }

    fn path(&self) -> PathBuf {
        self.folder.join(FILE_NAME)
    }

    /// Hands the locked file to `start`. The lock is released only after `start` returns, and a
    /// started installer is left in place (the next start of the app removes it).
    pub fn run(mut self, start: impl FnOnce(&Path) -> Result<Launch>) -> Result<Launch> {
        // Links resolved: what is launched is the file that is locked.
        let full = std::fs::canonicalize(self.path())?;
        let text = full.to_string_lossy();
        let outcome = start(Path::new(text.strip_prefix(r"\\?\").unwrap_or(&text)))?;
        if outcome == Launch::Started {
            self.lock = None;
            self.folder = PathBuf::new();
        }
        Ok(outcome)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.lock = None;
        if !self.folder.as_os_str().is_empty() {
            remove(&self.folder);
        }
    }
}

fn remove(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(FILE_NAME));
    let _ = std::fs::remove_dir(folder);
}

/// Removes the installers of earlier updates. Only our file and an empty folder are deleted.
pub fn remove_leftovers(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_string_lossy()
            .starts_with(FOLDER_PREFIX);
        // `file_type` does not follow links.
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove(&entry.path());
        }
    }
}

/// Creates `path` for writing with [`FILE_PERMISSIONS`], shared with nobody.
fn create_read_only(path: &Path) -> Result<File> {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the SDDL text is static; the descriptor is allocated by the call, used by
    // `CreateFileW` while it is alive and freed once; `name` is NUL-terminated; the returned
    // handle is owned by the `File`.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            FILE_PERMISSIONS,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
        .map_err(std::io::Error::from)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let handle = CreateFileW(
            PCWSTR(name.as_ptr()),
            GENERIC_WRITE.0,
            FILE_SHARE_MODE(0),
            Some(&attributes),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            None,
        );
        LocalFree(Some(HLOCAL(descriptor.0)));
        Ok(File::from_raw_handle(
            handle.map_err(std::io::Error::from)?.0,
        ))
    }
}

/// Volume and file number: no two files that ever existed on a volume share them.
fn identity(file: &File) -> Result<(u32, u32, u32)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `file` keeps the handle open and `info` is writable.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(std::io::Error::from)?;
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

/// Starts the installer elevated (Windows shows its prompt) with fixed arguments.
pub fn launch(installer: &Path) -> Result<Launch> {
    match start_program(w!("runas"), &installer.to_string_lossy(), ARGUMENTS, true) {
        Ok(Some(process)) => wait_until_loaded(&process).map(|()| Launch::Started),
        Ok(None) => Err(failed("the installer did not start")),
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(Launch::Declined),
        Err(e) => Err(failed(e)),
    }
}

/// Returns once the installer has its window, so it has opened its own file. An installer that
/// ends at once with an error is reported, and the app stays open.
fn wait_until_loaded(process: &OwnedHandle) -> Result<()> {
    // SAFETY: `process` keeps the handle open for the call.
    let idle = unsafe { WaitForInputIdle(HANDLE(process.as_raw_handle()), LOAD_TIMEOUT_MS) } == 0;
    // Without the idle signal, give it time to end or to settle.
    match exit_code(process, if idle { 0 } else { GRACE_MS }) {
        Some(code) if code != 0 => Err(failed(format!("the installer ended with code {code}"))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;

    const INSTALLER: &[u8] = b"MZ a pretend installer";

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("sd-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn entries(folder: &Path) -> usize {
        std::fs::read_dir(folder).unwrap().count()
    }

    fn assert_locked(path: &Path) {
        assert_eq!(std::fs::read(path).unwrap(), INSTALLER);
        assert!(OpenOptions::new().write(true).open(path).is_err());
        assert!(OpenOptions::new().append(true).open(path).is_err());
        assert!(std::fs::remove_file(path).is_err());
        assert!(std::fs::rename(path, path.with_extension("old")).is_err());
        let folder = path.parent().unwrap();
        assert!(std::fs::rename(folder, folder.with_extension("moved")).is_err());
    }

    #[test]
    fn the_installer_cannot_change_from_verification_to_launch() {
        let parent = scratch("locked");
        let staged = Staged::new(&parent, INSTALLER, |on_disk| {
            assert_eq!(on_disk, INSTALLER);
            Ok(())
        })
        .unwrap();
        assert_locked(&staged.path());
        let outcome = staged.run(|path| {
            assert!(!path.to_string_lossy().starts_with(r"\\?\"));
            assert_locked(path);
            Ok(Launch::Declined)
        });
        assert_eq!(outcome.unwrap(), Launch::Declined);
        // Declined: nothing is left behind.
        assert_eq!(entries(&parent), 0);
        std::fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn nobody_can_open_the_file_for_writing_even_without_the_lock() {
        let parent = scratch("permissions");
        let path = parent.join(FILE_NAME);
        drop(create_read_only(&path).unwrap());
        assert!(OpenOptions::new().write(true).open(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn a_failed_verification_or_launch_leaves_nothing() {
        let parent = scratch("refused");
        assert!(Staged::new(&parent, INSTALLER, |_| Err(failed("bad signature"))).is_err());
        assert!(Staged::new(&parent, b"<html>", |_| panic!("not an installer")).is_err());
        let staged = Staged::new(&parent, INSTALLER, |_| Ok(())).unwrap();
        assert!(staged.run(|_| Err(failed("cannot start"))).is_err());
        assert_eq!(entries(&parent), 0);
        std::fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn a_started_installer_stays_until_the_next_start() {
        let parent = scratch("leftovers");
        let staged = Staged::new(&parent, INSTALLER, |_| Ok(())).unwrap();
        assert_eq!(
            staged.run(|_| Ok(Launch::Started)).unwrap(),
            Launch::Started
        );
        assert_eq!(entries(&parent), 1);
        std::fs::create_dir(parent.join("unrelated")).unwrap();
        remove_leftovers(&parent);
        assert_eq!(entries(&parent), 1);
        std::fs::remove_dir(parent.join("unrelated")).unwrap();
        std::fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn the_arguments_keep_the_service_and_restart_the_app() {
        assert_eq!(ARGUMENTS, "/P /UPDATE /R");
    }
}
