//! Automatic page switching: which top-level page the panel should show for the program in the
//! foreground on this PC. Program names and rules never leave the PC: the devices only learn the
//! id of a page that is already in their layout.
//!
//! The sensor sampler observes the foreground window once per tick ([`observe`]), [`run`]
//! debounces it ([`Debounce`]), matches it against the pages ([`match_page`]) and publishes the
//! page id on [`AppState::auto_page`].
//!
//! Some windows are not a change of program and leave the panel as it is while the last program is
//! still running (once it has exited there is nothing in front): SideDeck's own windows
//! (the editor and its dialogs), the desktop, the taskbar and its flyouts, the alt-tab and task
//! view switchers, and the shell's overlays (Start, search, notifications and quick settings,
//! touch keyboard, lock screen, permission prompt). Explorer's folder windows do count. Store
//! apps that Windows hosts appear as `ApplicationFrameHost.exe`.

use crate::config::{Config, Page};
use crate::state::AppState;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long a program must stay in front before it counts (the observations come once a second,
/// so this is "seen twice in a row" with room for jitter).
const DEBOUNCE: Duration = Duration::from_millis(900);

/// Window classes of the desktop, the taskbar and the window switchers, lower case.
const SHELL_CLASSES: &[&str] = &[
    "progman",
    "workerw",
    "shell_traywnd",
    "shell_secondarytraywnd",
    "notifyiconoverflowwindow",
    "toplevelwindowforoverflowxamlisland",
    "multitaskingviewframe",
    "xamlexplorerhostislandwindow",
    "foregroundstaging",
    "taskswitcherwnd",
    "taskswitcheroverlaywnd",
];

/// SideDeck itself and the processes of the shell's overlays, lower case.
const IGNORED_PROGRAMS: &[&str] = &[
    "sidedeck.exe",
    "consent.exe",
    "lockapp.exe",
    "searchapp.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "shellhost.exe",
    "startmenuexperiencehost.exe",
    "textinputhost.exe",
];

/// The program in front, as far as page rules care.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreground {
    /// Process id, to tell later whether this very program still runs.
    pub pid: u32,
    /// Executable file name, lower case.
    pub program: String,
    /// Whether it is taken for a game (see the sensor gate).
    pub game: bool,
}

/// Whether a window of this program and class is left out (see the module documentation).
fn ignored(program: &str, class: Option<&str>) -> bool {
    IGNORED_PROGRAMS.contains(&program)
        || class.is_some_and(|c| SHELL_CLASSES.contains(&c.to_lowercase().as_str()))
}

/// What the foreground window says, or `None` when it must not change anything.
pub fn observe(
    pid: u32,
    own_pid: u32,
    name: Option<&str>,
    class: Option<&str>,
    game: bool,
) -> Option<Foreground> {
    let program = name?.to_lowercase();
    (pid != own_pid && !ignored(&program, class)).then_some(Foreground { pid, program, game })
}

/// Holds a new foreground back until it stayed for [`DEBOUNCE`], so alt-tab does not flicker.
#[derive(Debug, Default)]
pub struct Debounce {
    stable: Option<Foreground>,
    /// What is waiting to be confirmed; the inner `None` is "nothing in front".
    pending: Option<(Option<Foreground>, Instant)>,
}

impl Debounce {
    /// Takes one observation. `None` (an ignored window, or none at all) keeps the current state
    /// and forgets whatever was waiting, unless the confirmed program is gone: then "nothing in
    /// front" waits like any other change. `running` is only asked in that case (ignored window
    /// with a confirmed program).
    pub fn observe(
        &mut self,
        seen: Option<Foreground>,
        now: Instant,
        running: impl FnOnce(&Foreground) -> bool,
    ) {
        let unchanged = match &seen {
            Some(_) => seen == self.stable,
            None => self.stable.as_ref().is_none_or(running),
        };
        if unchanged {
            self.pending = None;
            return;
        }
        match &self.pending {
            Some((pending, since)) if *pending == seen => {
                if now.duration_since(*since) >= DEBOUNCE {
                    self.stable = seen;
                    self.pending = None;
                }
            }
            _ => self.pending = Some((seen, now)),
        }
    }

    /// The confirmed foreground.
    pub fn stable(&self) -> Option<&Foreground> {
        self.stable.as_ref()
    }
}

/// The top-level page to show: the first one that names the program, else the first one for any
/// game when it is a game. `None` without a match or with the switch off.
pub fn match_page<'a>(config: &'a Config, seen: Option<&Foreground>) -> Option<&'a str> {
    let seen = seen.filter(|_| config.auto_pages)?;
    let named = |page: &&Page| {
        page.auto_show.as_ref().is_some_and(|rule| {
            rule.programs
                .iter()
                .any(|p| p.to_lowercase() == seen.program)
        })
    };
    let any_game =
        |page: &&Page| seen.game && page.auto_show.as_ref().is_some_and(|rule| rule.games);
    config
        .pages
        .iter()
        .find(named)
        .or_else(|| config.pages.iter().find(any_game))
        .map(|page| page.id.as_str())
}

