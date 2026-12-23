//! Which foreground applications get an FPS value: games only, so that the desktop shows none.
//! Pure; the window, the process name and the registry are read in [`super::win`].

use std::collections::HashSet;

/// Programs that present frames but are never games. Lower case executable names.
const NOT_GAMES: &[&str] = &[
    // Browsers and embedded web views.
    "arc.exe",
    "brave.exe",
    "chrome.exe",
    "chromium.exe",
    "firefox.exe",
    "iexplore.exe",
    "librewolf.exe",
    "msedge.exe",
    "msedgewebview2.exe",
    "opera.exe",
    "vivaldi.exe",
    "waterfox.exe",
    "zen.exe",
    // Explorer and shell hosts.
    "applicationframehost.exe",
    "explorer.exe",
    "lockapp.exe",
    "searchapp.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "shellhost.exe",
    "startmenuexperiencehost.exe",
    "systemsettings.exe",
    "textinputhost.exe",
    // Terminals.
    "alacritty.exe",
    "cmd.exe",
    "conhost.exe",
    "hyper.exe",
    "mintty.exe",
    "openconsole.exe",
    "powershell.exe",
    "pwsh.exe",
    "tabby.exe",
    "warp.exe",
    "wezterm-gui.exe",
    "windowsterminal.exe",
    // SideDeck and animated wallpapers.
    "sidedeck.exe",
    "wallpaper32.exe",
    "wallpaper64.exe",
    "webwallpaper32.exe",
    // Video players.
    "kmplayer.exe",
    "kmplayer64.exe",
    "kodi.exe",
    "microsoft.media.player.exe",
    "mpc-be.exe",
    "mpc-be64.exe",
    "mpc-hc.exe",
    "mpc-hc64.exe",
    "mpv.exe",
    "plex.exe",
    "potplayermini.exe",
    "potplayermini64.exe",
    "smplayer.exe",
    "stremio.exe",
    "video.ui.exe",
    "vlc.exe",
    "wmplayer.exe",
    // Chat and calls.
    "discord.exe",
    "discordcanary.exe",
    "discordptb.exe",
    "element.exe",
    "ms-teams.exe",
    "signal.exe",
    "skype.exe",
    "slack.exe",
    "teams.exe",
    "telegram.exe",
    "whatsapp.exe",
    "whatsapp.root.exe",
    "zoom.exe",
    // Launchers and their helpers.
    "battle.net.exe",
    "eadesktop.exe",
    "ealauncher.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "galaxyclient.exe",
    "galaxyclient helper.exe",
    "leagueclient.exe",
    "leagueclientux.exe",
    "origin.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "ubisoftconnect.exe",
    "upc.exe",
    "uplay.exe",
    "uplaywebcore.exe",
    // A controller tool that Windows lists as a game.
    "ds4windows.exe",
];

/// Left, top, right, bottom in screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// What the foreground window looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub rect: Rect,
    /// The whole monitor the window is on, taskbar included.
    pub monitor: Rect,
    pub maximized: bool,
    /// Has a title bar or a sizing border.
    pub framed: bool,
}

/// Exclusive or borderless full screen. A maximized normal window reaches past the monitor's
/// edges when the taskbar hides itself, so it is told apart by its frame.
fn covers_monitor(w: &Window) -> bool {
    !(w.maximized && w.framed)
        && w.rect.left <= w.monitor.left
        && w.rect.top <= w.monitor.top
        && w.rect.right >= w.monitor.right
        && w.rect.bottom >= w.monitor.bottom
}

/// `known` holds the lower case executable names Windows lists as games.
fn is_game(name: &str, known: &HashSet<String>, window: Option<&Window>) -> bool {
    let name = name.to_lowercase();
    !NOT_GAMES.contains(&name.as_str())
        && (known.contains(&name) || window.is_some_and(covers_monitor))
}

/// Remembers the accepted process, so the value does not flicker while it stays in front.
#[derive(Debug, Default)]
pub struct Gate {
    accepted: Option<u32>,
}

impl Gate {
    /// Whether the foreground process `pid` may show FPS. `name` is its executable name;
    /// without it nothing is accepted.
    pub fn allows(
        &mut self,
        pid: Option<u32>,
        name: Option<&str>,
        known: &HashSet<String>,
        window: Option<&Window>,
    ) -> bool {
        // No foreground window for a moment (focus changing) forgets nothing.
        let Some(pid) = pid else {
            return false;
        };
        if self.accepted == Some(pid) {
            return true;
        }
        let game = name.is_some_and(|name| is_game(name, known, window));
        self.accepted = game.then_some(pid);
        game
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect {
        left: 1920,
        top: 0,
        right: 4480,
        bottom: 1440,
    };

    fn window(rect: Rect, maximized: bool, framed: bool) -> Window {
        Window {
            rect,
            monitor: MONITOR,
            maximized,
            framed,
        }
    }

    fn full() -> Window {
        window(MONITOR, false, false)
    }

    fn small() -> Window {
        let rect = Rect {
            left: 2000,
            top: 100,
            right: 3280,
            bottom: 820,
        };
        window(rect, false, true)
    }

    fn known() -> HashSet<String> {
        ["game.exe", "chrome.exe"].map(String::from).into()
    }

    #[test]
    fn the_list_is_lower_case() {
        assert!(NOT_GAMES.iter().all(|n| *n == n.to_lowercase()));
    }

    #[test]
    fn listed_programs_are_never_games() {
        for name in [
            "chrome.exe",
            "Chrome.EXE",
            "WindowsTerminal.exe",
            "SideDeck.exe",
        ] {
            assert!(!is_game(name, &known(), Some(&full())), "{name}");
        }
    }

    #[test]
    fn a_game_windows_knows_counts_in_a_window() {
        assert!(is_game("Game.exe", &known(), Some(&small())));
        assert!(is_game("game.exe", &known(), None));
    }

    #[test]
    fn an_unknown_program_counts_only_in_full_screen() {
        assert!(is_game("other.exe", &known(), Some(&full())));
        assert!(!is_game("other.exe", &known(), Some(&small())));
        assert!(!is_game("other.exe", &known(), None));
        // Borderless windows may be flagged as maximized.
        assert!(covers_monitor(&window(MONITOR, true, false)));
        // With an auto-hidden taskbar a maximized window reaches past every edge.
        let maximized = Rect {
            left: 1912,
            top: -8,
            right: 4488,
            bottom: 1448,
        };
        assert!(!covers_monitor(&window(maximized, true, true)));
        // Maximized above a visible taskbar.
        let work_area = Rect {
            bottom: 1400,
            ..MONITOR
        };
        assert!(!covers_monitor(&window(work_area, true, false)));
    }

    #[test]
    fn an_accepted_process_stays_accepted_while_in_front() {
        let (mut gate, known) = (Gate::default(), known());
        let name = Some("other.exe");
        assert!(!gate.allows(Some(5), name, &known, Some(&small())));
        assert!(gate.allows(Some(5), name, &known, Some(&full())));
        assert!(gate.allows(Some(5), name, &known, Some(&small())));
        assert!(!gate.allows(None, None, &known, None));
        assert!(gate.allows(Some(5), name, &known, Some(&small())));
        // Another program in front, then back: judged again.
        assert!(!gate.allows(Some(6), Some("chrome.exe"), &known, Some(&full())));
        assert!(!gate.allows(Some(5), name, &known, Some(&small())));
        assert!(!gate.allows(Some(7), None, &known, Some(&full())));
    }
}
