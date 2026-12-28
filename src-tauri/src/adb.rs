//! Android Debug Bridge integration: detects devices and wires `adb reverse` so the tablet can
//! reach the localhost-only server over USB. Child processes never open a console window and
//! always have a timeout. Nothing from the device is ever executed or interpolated into a
//! command: the only variable arguments are the device serial reported by `adb` itself
//! (validated) and the configured port.
//!
//! With "open the panel on connect" on, a newly connected device that has the app is also woken up
//! and asked to dismiss its lock screen. A PIN, pattern or password is never typed or worked around: Android
//! only shows its own prompt, and SideDeck is there once the user unlocks.
//!
//! The same is done after the PC is unlocked, for the devices that had the app as their top app
//! when it locked, whether their screen was on or already off: by then Android is usually asleep
//! behind its lock screen. A device with another app on top is left alone.

use crate::state::{AdbDevice, AppState, lock};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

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

/// Read only queries behind [`Screen`]. All arguments are fixed.
const POWER_QUERY: [&str; 2] = ["dumpsys", "power"];
const WINDOW_QUERY: [&str; 2] = ["dumpsys", "window"];

/// What a device says about its screen. `None` means it did not say.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Screen {
    /// Awake, as opposed to asleep, dozing or showing its screen saver.
    awake: Option<bool>,
    /// Android's lock screen is up.
    lock_screen: Option<bool>,
    /// The SideDeck app has the focus.
    in_front: Option<bool>,
    /// The SideDeck app is the top app, also underneath the lock screen or with the screen off.
    on_top: Option<bool>,
}

impl Screen {
    /// Whether the device is a panel to bring back. Asked as the PC locks. The top app decides
    /// when the device names it, so one that was already asleep counts too. Otherwise only a
    /// clear "no" about the screen counts as one, so a device that does not answer is still
    /// brought back.
    fn shows_the_panel(self) -> bool {
        self.on_top.unwrap_or(
            self.awake != Some(false)
                && self.lock_screen != Some(true)
                && self.in_front != Some(false),
        )
    }

    /// Whether to stay out of the way after the unlock: the device is awake with no lock screen,
    /// so the panel comes back by itself, or another app is on top and must not be covered.
    fn is_in_use(self) -> bool {
        self.on_top == Some(false) || (self.awake == Some(true) && self.lock_screen == Some(false))
    }
}

/// Reads the output of [`POWER_QUERY`] and [`WINDOW_QUERY`]. The device's output only decides
/// yes or no.
fn read_screen(power: &str, window: &str) -> Screen {
    let awake = power
        .lines()
        .find_map(|l| l.trim().strip_prefix("mWakefulness="))
        .map(|value| value == "Awake");
    let lock_screen = window
        .lines()
        .map(str::trim)
        .skip_while(|l| *l != "KeyguardServiceDelegate")
        .find_map(|l| l.strip_prefix("showing="))
        .and_then(|value| value.parse().ok());
    Screen {
        awake,
        lock_screen,
        in_front: names_the_app(window, "mCurrentFocus=", "Window{"),
        // The focused app stays while the keyguard holds the focused window.
        on_top: names_the_app(window, "mFocusedApp=", "ActivityRecord{"),
    }
}

/// Whether a `key` line naming a `record` names the SideDeck app. There is one line per display;
/// `None` when no line names anything (`null`, absent or an unknown format).
fn names_the_app(dump: &str, key: &str, record: &str) -> Option<bool> {
    let mut named = dump
        .lines()
        .filter_map(|l| l.trim().strip_prefix(key))
        .filter(|value| value.contains(record))
        .peekable();
    named.peek()?;
    Some(named.any(|value| {
        value.split_whitespace().any(|part| {
            part.strip_prefix(APP_PACKAGE)
                .is_some_and(|rest| rest.starts_with('/'))
        })
    }))
}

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

/// Why the panel is being opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opening {
    /// The device was just connected.
    Connected,
    /// It was showing the panel when the PC locked, and the PC is unlocked again.
    Unlocked,
}

