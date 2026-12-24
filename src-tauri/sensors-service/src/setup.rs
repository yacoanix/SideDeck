//! What the installer does with the service and with PawnIO: the decisions and the order of the
//! steps, with the service control manager behind [`Scm`] so that they can be tested.

use sidedeck_sensors_ipc::is_inside;
use sidedeck_sensors_ipc::pawnio_setup::Installed;
use std::path::{Component, Path, PathBuf};

pub const EXE_NAME: &str = "sidedeck-sensors.exe";
const BACKUP_NAME: &str = "sidedeck-sensors.old";
/// Folder under Program Files of installs made by hand, before the installer did it.
pub const LEGACY_FOLDER: &str = "SideDeck Sensors";
/// The only files ever removed from that folder.
const LEGACY_FILES: [&str; 3] = [EXE_NAME, BACKUP_NAME, "sidedeck-sensors-probe.exe"];
pub const DISPLAY_NAME: &str = "SideDeck sensors";

/// The registered service, as the service control manager describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceConfig {
    pub command: String,
    pub display_name: String,
    pub account: String,
    /// A service with a process of its own.
    pub own_process: bool,
    pub running: bool,
}

#[derive(Debug, PartialEq)]
pub enum Existing {
    Absent,
    /// Registered by SideDeck (by hand or by an installer); holds its exe.
    Ours(PathBuf),
    /// Something else under our name: never touched.
    Foreign,
}

/// The exe of a command line of the exact form this program registers: `"<exe>" service`.
fn service_exe(command: &str) -> Option<PathBuf> {
    let path = command.strip_prefix('"')?.strip_suffix("\" service")?;
    (!path.contains('"')).then(|| PathBuf::from(path))
}

/// Ours only if it is what we would have registered: LocalSystem, its own process, and
/// `sidedeck-sensors.exe` under Program Files.
pub fn classify(config: Option<&ServiceConfig>, program_files: &Path) -> Existing {
    let Some(config) = config else {
        return Existing::Absent;
    };
    let exe = service_exe(&config.command).filter(|exe| {
        exe.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(EXE_NAME))
            && !exe.components().any(|c| c == Component::ParentDir)
            && is_inside(exe, program_files)
    });
    match exe {
        Some(exe) if config.own_process && config.account.eq_ignore_ascii_case("LocalSystem") => {
            Existing::Ours(exe)
        }
        _ => Existing::Foreign,
    }
}

/// The service control manager, for this one service.
pub trait Scm {
    fn query(&mut self) -> Result<Option<ServiceConfig>, String>;
    /// Returns once the service's process has ended.
    fn stop(&mut self) -> Result<(), String>;
    /// Creates the service, or reconfigures it, with its hardening.
    fn register(&mut self, command: &str, display_name: &str) -> Result<(), String>;
    /// Returns once the service reports that it runs.
    fn start(&mut self) -> Result<(), String>;
    fn delete(&mut self) -> Result<(), String>;
}

