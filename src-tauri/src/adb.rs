//! Android Debug Bridge integration: detects devices and wires `adb reverse` so the tablet can
//! reach the localhost-only server over USB. Child processes never open a console window and
//! always have a timeout. Nothing from the device is ever executed or interpolated into a
//! command: the only variable arguments are the device serial reported by `adb` itself
//! (validated) and the configured port.

use crate::state::{AdbDevice, AppState, lock};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const START_SERVER_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Parses the output of `adb devices` into `(serial, state)` pairs.
pub fn parse_devices(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("List of devices") && !l.starts_with('*'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next()?;
            let state = parts.next()?;
            is_valid_serial(serial).then(|| (serial.to_owned(), state.to_owned()))
        })
        .collect()
}

/// Serials are passed as an argument after `-s`; accept only the characters adb itself emits.
fn is_valid_serial(serial: &str) -> bool {
    !serial.is_empty()
        && serial.len() <= 64
        && serial
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// Locates `adb.exe`: `PATH` first, then the usual SDK locations.
pub fn find_adb() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|d| d.join("adb.exe")));
    }
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(root) = std::env::var_os(var) {
            candidates.push(Path::new(&root).join("platform-tools").join("adb.exe"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(Path::new(&local).join(r"Android\Sdk\platform-tools\adb.exe"));
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(root) = std::env::var_os(var) {
            candidates.push(Path::new(&root).join(r"platform-tools\adb.exe"));
            candidates.push(Path::new(&root).join(r"Android\android-sdk\platform-tools\adb.exe"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Runs adb with a timeout and no console window. Returns stdout on exit code 0.
async fn run(adb: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let mut cmd = Command::new(adb);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let output = tokio::time::timeout(timeout, cmd.output())
        .await
        .ok()?
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Starts the adb server with all stdio detached, so its background daemon cannot keep a pipe
/// of ours open.
async fn start_server(adb: &Path) {
    let mut cmd = Command::new(adb);
    cmd.arg("start-server")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    if let Ok(mut child) = cmd.spawn() {
        let _ = tokio::time::timeout(START_SERVER_TIMEOUT, child.wait()).await;
    }
}

fn panel_url(port: u16) -> String {
    format!("http://localhost:{port}/")
}

/// Polls `adb devices` every three seconds and keeps the shared status up to date.
pub async fn run_monitor(state: Arc<AppState>) {
    let port = state.config().port;
    let mapping = format!("tcp:{port}");
    let mut adb: Option<PathBuf> = None;
    let mut server_started = false;
    // Serials for which reverse (and optionally open) was already handled while connected.
    let mut handled: HashSet<String> = HashSet::new();

    loop {
        if adb.is_none() {
            adb = find_adb();
        }
        let Some(path) = adb.clone() else {
            lock(&state.runtime).adb_available = false;
            tokio::time::sleep(POLL_INTERVAL).await;
            continue;
        };
        if !server_started {
            start_server(&path).await;
            server_started = true;
        }

        let listed = run(&path, &["devices"], COMMAND_TIMEOUT)
            .await
            .map(|out| parse_devices(&out));

        let mut devices = Vec::new();
        if let Some(listed) = listed {
            let online: HashSet<&str> = listed
                .iter()
                .filter(|(_, s)| s == "device")
                .map(|(serial, _)| serial.as_str())
                .collect();
            handled.retain(|serial| online.contains(serial.as_str()));

            // Read live so the editor's toggles apply without a restart.
            let config = state.config();
            for (serial, device_state) in &listed {
                let mut reversed = handled.contains(serial);
                if device_state == "device" && !handled.contains(serial) {
                    if config.adb_auto_reverse {
                        reversed = run(
                            &path,
                            &["-s", serial, "reverse", &mapping, &mapping],
                            COMMAND_TIMEOUT,
                        )
                        .await
                        .is_some();
                        if reversed && config.adb_auto_open {
                            let url = panel_url(port);
                            let _ = run(
                                &path,
                                &[
                                    "-s",
                                    serial,
                                    "shell",
                                    "am",
                                    "start",
                                    "-a",
                                    "android.intent.action.VIEW",
                                    "-d",
                                    &url,
                                ],
                                COMMAND_TIMEOUT,
                            )
                            .await;
                        }
                    }
                    // Retry on the next poll only when reverse failed.
                    if reversed || !config.adb_auto_reverse {
                        handled.insert(serial.clone());
                    }
                }
                devices.push(AdbDevice {
                    serial: serial.clone(),
                    state: device_state.clone(),
                    reversed,
                });
            }
        }

        {
            let mut rt = lock(&state.runtime);
            rt.adb_available = true;
            rt.adb_devices = devices;
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_device_list() {
        let out = "* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\nR9PT510KW8R\tdevice\n192.168.1.5:5555\tunauthorized\nemulator-5554\toffline\n\n";
        assert_eq!(
            parse_devices(out),
            vec![
                ("R9PT510KW8R".to_owned(), "device".to_owned()),
                ("192.168.1.5:5555".to_owned(), "unauthorized".to_owned()),
                ("emulator-5554".to_owned(), "offline".to_owned()),
            ]
        );
    }

    #[test]
    fn empty_and_garbage_output() {
        assert!(parse_devices("List of devices attached\n\n").is_empty());
        assert!(parse_devices("").is_empty());
    }

    #[test]
    fn rejects_suspicious_serials() {
        assert!(!is_valid_serial("a b"));
        assert!(!is_valid_serial("x;rm"));
        assert!(!is_valid_serial(""));
        assert!(is_valid_serial("R9PT510KW8R"));
        assert_eq!(parse_devices("evil&calc\tdevice\n").len(), 0);
    }
}