/// What a task running commands on a device has to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Report {
    /// The device was showing the panel when the PC locked.
    ShowedThePanel,
    /// The opening ended, whether it sent anything or not.
    Finished,
    /// The app check got no answer and nothing was sent to the device.
    Unanswered(Opening),
    /// The PC was locked again before anything was sent.
    LockedAgain(Opening),
}

type Reports = mpsc::UnboundedSender<(String, Report)>;

#[derive(Debug, Default)]
struct Connection {
    /// Nothing is pending: skipped, opened, or being opened right now.
    settled: bool,
    /// Commands to open the panel are running; no second opening starts meanwhile.
    opening: bool,
    /// The pending opening is the one that follows an unlock.
    after_unlock: bool,
    failed_checks: u8,
    retry_at: Option<Instant>,
    missing_since: Option<Instant>,
}

impl Connection {
    fn reopen_after_unlock(&mut self) {
        self.settled = false;
        self.after_unlock = true;
        self.failed_checks = 0;
        self.retry_at = None;
    }
}

/// Remembers the physical connections: each one is opened once, and again after an unlock if it
/// was showing the panel when the PC locked. A connection lasts while its serial is listed in
/// any state (`offline` and `unauthorized` included) and for [`RECONNECT_GRACE`] after it
/// disappears.
#[derive(Debug, Default)]
struct Connections {
    devices: HashMap<String, Connection>,
    /// The PC was locked the last time [`Self::follow_lock`] looked.
    locked: bool,
}

impl Connections {
    /// Takes a successful `adb devices` listing. A failed one says nothing: do not report it.
    fn observe(&mut self, listed: &[(String, String)], now: Instant) {
        let present: HashSet<&str> = listed.iter().map(|(serial, _)| serial.as_str()).collect();
        self.devices.retain(|serial, connection| {
            if present.contains(serial.as_str()) {
                connection.missing_since = None;
                return true;
            }
            let since = *connection.missing_since.get_or_insert(now);
            now.duration_since(since) < RECONNECT_GRACE
        });
        for serial in present {
            self.devices.entry(serial.to_owned()).or_default();
        }
    }

    /// Follows the PC lock. When a lock begins, returns the serials to ask whether they are
    /// showing the panel, which has to happen before they fall asleep. One with an opening still
    /// pending is not asked, and one being opened right now counts as showing it.
    fn follow_lock(&mut self, locked: bool) -> Vec<String> {
        let began = locked && !self.locked;
        self.locked = locked;
        let mut ask = Vec::new();
        if began {
            for (serial, connection) in &mut self.devices {
                if connection.opening {
                    connection.reopen_after_unlock();
                } else if connection.settled {
                    ask.push(serial.clone());
                }
            }
        }
        ask
    }

    /// Whether to open the panel on `serial` now. Answers once per pending opening, before the
    /// commands run, so a failed or slow step is not repeated.
    fn take_open(
        &mut self,
        serial: &str,
        conditions: OpenConditions,
        now: Instant,
    ) -> Option<Opening> {
        let connection = self.devices.get_mut(serial)?;
        if connection.settled
            || connection.opening
            || connection.retry_at.is_some_and(|at| now < at)
        {
            return None;
        }
        let decision = decide_open(conditions);
        connection.settled = decision != OpenDecision::Wait;
        connection.opening = decision == OpenDecision::Open;
        connection.opening.then_some(if connection.after_unlock {
            Opening::Unlocked
        } else {
            Opening::Connected
        })
    }

    fn report(&mut self, serial: &str, report: Report, now: Instant) {
        let Some(connection) = self.devices.get_mut(serial) else {
            return;
        };
        match report {
            Report::ShowedThePanel => connection.reopen_after_unlock(),
            Report::Finished => connection.opening = false,
            Report::Unanswered(opening) => {
                connection.opening = false;
                connection.after_unlock = opening == Opening::Unlocked;
                connection.failed_checks = connection.failed_checks.saturating_add(1);
                connection.settled = connection.failed_checks >= MAX_APP_CHECKS;
                connection.retry_at = Some(now + APP_CHECK_RETRY);
            }
            Report::LockedAgain(opening) => {
                connection.opening = false;
                connection.after_unlock = opening == Opening::Unlocked;
                connection.settled = false;
            }
        }
    }
}