#[derive(Debug, PartialEq)]
pub enum Failure {
    /// The service under our name is not ours; nothing was changed.
    Foreign,
    Failed(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Foreign => write!(
                f,
                "a service with SideDeck's name that SideDeck did not create exists; it was left alone"
            ),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

pub fn command_line(exe: &Path) -> String {
    // Quoted: an unquoted service path is a way to run something else.
    format!("\"{}\" service", exe.display())
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// The file swap that can be undone.
struct Swap {
    target: PathBuf,
    backup: PathBuf,
    had_target: bool,
    swapped: bool,
}

impl Swap {
    fn apply(&mut self, staged: &Path) -> Result<(), String> {
        if same_path(staged, &self.target) {
            return Ok(());
        }
        if self.had_target {
            let _ = std::fs::remove_file(&self.backup);
            std::fs::rename(&self.target, &self.backup)
                .map_err(|e| format!("cannot set the old service aside: {e}"))?;
        }
        self.swapped = true;
        std::fs::copy(staged, &self.target).map_err(|e| format!("cannot copy the service: {e}"))?;
        Ok(())
    }

    fn undo(&self) -> Result<(), String> {
        if !self.swapped {
            return Ok(());
        }
        let _ = std::fs::remove_file(&self.target);
        if self.had_target {
            std::fs::rename(&self.backup, &self.target)
                .map_err(|e| format!("cannot put the old service back: {e}"))?;
        }
        Ok(())
    }
}

/// Fresh install, repair, upgrade and takeover of a hand-made install alike: stop, put `staged`
/// at `folder`, point the service there and start it. On failure the previous state is restored.
pub fn install_service(
    scm: &mut impl Scm,
    staged: &Path,
    folder: &Path,
    program_files: &Path,
) -> Result<(), Failure> {
    let previous = scm.query()?;
    if classify(previous.as_ref(), program_files) == Existing::Foreign {
        return Err(Failure::Foreign);
    }
    let was_running = previous.as_ref().is_some_and(|p| p.running);
    if was_running {
        // Nothing has been changed yet if this fails.
        scm.stop()?;
    }
    let target = folder.join(EXE_NAME);
    let mut swap = Swap {
        had_target: target.exists(),
        backup: folder.join(BACKUP_NAME),
        target,
        swapped: false,
    };
    let result = swap
        .apply(staged)
        .and_then(|()| scm.register(&command_line(&swap.target), DISPLAY_NAME))
        .and_then(|()| scm.start());
    if let Err(error) = result {
        let _ = scm.stop();
        let mut problems = Vec::new();
        problems.extend(swap.undo().err());
        match &previous {
            Some(p) => {
                problems.extend(scm.register(&p.command, &p.display_name).err());
                if was_running {
                    problems.extend(scm.start().err());
                }
            }
            None => problems.extend(scm.delete().err()),
        }
        return Err(Failure::Failed(if problems.is_empty() {
            format!("{error}; the previous state was restored")
        } else {
            format!(
                "{error}; restoring the previous state also failed: {}",
                problems.join("; ")
            )
        }));
    }
    let _ = std::fs::remove_file(&swap.backup);
    remove_legacy(folder, program_files);
    Ok(())
}

/// Removes what a hand-made install left, by name; the folder only if that empties it.
fn remove_legacy(folder: &Path, program_files: &Path) {
    let legacy = program_files.join(LEGACY_FOLDER);
    if same_path(&legacy, folder) {
        return;
    }
    for name in LEGACY_FILES {
        let _ = std::fs::remove_file(legacy.join(name));
    }
    let _ = std::fs::remove_dir(&legacy);
}

/// Stops and deletes the service. PawnIO stays.
pub fn remove_service(scm: &mut impl Scm, program_files: &Path) -> Result<(), Failure> {
    let config = scm.query()?;
    match classify(config.as_ref(), program_files) {
        Existing::Absent => Ok(()),
        Existing::Foreign => Err(Failure::Foreign),
        Existing::Ours(_) => {
            if config.is_some_and(|c| c.running) {
                scm.stop()?;
            }
            Ok(scm.delete()?)
        }
    }
}

/// Whether the installer runs the bundled PawnIO setup.
#[derive(Debug, PartialEq)]
pub enum PawnIoPlan {
    /// The service would never open the driver.
    UnsupportedCpu,
    AlreadyInstalled,
    NotBundled,
    Run,
}

pub fn pawnio_plan(cpu_supported: bool, installed: Installed, bundled: bool) -> PawnIoPlan {
    if !cpu_supported {
        PawnIoPlan::UnsupportedCpu
    } else if installed == Installed::Current {
        PawnIoPlan::AlreadyInstalled
    } else if !bundled {
        PawnIoPlan::NotBundled
    } else {
        PawnIoPlan::Run
    }
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
