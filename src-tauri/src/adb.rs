//! Android Debug Bridge integration: detects devices and wires `adb reverse` so the tablet can
//! reach the localhost-only server over USB. Child processes never open a console window and
//! always have a timeout. Nothing from the device is ever executed or interpolated into a
//! command: the only variable arguments are the device serial reported by `adb` itself
//! (validated) and the configured port.
//!
//! With "open the panel on connect" on, a newly connected device that has the app is also woken up
//! and asked to dismiss its lock screen. A PIN, pattern or password is never typed or worked around: Android
//! only shows its own prompt, and SideDeck is there once the user unlocks.

use crate::state::{AdbDevice, AppState, lock};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::mpsc;

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const START_SERVER_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a serial may be missing from `adb devices` before its next appearance counts as a
/// new connection. Covers adb server restarts and short USB re-enumerations.
const RECONNECT_GRACE: Duration = Duration::from_secs(15);
/// Times the "is the app installed" check may fail to run before a connection is given up, and
/// the pause between tries: together they outlast a device that is still booting.
const MAX_APP_CHECKS: u8 = 5;
const APP_CHECK_RETRY: Duration = Duration::from_secs(10);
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

/// Runs adb with a timeout and no console window. `None` when it could not run to the end.
async fn execute(adb: &Path, args: &[&str], timeout: Duration) -> Option<Output> {
    let mut cmd = Command::new(adb);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    tokio::time::timeout(timeout, cmd.output()).await.ok()?.ok()
}