/// Whether the program of `seen` still runs: its process id must still belong to the same
/// executable, so a reused id does not count. Reads a process list snapshot only.
fn still_running(seen: &Foreground) -> bool {
    crate::sensors::process_name(seen.pid).is_some_and(|name| name.to_lowercase() == seen.program)
}

/// The distinct executable names behind `windows` (process id and window class), sorted, without
/// SideDeck and the shell. Names differing only in case count as one.
fn program_list(windows: &[(u32, String)], names: &[(u32, String)], own_pid: u32) -> Vec<String> {
    let mut found = BTreeMap::new();
    for (pid, class) in windows {
        let Some((_, name)) = names.iter().find(|(p, _)| p == pid) else {
            continue;
        };
        let lower = name.to_lowercase();
        if *pid != own_pid && lower.ends_with(".exe") && !ignored(&lower, Some(class)) {
            found.entry(lower).or_insert_with(|| name.clone());
        }
    }
    found.into_values().collect()
}

/// Executable names of the programs that have a visible window, for the editor's picker.
pub fn open_programs() -> Vec<String> {
    let windows = crate::sensors::visible_windows();
    let names = crate::sensors::process_names();
    program_list(&windows, &names, std::process::id())
}

/// Follows the sampler's observations and the config, publishing the matched page id until the
/// sampler goes away.
pub async fn run(state: Arc<AppState>, mut foreground: watch::Receiver<Option<Foreground>>) {
    let mut config = state.config_tx.subscribe();
    let mut debounce = Debounce::default();
    loop {
        tokio::select! {
            changed = foreground.changed() => {
                if changed.is_err() {
                    return;
                }
                let seen = foreground.borrow_and_update().clone();
                debounce.observe(seen, Instant::now(), still_running);
            }
            // An edited rule applies at once.
            changed = config.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
        let page = match_page(&config.borrow_and_update(), debounce.stable()).map(str::to_owned);
        state.auto_page.send_if_modified(|current| {
            let changed = *current != page;
            if changed {
                *current = page;
            }
            changed
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AutoShow;

    fn front(program: &str, game: bool) -> Foreground {
        Foreground {
            pid: 5,
            program: program.into(),
            game,
        }
    }

    fn page(id: &str, programs: &[&str], games: bool) -> Page {
        Page {
            id: id.into(),
            auto_show: Some(AutoShow {
                programs: programs.iter().map(|p| (*p).to_owned()).collect(),
                games,
            }),
            ..crate::config::sensors_page()
        }
    }

    fn config(pages: Vec<Page>) -> Config {
        Config {
            pages,
            ..Config::default()
        }
    }

    #[test]
    fn an_exact_program_beats_any_game_and_ties_go_to_page_order() {
        let config = config(vec![
            page("games", &[], true),
            page("obs", &["OBS64.exe"], false),
            page("obs-too", &["obs64.exe"], false),
            page("games-too", &[], true),
        ]);
        let at = |program, game| match_page(&config, Some(&front(program, game)));
        assert_eq!(at("obs64.exe", false), Some("obs"));
        assert_eq!(at("obs64.exe", true), Some("obs"));
        assert_eq!(at("doom.exe", true), Some("games"));
        assert_eq!(at("doom.exe", false), None);
        assert_eq!(match_page(&config, None), None);
    }

    #[test]
    fn nothing_matches_with_the_switch_off_or_without_rules() {
        let seen = front("obs64.exe", true);
        let mut with_rule = config(vec![page("obs", &["obs64.exe"], true)]);
        with_rule.auto_pages = false;
        assert_eq!(match_page(&with_rule, Some(&seen)), None);
        assert_eq!(match_page(&Config::default(), Some(&seen)), None);
    }

    #[test]
    fn own_windows_the_desktop_and_the_shell_are_not_a_change() {
        assert_eq!(
            observe(5, 1, Some("OBS64.exe"), Some("Qt"), false),
            Some(front("obs64.exe", false))
        );
        // A folder window is a program like any other.
        assert!(observe(5, 1, Some("explorer.exe"), Some("CabinetWClass"), false).is_some());
        for (pid, name, class) in [
            (1, "other.exe", "x"),
            (5, "SideDeck.exe", "x"),
            (5, "explorer.exe", "Progman"),
            (5, "explorer.exe", "WorkerW"),
            (5, "explorer.exe", "Shell_TrayWnd"),
            (5, "explorer.exe", "XamlExplorerHostIslandWindow"),
            (5, "explorer.exe", "MultitaskingViewFrame"),
            (5, "SearchHost.exe", "Windows.UI.Core.CoreWindow"),
        ] {
            assert_eq!(
                observe(pid, 1, Some(name), Some(class), false),
                None,
                "{name} {class}"
            );
        }
        assert_eq!(observe(5, 1, None, None, false), None);
    }

    #[test]
    fn a_program_counts_after_staying_in_front() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let (a, b) = (front("a.exe", false), front("b.exe", false));
        let mut debounce = Debounce::default();
        // The process question is only for ignored windows with a confirmed program.
        let see = |d: &mut Debounce, seen: Option<&Foreground>, ms| {
            d.observe(seen.cloned(), at(ms), |_| {
                assert!(seen.is_none(), "asked about a visible program");
                true
            });
        };
        see(&mut debounce, None, 0);
        see(&mut debounce, Some(&a), 0);
        assert_eq!(debounce.stable(), None);
        see(&mut debounce, Some(&a), 1000);
        assert_eq!(debounce.stable(), Some(&a));
        // Alt-tab through another program: it never settles.
        see(&mut debounce, Some(&b), 2000);
        see(&mut debounce, Some(&a), 2500);
        see(&mut debounce, Some(&b), 3000);
        assert_eq!(debounce.stable(), Some(&a));
        // An ignored window keeps the state and restarts the wait.
        see(&mut debounce, None, 3500);
        see(&mut debounce, Some(&b), 4000);
        assert_eq!(debounce.stable(), Some(&a));
        see(&mut debounce, Some(&b), 4500);
        assert_eq!(debounce.stable(), Some(&a));
        see(&mut debounce, Some(&b), 5000);
        assert_eq!(debounce.stable(), Some(&b));
        // Going full screen is a change too.
        let full = front("b.exe", true);
        see(&mut debounce, Some(&full), 6000);
        see(&mut debounce, Some(&full), 7000);
        assert_eq!(debounce.stable(), Some(&full));
    }

    #[test]
    fn a_closed_program_is_released_on_an_ignored_window() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let game = front("game.exe", true);
        let mut debounce = Debounce::default();
        debounce.observe(Some(game.clone()), at(0), |_| true);
        debounce.observe(Some(game.clone()), at(1000), |_| true);
        // On the desktop with the program still running (minimised): nothing changes.
        debounce.observe(None, at(2000), |_| true);
        debounce.observe(None, at(9000), |_| true);
        assert_eq!(debounce.stable(), Some(&game));
        // It exits: released after the same wait, not before.
        debounce.observe(None, at(10_000), |asked| {
            assert_eq!(asked, &game);
            false
        });
        assert_eq!(debounce.stable(), Some(&game));
        debounce.observe(None, at(11_000), |_| false);
        assert_eq!(debounce.stable(), None);
        // With nothing confirmed there is nothing to ask about.
        debounce.observe(None, at(12_000), |_| panic!("asked without a program"));
        // A visible program in between restarts the wait.
        debounce.observe(Some(game.clone()), at(13_000), |_| true);
        debounce.observe(Some(game.clone()), at(14_000), |_| true);
        debounce.observe(None, at(15_000), |_| false);
        debounce.observe(Some(game.clone()), at(15_500), |_| true);
        debounce.observe(None, at(16_000), |_| false);
        assert_eq!(debounce.stable(), Some(&game));
    }

    #[test]
    fn a_reused_process_id_is_not_the_same_program() {
        let pid = std::process::id();
        let own = crate::sensors::process_name(pid).unwrap().to_lowercase();
        let seen = |program: String| Foreground {
            pid,
            program,
            game: false,
        };
        assert!(still_running(&seen(own)));
        assert!(!still_running(&seen("other.exe".into())));
    }

    #[test]
    fn the_picker_lists_each_program_once() {
        let windows = [
            (10, "A"),
            (11, "A"),
            (12, "CabinetWClass"),
            (13, "Progman"),
            (1, "Tauri"),
            (14, "x"),
            (99, "gone"),
        ]
        .map(|(pid, class)| (pid, class.to_owned()));
        let names = [
            (10, "obs64.exe"),
            (11, "OBS64.exe"),
            (12, "explorer.exe"),
            (13, "explorer.exe"),
            (1, "sidedeck-dev.exe"),
            (14, "Code.exe"),
        ]
        .map(|(pid, name)| (pid, name.to_owned()));
        assert_eq!(
            program_list(&windows, &names, 1),
            ["Code.exe", "explorer.exe", "obs64.exe"]
        );
    }
}