/// Runs a fixed `adb shell` command; empty when it failed.
async fn shell(adb: &Path, serial: &str, command: &[&str]) -> String {
    let mut args = vec!["-s", serial, "shell"];
    args.extend_from_slice(command);
    run(adb, &args, COMMAND_TIMEOUT).await.unwrap_or_default()
}

async fn query_screen(adb: &Path, serial: &str) -> Screen {
    let (power, window) = tokio::join!(
        shell(adb, serial, &POWER_QUERY),
        shell(adb, serial, &WINDOW_QUERY)
    );
    read_screen(&power, &window)
}

/// Asks, as the PC locks, whether the device is showing the panel.
async fn check_in_use(adb: PathBuf, serial: String, reports: Reports) {
    if query_screen(&adb, &serial).await.shows_the_panel() {
        let _ = reports.send((serial, Report::ShowedThePanel));
    }
}

/// Wakes the device and starts the app, only on a device that has it, and reports how it went.
async fn open_panel(
    adb: PathBuf,
    serial: String,
    opening: Opening,
    locked: watch::Receiver<bool>,
    reports: Reports,
) {
    let report = try_open(&adb, &serial, opening, &locked).await;
    let _ = reports.send((serial, report));
}

/// The steps are best effort: a failed one does not stop the next.
async fn try_open(
    adb: &Path,
    serial: &str,
    opening: Opening,
    locked: &watch::Receiver<bool>,
) -> Report {
    if opening == Opening::Unlocked && query_screen(adb, serial).await.is_in_use() {
        return Report::Finished;
    }
    let mut args = vec!["-s", serial, "shell"];
    args.extend_from_slice(&APP_CHECK);
    let answer = match execute(adb, &args, COMMAND_TIMEOUT).await {
        Some(out) => read_app_check(
            out.status.code(),
            &String::from_utf8_lossy(&out.stdout),
            &String::from_utf8_lossy(&out.stderr),
        ),
        None => AppCheck::Unknown,
    };
    match answer {
        AppCheck::Installed => {}
        AppCheck::Missing => return Report::Finished,
        AppCheck::Unknown => return Report::Unanswered(opening),
    }
    if !send_steps(locked, |step| shell(adb, serial, step)).await {
        return Report::LockedAgain(opening);
    }
    Report::Finished
}