/// Like [`execute`]; returns stdout on exit code 0.
async fn run(adb: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let output = execute(adb, args, timeout).await?;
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

/// The SideDeck app's package.
const APP_PACKAGE: &str = "io.github.yacoanix.sidedeck";

/// The SideDeck app's launcher activity. Auto-open starts the app (which pins the PC's
/// certificate itself) instead of a browser: a browser could not pin it and holds no token.
const APP_ACTIVITY: &str = "io.github.yacoanix.sidedeck/.MainActivity";

/// Asks the device whether the app is installed. All arguments are fixed.
const APP_CHECK: [&str; 3] = ["pm", "path", APP_PACKAGE];

/// Answer of [`APP_CHECK`].
#[derive(Debug, PartialEq, Eq)]
enum AppCheck {
    Installed,
    Missing,
    /// The device gave no answer (timeout, adb error, still booting): worth asking again.
    Unknown,
}

/// `pm path` prints `package:<apk>` for an installed app, and exits with 1 without a word for a
/// missing one. The device's output only decides yes or no.
fn read_app_check(code: Option<i32>, stdout: &str, stderr: &str) -> AppCheck {
    let silent = stdout.trim().is_empty() && stderr.trim().is_empty();
    match code {
        Some(0) if stdout.lines().any(|l| l.starts_with("package:")) => AppCheck::Installed,
        Some(0 | 1) if silent => AppCheck::Missing,
        _ => AppCheck::Unknown,
    }
}

/// The `adb shell` commands that bring SideDeck up, in order. All arguments are fixed.
/// `KEYCODE_WAKEUP` only ever wakes (the power key would toggle), and `wm dismiss-keyguard`
/// removes a swipe lock but only shows the prompt of a secure one.
const OPEN_STEPS: [&[&str]; 3] = [
    &["input", "keyevent", "KEYCODE_WAKEUP"],
    &["wm", "dismiss-keyguard"],
    &["am", "start", "-n", APP_ACTIVITY],
];

/// What has to be true to open the panel on a device.
#[derive(Debug, Clone, Copy)]
struct OpenConditions {
    /// The "open the panel on connect" setting.
    enabled: bool,
    /// `adb reverse` is in place, so the app can reach the PC.
    reversed: bool,
    /// At least one device is paired. Which one an adb serial belongs to is unknown.
    paired: bool,
    /// The Windows session is locked, so the panel would be black.
    locked: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum OpenDecision {
    Open,
    /// Ask again on a later poll.
    Wait,
    /// Nothing to do for this connection.
    Skip,
}

fn decide_open(c: OpenConditions) -> OpenDecision {
    if !c.reversed {
        OpenDecision::Wait
    } else if !c.enabled || !c.paired {
        OpenDecision::Skip
    } else if c.locked {
        OpenDecision::Wait
    } else {
        OpenDecision::Open
    }
}

#[derive(Debug, Default)]
struct Connection {
    /// Nothing more to do: skipped, opened, or being opened right now.
    settled: bool,
    failed_checks: u8,
    retry_at: Option<Instant>,
    missing_since: Option<Instant>,
}

/// Remembers the physical connections so each one is opened at most once. A connection lasts
/// while its serial is listed in any state (`offline` and `unauthorized` included) and for
/// [`RECONNECT_GRACE`] after it disappears.
#[derive(Debug, Default)]
struct Connections(HashMap<String, Connection>);

impl Connections {
    /// Takes a successful `adb devices` listing. A failed one says nothing: do not report it.
    fn observe(&mut self, listed: &[(String, String)], now: Instant) {
        let present: HashSet<&str> = listed.iter().map(|(serial, _)| serial.as_str()).collect();
        self.0.retain(|serial, connection| {
            if present.contains(serial.as_str()) {
                connection.missing_since = None;
                return true;
            }
            let since = *connection.missing_since.get_or_insert(now);
            now.duration_since(since) < RECONNECT_GRACE
        });
        for serial in present {
            self.0.entry(serial.to_owned()).or_default();
        }
    }

    /// Whether to open the panel on `serial` now. Answers `true` once per connection, before
    /// the commands run, so a failed or slow step is not repeated; only [`Self::check_failed`]
    /// makes it answer again.
    fn take_open(&mut self, serial: &str, conditions: OpenConditions, now: Instant) -> bool {
        let Some(connection) = self.0.get_mut(serial) else {
            return false;
        };
        if connection.settled || connection.retry_at.is_some_and(|at| now < at) {
            return false;
        }
        let decision = decide_open(conditions);
        connection.settled = decision != OpenDecision::Wait;
        decision == OpenDecision::Open
    }

    /// The app check of an attempt got no answer and nothing was sent to the device.
    fn check_failed(&mut self, serial: &str, now: Instant) {
        if let Some(connection) = self.0.get_mut(serial) {
            connection.failed_checks = connection.failed_checks.saturating_add(1);
            connection.settled = connection.failed_checks >= MAX_APP_CHECKS;
            connection.retry_at = Some(now + APP_CHECK_RETRY);
        }
    }
}

/// Wakes the device and starts the app, only on a device that has it. A serial whose check got
/// no answer is sent to `unanswered`. The steps are best effort: a failed one does not stop the
/// next.
async fn open_panel(adb: PathBuf, serial: String, unanswered: mpsc::UnboundedSender<String>) {
    let mut args = vec!["-s", serial.as_str(), "shell"];
    args.extend_from_slice(&APP_CHECK);
    let answer = match execute(&adb, &args, COMMAND_TIMEOUT).await {
        Some(out) => read_app_check(
            out.status.code(),
            &String::from_utf8_lossy(&out.stdout),
            &String::from_utf8_lossy(&out.stderr),
        ),
        None => AppCheck::Unknown,
    };
    match answer {
        AppCheck::Installed => {}
        AppCheck::Missing => return,
        AppCheck::Unknown => {
            let _ = unanswered.send(serial);
            return;
        }
    }
    for step in OPEN_STEPS {
        let mut args = vec!["-s", serial.as_str(), "shell"];
        args.extend_from_slice(step);
        let _ = run(&adb, &args, COMMAND_TIMEOUT).await;
    }
}

/// Polls `adb devices` every three seconds and keeps the shared status up to date.
pub async fn run_monitor(state: Arc<AppState>) {
    let port = state.config().port;
    let mapping = format!("tcp:{port}");
    let mut adb: Option<PathBuf> = None;
    let mut server_started = false;
    // Serials with `adb reverse` in place while they stay online.
    let mut reversed_serials: HashSet<String> = HashSet::new();
    let mut connections = Connections::default();
    let (unanswered_tx, mut unanswered) = mpsc::unbounded_channel::<String>();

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
            reversed_serials.retain(|serial| online.contains(serial.as_str()));
            connections.observe(&listed, Instant::now());
            while let Ok(serial) = unanswered.try_recv() {
                connections.check_failed(&serial, Instant::now());
            }

            // Read live so the editor's toggles apply without a restart.
            let config = state.config();
            for (serial, device_state) in &listed {
                let mut reversed = reversed_serials.contains(serial);
                if device_state == "device" {
                    // A failed reverse is retried on the next poll.
                    if !reversed && config.adb_auto_reverse {
                        reversed = run(
                            &path,
                            &["-s", serial, "reverse", &mapping, &mapping],
                            COMMAND_TIMEOUT,
                        )
                        .await
                        .is_some();
                        if reversed {
                            reversed_serials.insert(serial.clone());
                        }
                    }
                    let conditions = OpenConditions {
                        enabled: config.adb_auto_open,
                        reversed,
                        paired: !lock(&state.devices).list().is_empty(),
                        locked: *state.locked.borrow(),
                    };
                    if connections.take_open(serial, conditions, Instant::now()) {
                        // Off the poll loop: a slow device must not delay the others.
                        tokio::spawn(open_panel(
                            path.clone(),
                            serial.clone(),
                            unanswered_tx.clone(),
                        ));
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

    const READY: OpenConditions = OpenConditions {
        enabled: true,
        reversed: true,
        paired: true,
        locked: false,
    };

    fn listing(state: &str) -> Vec<(String, String)> {
        vec![("EXAMPLE0001".to_owned(), state.to_owned())]
    }

    /// Connections after one listing with the device online.
    fn connected(now: Instant) -> Connections {
        let mut connections = Connections::default();
        connections.observe(&listing("device"), now);
        connections
    }

    #[test]
    fn opens_only_when_every_condition_holds() {
        assert_eq!(decide_open(READY), OpenDecision::Open);
        let not_reversed = OpenConditions {
            reversed: false,
            ..READY
        };
        assert_eq!(decide_open(not_reversed), OpenDecision::Wait);
        let locked = OpenConditions {
            locked: true,
            ..READY
        };
        assert_eq!(decide_open(locked), OpenDecision::Wait);
        let disabled = OpenConditions {
            enabled: false,
            ..READY
        };
        assert_eq!(decide_open(disabled), OpenDecision::Skip);
        let unpaired = OpenConditions {
            paired: false,
            locked: true,
            ..READY
        };
        assert_eq!(decide_open(unpaired), OpenDecision::Skip);
    }

    #[test]
    fn opens_once_per_connection_even_if_a_step_fails() {
        let start = Instant::now();
        let mut connections = connected(start);
        assert!(connections.take_open("EXAMPLE0001", READY, Instant::now()));
        // The result of the commands is never fed back, so later polls stay quiet.
        connections.observe(&listing("device"), start + POLL_INTERVAL);
        assert!(!connections.take_open("EXAMPLE0001", READY, Instant::now()));
    }

    #[test]
    fn a_locked_pc_opens_after_the_unlock() {
        let mut connections = connected(Instant::now());
        let locked = OpenConditions {
            locked: true,
            ..READY
        };
        assert!(!connections.take_open("EXAMPLE0001", locked, Instant::now()));
        assert!(!connections.take_open("EXAMPLE0001", locked, Instant::now()));
        assert!(connections.take_open("EXAMPLE0001", READY, Instant::now()));
    }

    #[test]
    fn a_late_reverse_still_opens() {
        let mut connections = connected(Instant::now());
        let failed = OpenConditions {
            reversed: false,
            ..READY
        };
        assert!(!connections.take_open("EXAMPLE0001", failed, Instant::now()));
        assert!(connections.take_open("EXAMPLE0001", READY, Instant::now()));
    }

    #[test]
    fn pairing_or_enabling_later_does_not_wake_a_connected_device() {
        for skipped in [
            OpenConditions {
                paired: false,
                ..READY
            },
            OpenConditions {
                enabled: false,
                ..READY
            },
        ] {
            let mut connections = connected(Instant::now());
            assert!(!connections.take_open("EXAMPLE0001", skipped, Instant::now()));
            assert!(!connections.take_open("EXAMPLE0001", READY, Instant::now()));
        }
    }

    #[test]
    fn flapping_states_and_short_absences_are_the_same_connection() {
        let start = Instant::now();
        let mut connections = connected(start);
        assert!(connections.take_open("EXAMPLE0001", READY, Instant::now()));
        let second = Duration::from_secs(1);
        connections.observe(&listing("offline"), start + 3 * second);
        connections.observe(&listing("unauthorized"), start + 6 * second);
        connections.observe(&[], start + 9 * second);
        connections.observe(&[], start + 9 * second + RECONNECT_GRACE - second);
        connections.observe(&listing("device"), start + 60 * second);
        assert!(!connections.take_open("EXAMPLE0001", READY, Instant::now()));
    }

    #[test]
    fn a_real_reconnection_opens_again() {
        let start = Instant::now();
        let mut connections = connected(start);
        assert!(connections.take_open("EXAMPLE0001", READY, Instant::now()));
        connections.observe(&[], start + POLL_INTERVAL);
        connections.observe(&[], start + POLL_INTERVAL + RECONNECT_GRACE);
        assert!(!connections.take_open("EXAMPLE0001", READY, Instant::now()));
        connections.observe(&listing("device"), start + 2 * RECONNECT_GRACE);
        assert!(connections.take_open("EXAMPLE0001", READY, Instant::now()));
    }

    #[test]
    fn an_authorized_device_opens_after_being_unauthorized() {
        let start = Instant::now();
        let mut connections = Connections::default();
        connections.observe(&listing("unauthorized"), start);
        connections.observe(&listing("device"), start + POLL_INTERVAL);
        assert!(connections.take_open("EXAMPLE0001", READY, Instant::now()));
    }

    #[test]
    fn the_open_steps_wake_without_toggling_and_never_type() {
        let all: Vec<&str> = OPEN_STEPS.concat();
        assert_eq!(
            all.join(" "),
            "input keyevent KEYCODE_WAKEUP wm dismiss-keyguard \
             am start -n io.github.yacoanix.sidedeck/.MainActivity"
        );
    }

    #[test]
    fn only_a_reported_package_counts_as_installed() {
        let apk = "package:/data/app/io.github.yacoanix.sidedeck-1/base.apk\r\n";
        assert_eq!(read_app_check(Some(0), apk, ""), AppCheck::Installed);
        assert_eq!(read_app_check(Some(1), "", ""), AppCheck::Missing);
        assert_eq!(read_app_check(Some(0), "\n", ""), AppCheck::Missing);
        for (code, stdout, stderr) in [
            (None, "", ""),
            (Some(1), "", "adb.exe: device offline"),
            (Some(1), "", "error: closed"),
            (Some(20), "cmd: Can't find service: package", ""),
            (Some(0), "Error: Could not access the Package Manager.", ""),
            (Some(1), apk, ""),
        ] {
            assert_eq!(
                read_app_check(code, stdout, stderr),
                AppCheck::Unknown,
                "{code:?} {stdout} {stderr}"
            );
        }
        assert_eq!(APP_CHECK.join(" "), "pm path io.github.yacoanix.sidedeck");
        assert!(APP_ACTIVITY.starts_with(&format!("{APP_PACKAGE}/")));
    }

    #[test]
    fn an_unanswered_check_is_retried_a_few_times_after_a_pause() {
        let serial = "EXAMPLE0001";
        let mut now = Instant::now();
        let mut connections = connected(now);
        for _ in 1..MAX_APP_CHECKS {
            assert!(connections.take_open(serial, READY, now));
            // Still in flight.
            assert!(!connections.take_open(serial, READY, now));
            connections.check_failed(serial, now);
            assert!(!connections.take_open(serial, READY, now + POLL_INTERVAL));
            now += APP_CHECK_RETRY;
        }
        assert!(connections.take_open(serial, READY, now));
        connections.check_failed(serial, now);
        assert!(!connections.take_open(serial, READY, now + APP_CHECK_RETRY));
    }

    #[test]
    fn a_retry_still_waits_for_the_unlock() {
        let now = Instant::now();
        let mut connections = connected(now);
        assert!(connections.take_open("EXAMPLE0001", READY, now));
        connections.check_failed("EXAMPLE0001", now);
        let locked = OpenConditions {
            locked: true,
            ..READY
        };
        let later = now + APP_CHECK_RETRY;
        assert!(!connections.take_open("EXAMPLE0001", locked, later));
        assert!(connections.take_open("EXAMPLE0001", READY, later));
    }

    #[test]
    fn parses_device_list() {
        let out = "* daemon not running; starting now at tcp:5037\n* daemon started successfully\nList of devices attached\nEXAMPLE0001\tdevice\n192.168.1.5:5555\tunauthorized\nemulator-5554\toffline\n\n";
        assert_eq!(
            parse_devices(out),
            vec![
                ("EXAMPLE0001".to_owned(), "device".to_owned()),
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
        assert!(is_valid_serial("EXAMPLE0001"));
        assert_eq!(parse_devices("evil&calc\tdevice\n").len(), 0);
    }
}