/// Sends [`OPEN_STEPS`] in order, looking at the lock before each one so a PC locked meanwhile
/// does not get its device woken. Returns `false` if it stopped for that.
async fn send_steps<F: Future>(
    locked: &watch::Receiver<bool>,
    mut send: impl FnMut(&'static [&'static str]) -> F,
) -> bool {
    for step in OPEN_STEPS {
        if *locked.borrow() {
            return false;
        }
        send(step).await;
    }
    true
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
    let (reports_tx, mut reports) = mpsc::unbounded_channel::<(String, Report)>();
    // Wakes the loop as soon as the PC locks or unlocks.
    let mut lock_changes = state.locked.clone();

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

        // Seen even if the listing fails, so the wait below does not fire again at once.
        let locked = *lock_changes.borrow_and_update();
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
            while let Ok((serial, report)) = reports.try_recv() {
                connections.report(&serial, report, Instant::now());
            }

            // Read live so the editor's toggles apply without a restart.
            let config = state.config();
            let paired = !lock(&state.devices).list().is_empty();
            for serial in connections.follow_lock(locked) {
                if config.adb_auto_open && paired && online.contains(serial.as_str()) {
                    tokio::spawn(check_in_use(path.clone(), serial, reports_tx.clone()));
                }
            }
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
                        paired,
                        locked: *state.locked.borrow(),
                    };
                    if let Some(opening) = connections.take_open(serial, conditions, Instant::now())
                    {
                        // Off the poll loop: a slow device must not delay the others.
                        tokio::spawn(open_panel(
                            path.clone(),
                            serial.clone(),
                            opening,
                            state.locked.clone(),
                            reports_tx.clone(),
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
        tokio::select! {
            () = tokio::time::sleep(POLL_INTERVAL) => {}
            Ok(()) = lock_changes.changed() => {}
            Some((serial, report)) = reports.recv() => {
                connections.report(&serial, report, Instant::now());
            }
        }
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
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_some()
        );
        // The result of the commands is never fed back, so later polls stay quiet.
        connections.observe(&listing("device"), start + POLL_INTERVAL);
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_none()
        );
    }

    #[test]
    fn a_locked_pc_opens_after_the_unlock() {
        let mut connections = connected(Instant::now());
        let locked = OpenConditions {
            locked: true,
            ..READY
        };
        assert!(
            connections
                .take_open("EXAMPLE0001", locked, Instant::now())
                .is_none()
        );
        assert!(
            connections
                .take_open("EXAMPLE0001", locked, Instant::now())
                .is_none()
        );
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_some()
        );
    }

    #[test]
    fn a_late_reverse_still_opens() {
        let mut connections = connected(Instant::now());
        let failed = OpenConditions {
            reversed: false,
            ..READY
        };
        assert!(
            connections
                .take_open("EXAMPLE0001", failed, Instant::now())
                .is_none()
        );
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_some()
        );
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
            assert!(
                connections
                    .take_open("EXAMPLE0001", skipped, Instant::now())
                    .is_none()
            );
            assert!(
                connections
                    .take_open("EXAMPLE0001", READY, Instant::now())
                    .is_none()
            );
        }
    }

    #[test]
    fn flapping_states_and_short_absences_are_the_same_connection() {
        let start = Instant::now();
        let mut connections = connected(start);
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_some()
        );
        let second = Duration::from_secs(1);
        connections.observe(&listing("offline"), start + 3 * second);
        connections.observe(&listing("unauthorized"), start + 6 * second);
        connections.observe(&[], start + 9 * second);
        connections.observe(&[], start + 9 * second + RECONNECT_GRACE - second);
        connections.observe(&listing("device"), start + 60 * second);
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_none()
        );
    }

    #[test]
    fn a_real_reconnection_opens_again() {
        let start = Instant::now();
        let mut connections = connected(start);
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_some()
        );
        connections.observe(&[], start + POLL_INTERVAL);
        connections.observe(&[], start + POLL_INTERVAL + RECONNECT_GRACE);
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_none()
        );
        connections.observe(&listing("device"), start + 2 * RECONNECT_GRACE);
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_some()
        );
    }

    #[test]
    fn an_authorized_device_opens_after_being_unauthorized() {
        let start = Instant::now();
        let mut connections = Connections::default();
        connections.observe(&listing("unauthorized"), start);
        connections.observe(&listing("device"), start + POLL_INTERVAL);
        assert!(
            connections
                .take_open("EXAMPLE0001", READY, Instant::now())
                .is_some()
        );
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
            assert!(connections.take_open(serial, READY, now).is_some());
            // Still in flight.
            assert!(connections.take_open(serial, READY, now).is_none());
            connections.report(serial, Report::Unanswered(Opening::Connected), now);
            assert!(
                connections
                    .take_open(serial, READY, now + POLL_INTERVAL)
                    .is_none()
            );
            now += APP_CHECK_RETRY;
        }
        assert!(connections.take_open(serial, READY, now).is_some());
        connections.report(serial, Report::Unanswered(Opening::Connected), now);
        assert!(
            connections
                .take_open(serial, READY, now + APP_CHECK_RETRY)
                .is_none()
        );
    }

    #[test]
    fn a_retry_still_waits_for_the_unlock() {
        let now = Instant::now();
        let mut connections = connected(now);
        assert!(connections.take_open("EXAMPLE0001", READY, now).is_some());
        connections.report("EXAMPLE0001", Report::Unanswered(Opening::Connected), now);
        let locked = OpenConditions {
            locked: true,
            ..READY
        };
        let later = now + APP_CHECK_RETRY;
        assert!(
            connections
                .take_open("EXAMPLE0001", locked, later)
                .is_none()
        );
        assert!(connections.take_open("EXAMPLE0001", READY, later).is_some());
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

    const SERIAL: &str = "EXAMPLE0001";

    const LOCKED: OpenConditions = OpenConditions {
        locked: true,
        ..READY
    };

    const ASLEEP: &str = "  mWakefulness=Asleep\r\n";
    const AWAKE: &str =
        "Power Manager State:\n  mWakefulness=Awake\n  mWakefulnessChanging=false\n";

    /// The parts of `dumpsys window` that are read.
    fn window(focus: &str, lock_screen: bool) -> String {
        format!(
            "  mCurrentFocus={focus}\n    KeyguardServiceDelegate\n      showing={lock_screen}\n      \
             showingAndNotOccluded={lock_screen}\n      secure=false\n"
        )
    }

    const PANEL: &str =
        "Window{1a2b u0 io.github.yacoanix.sidedeck/io.github.yacoanix.sidedeck.MainActivity}";
    const OTHER_APP: &str = "Window{3c4d u0 com.example.video/com.example.video.Player}";
    const SHADE: &str = "Window{5e6f u0 NotificationShade}";

    /// Connections after the device was opened on connecting and that ended.
    fn opened(now: Instant) -> Connections {
        let mut connections = connected(now);
        assert_eq!(
            connections.take_open(SERIAL, READY, now),
            Some(Opening::Connected)
        );
        connections.report(SERIAL, Report::Finished, now);
        connections
    }

    /// The PC locks and the device answers `screen`.
    fn lock_with(connections: &mut Connections, screen: Screen, now: Instant) {
        assert_eq!(connections.follow_lock(true), vec![SERIAL.to_owned()]);
        if screen.shows_the_panel() {
            connections.report(SERIAL, Report::ShowedThePanel, now);
        }
        assert_eq!(connections.take_open(SERIAL, LOCKED, now), None);
    }

    fn unlock(connections: &mut Connections, now: Instant) -> Option<Opening> {
        assert!(connections.follow_lock(false).is_empty());
        connections.take_open(SERIAL, READY, now)
    }

    #[test]
    fn a_tablet_that_slept_behind_its_lock_screen_is_brought_back_after_the_unlock() {
        let now = Instant::now();
        let mut connections = opened(now);
        lock_with(
            &mut connections,
            read_screen(AWAKE, &window(PANEL, false)),
            now,
        );
        assert_eq!(unlock(&mut connections, now), Some(Opening::Unlocked));
        let asleep = read_screen(ASLEEP, &window(SHADE, true));
        assert!(!asleep.is_in_use());
        connections.report(SERIAL, Report::Finished, now);
        // Once per unlock.
        assert_eq!(connections.take_open(SERIAL, READY, now), None);
        // And again after the next one.
        lock_with(&mut connections, Screen::default(), now);
        assert_eq!(unlock(&mut connections, now), Some(Opening::Unlocked));
    }

    #[test]
    fn a_tablet_that_was_off_and_names_no_top_app_stays_off() {
        let now = Instant::now();
        let mut connections = opened(now);
        lock_with(
            &mut connections,
            read_screen(ASLEEP, &window("null", true)),
            now,
        );
        assert_eq!(unlock(&mut connections, now), None);
    }

    #[test]
    fn another_app_in_front_is_not_covered() {
        let now = Instant::now();
        // In front already when the PC locked.
        let mut connections = opened(now);
        lock_with(
            &mut connections,
            read_screen(AWAKE, &window(OTHER_APP, false)),
            now,
        );
        assert_eq!(unlock(&mut connections, now), None);
        // Switched to during the lock: the check at unlock leaves it there.
        assert!(read_screen(AWAKE, &window(OTHER_APP, false)).is_in_use());
    }

    #[test]
    fn an_awake_tablet_with_a_lock_screen_or_no_answer_is_opened() {
        assert!(!read_screen(AWAKE, &window(SHADE, true)).is_in_use());
        assert!(!read_screen(ASLEEP, &window(PANEL, false)).is_in_use());
        assert!(!read_screen("", "").is_in_use());
        assert!(!read_screen(AWAKE, "").is_in_use());
    }

    #[test]
    fn only_a_clear_no_means_the_panel_was_not_shown() {
        assert!(read_screen("", "").shows_the_panel());
        assert!(read_screen(AWAKE, "  mCurrentFocus=null\n").shows_the_panel());
        assert!(read_screen(AWAKE, &window(PANEL, false)).shows_the_panel());
        // A second display without a focused window does not hide the panel on the first.
        let two = format!("  mCurrentFocus=null\n{}", window(PANEL, false));
        assert!(read_screen(AWAKE, &two).shows_the_panel());
        assert!(!read_screen(AWAKE, &window(SHADE, true)).shows_the_panel());
        assert!(!read_screen("mWakefulness=Dreaming", &window(PANEL, false)).shows_the_panel());
        assert!(!read_screen("mWakefulness=Dozing", "").shows_the_panel());
        let lookalike = "Window{1 u0 io.github.yacoanix.sidedeck.debug/x.Main}";
        assert!(!read_screen(AWAKE, &window(lookalike, false)).shows_the_panel());
    }

    /// A sleeping or locked device: the focused window is the lock screen (or nothing) while the
    /// focused app is still the one underneath. Lines in the format of Android 14's dump.
    fn covered(app: &str) -> String {
        format!(
            "  mCurrentFocus=Window{{5e6f u0 NotificationShade}}\r\n  \
             mFocusedApp=ActivityRecord{{78873f5 u0 {app} t34}}\r\n    \
             KeyguardServiceDelegate\r\n      showing=true\r\n"
        )
    }

    const OUR_ACTIVITY: &str = "io.github.yacoanix.sidedeck/.MainActivity";

    #[test]
    fn a_tablet_already_off_with_the_panel_underneath_is_woken_after_the_unlock() {
        let now = Instant::now();
        let mut connections = opened(now);
        let off = read_screen(ASLEEP, &covered(OUR_ACTIVITY));
        assert_eq!(off.on_top, Some(true));
        assert!(!off.is_in_use());
        lock_with(&mut connections, off, now);
        assert_eq!(unlock(&mut connections, now), Some(Opening::Unlocked));
    }

    #[test]
    fn a_tablet_with_another_app_underneath_is_left_alone() {
        for app in [
            "com.sec.android.app.launcher/.activities.LauncherActivity",
            "io.github.yacoanix.sidedeck.debug/x.Main",
        ] {
            let now = Instant::now();
            let off = read_screen(ASLEEP, &covered(app));
            assert_eq!(off.on_top, Some(false), "{app}");
            assert!(off.is_in_use(), "{app}");
            let mut connections = opened(now);
            lock_with(&mut connections, off, now);
            assert_eq!(unlock(&mut connections, now), None, "{app}");
        }
    }

    #[test]
    fn an_unnamed_or_unknown_top_app_falls_back_to_the_screen() {
        for line in ["mFocusedApp=null", "mFocusedApp=SomethingElse{1}"] {
            let screen = read_screen(ASLEEP, line);
            assert_eq!(screen.on_top, None, "{line}");
            assert!(!screen.shows_the_panel(), "{line}");
        }
        // A second display with nothing on it does not hide the app on the first.
        let two = format!("  mFocusedApp=null\n{}", covered(OUR_ACTIVITY));
        assert_eq!(read_screen(ASLEEP, &two).on_top, Some(true));
    }

    #[test]
    fn reads_the_screen_of_a_device() {
        assert_eq!(
            read_screen(AWAKE, &window(PANEL, false)),
            Screen {
                awake: Some(true),
                lock_screen: Some(false),
                in_front: Some(true),
                on_top: None,
            }
        );
        // `showing=` of anything but the lock screen is ignored.
        assert_eq!(read_screen("", "  showing=true\n"), Screen::default());
    }

    #[test]
    fn a_disabled_or_unpaired_device_is_not_opened_after_an_unlock() {
        for off in [
            OpenConditions {
                enabled: false,
                ..READY
            },
            OpenConditions {
                paired: false,
                ..READY
            },
        ] {
            let now = Instant::now();
            let mut connections = opened(now);
            // Turned off during the lock, after the device was asked.
            lock_with(&mut connections, Screen::default(), now);
            assert!(connections.follow_lock(false).is_empty());
            assert_eq!(connections.take_open(SERIAL, off, now), None);
            assert_eq!(connections.take_open(SERIAL, READY, now), None);
        }
    }

    #[test]
    fn a_short_absence_during_the_lock_keeps_the_pending_reopening() {
        let start = Instant::now();
        let mut connections = opened(start);
        lock_with(&mut connections, Screen::default(), start);
        connections.observe(&[], start + POLL_INTERVAL);
        connections.observe(&listing("offline"), start + 2 * POLL_INTERVAL);
        connections.observe(&listing("device"), start + 3 * POLL_INTERVAL);
        assert_eq!(unlock(&mut connections, start), Some(Opening::Unlocked));
    }

    #[test]
    fn a_device_unplugged_during_the_lock_is_a_new_connection() {
        let start = Instant::now();
        let mut connections = opened(start);
        lock_with(&mut connections, Screen::default(), start);
        connections.observe(&[], start + POLL_INTERVAL);
        connections.observe(&[], start + POLL_INTERVAL + RECONNECT_GRACE);
        assert_eq!(unlock(&mut connections, start), None);
        connections.observe(&listing("device"), start + 3 * RECONNECT_GRACE);
        assert_eq!(
            connections.take_open(SERIAL, READY, start),
            Some(Opening::Connected)
        );
    }

    #[test]
    fn a_long_lock_still_ends_in_one_reopening() {
        let start = Instant::now();
        let mut connections = opened(start);
        lock_with(&mut connections, Screen::default(), start);
        let hours = Duration::from_secs(8 * 3600);
        for poll in 1..4 {
            connections.observe(&listing("device"), start + poll * hours);
            assert!(connections.follow_lock(true).is_empty());
            assert_eq!(
                connections.take_open(SERIAL, LOCKED, start + poll * hours),
                None
            );
        }
        assert_eq!(
            unlock(&mut connections, start + 4 * hours),
            Some(Opening::Unlocked)
        );
    }

    #[test]
    fn a_quick_relock_keeps_the_pending_reopening_without_asking_again() {
        let now = Instant::now();
        let mut connections = opened(now);
        lock_with(&mut connections, Screen::default(), now);
        // Unlocked and locked again before anything was opened: the device is asleep by now.
        assert!(connections.follow_lock(false).is_empty());
        assert!(connections.follow_lock(true).is_empty());
        assert_eq!(connections.take_open(SERIAL, LOCKED, now), None);
        assert_eq!(unlock(&mut connections, now), Some(Opening::Unlocked));
    }

    #[test]
    fn a_lock_during_an_opening_waits_for_it_and_reopens_after_the_unlock() {
        let now = Instant::now();
        let mut connections = connected(now);
        assert!(connections.take_open(SERIAL, READY, now).is_some());
        assert!(connections.follow_lock(true).is_empty());
        assert!(connections.follow_lock(false).is_empty());
        // Never two at once.
        assert_eq!(connections.take_open(SERIAL, READY, now), None);
        connections.report(SERIAL, Report::Finished, now);
        assert_eq!(
            connections.take_open(SERIAL, READY, now),
            Some(Opening::Unlocked)
        );
    }

    #[test]
    fn nothing_is_lost_when_the_pc_locks_again_before_anything_is_sent() {
        let now = Instant::now();
        for opening in [Opening::Connected, Opening::Unlocked] {
            let mut connections = match opening {
                Opening::Connected => connected(now),
                Opening::Unlocked => {
                    let mut connections = opened(now);
                    lock_with(&mut connections, Screen::default(), now);
                    assert!(connections.follow_lock(false).is_empty());
                    connections
                }
            };
            assert_eq!(connections.take_open(SERIAL, READY, now), Some(opening));
            assert!(connections.follow_lock(true).is_empty());
            connections.report(SERIAL, Report::LockedAgain(opening), now);
            assert_eq!(connections.take_open(SERIAL, LOCKED, now), None);
            assert_eq!(unlock(&mut connections, now), Some(opening));
        }
    }

    #[test]
    fn a_device_connected_while_locked_opens_once_after_the_unlock() {
        let now = Instant::now();
        let mut connections = connected(now);
        assert!(connections.follow_lock(true).is_empty());
        assert_eq!(connections.take_open(SERIAL, LOCKED, now), None);
        assert_eq!(unlock(&mut connections, now), Some(Opening::Connected));
    }

    #[test]
    fn an_unanswered_check_after_an_unlock_is_retried_as_such() {
        let now = Instant::now();
        let mut connections = opened(now);
        lock_with(&mut connections, Screen::default(), now);
        assert_eq!(unlock(&mut connections, now), Some(Opening::Unlocked));
        connections.report(SERIAL, Report::Unanswered(Opening::Unlocked), now);
        assert_eq!(
            connections.take_open(SERIAL, READY, now + APP_CHECK_RETRY),
            Some(Opening::Unlocked)
        );
    }

    /// Runs the opening steps with the PC locking once `lock_after` of them were sent.
    async fn steps_sent(lock_after: usize) -> (bool, Vec<&'static [&'static str]>) {
        let (tx, rx) = watch::channel(lock_after == 0);
        let mut sent = Vec::new();
        let done = send_steps(&rx, |step| {
            sent.push(step);
            if sent.len() == lock_after {
                tx.send_replace(true);
            }
            std::future::ready(())
        })
        .await;
        (done, sent)
    }

    #[tokio::test]
    async fn the_lock_is_checked_before_every_opening_step() {
        for lock_after in 0..OPEN_STEPS.len() {
            let (done, sent) = steps_sent(lock_after).await;
            assert!(!done);
            assert_eq!(sent, OPEN_STEPS[..lock_after]);
        }
        // Locked only after the last step: nothing was left to hold back.
        let (done, sent) = steps_sent(OPEN_STEPS.len()).await;
        assert!(done);
        assert_eq!(sent, OPEN_STEPS);
    }

    #[test]
    fn an_opening_stopped_by_a_lock_is_retried_after_the_unlock() {
        let now = Instant::now();
        let mut connections = connected(now);
        assert!(connections.take_open(SERIAL, READY, now).is_some());
        // The task may report before the monitor has followed the lock.
        connections.report(SERIAL, Report::LockedAgain(Opening::Connected), now);
        assert!(connections.follow_lock(true).is_empty());
        assert_eq!(connections.take_open(SERIAL, LOCKED, now), None);
        assert_eq!(unlock(&mut connections, now), Some(Opening::Connected));
    }

    #[test]
    fn a_pc_already_locked_at_start_opens_after_the_unlock() {
        let now = Instant::now();
        let mut connections = Connections::default();
        connections.observe(&listing("device"), now);
        // The first look of the monitor already finds the PC locked.
        assert!(connections.follow_lock(true).is_empty());
        assert_eq!(connections.take_open(SERIAL, LOCKED, now), None);
        assert_eq!(unlock(&mut connections, now), Some(Opening::Connected));
    }

    #[test]
    fn the_screen_queries_only_read() {
        assert_eq!(POWER_QUERY.join(" "), "dumpsys power");
        assert_eq!(WINDOW_QUERY.join(" "), "dumpsys window");
    }
}
