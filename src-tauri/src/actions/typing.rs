//! Keyboard sending: typing a text one character at a time and keeping other input out of it.
//! Pure logic over a [`Sink`], so it is tested without sending real input.

use super::keys::TextStroke;
use super::{Action, ActionError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Pause between two typed characters. Unicode input arrives as `VK_PACKET` key presses whose
/// character a slow reader looks up late: sent in one batch, Windows 11 Notepad got the newest
/// character again and again instead of each one (the cause is inferred from that symptom).
pub const CHAR_PAUSE: Duration = Duration::from_millis(10);

/// Time allowed per character on top of an action's usual limit: the pause, the timer slack and
/// a slow `SendInput`, with room to spare.
const CHAR_ALLOWANCE: Duration = Duration::from_millis(30);

/// How long the action may take: `base`, plus the typing time of a text.
pub fn time_limit(action: &Action, base: Duration) -> Duration {
    match action {
        Action::Text { text } => {
            let chars = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
            base.saturating_add(CHAR_ALLOWANCE.saturating_mul(chars))
        }
        _ => base,
    }
}

/// Longest the Start menu may take to hand over to search, and how often to look meanwhile.
const HANDOVER_WAIT: Duration = Duration::from_millis(500);
const HANDOVER_STEP: Duration = Duration::from_millis(10);

/// Executables of the two shell processes, below the Windows folder.
const START_MENU: &str = r"SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe";
const SEARCH: &str = r"SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe";

/// What a window is, as far as typing cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    StartMenu,
    Search,
    Other,
}

/// Kind of the window owned by the process whose full image path is `image`.
pub fn window_kind(image: &str, windows_dir: &str) -> WindowKind {
    let is = |relative: &str| {
        let wanted = format!(r"{}\{relative}", windows_dir.trim_end_matches('\\'));
        image.eq_ignore_ascii_case(&wanted)
    };
    if is(START_MENU) {
        WindowKind::StartMenu
    } else if is(SEARCH) {
        WindowKind::Search
    } else {
        WindowKind::Other
    }
}

/// What typing needs from the OS.
pub trait Sink {
    /// Sends the strokes of one character in a single batch. It must not leave a key held down,
    /// also when it fails.
    fn send(&self, strokes: &[TextStroke]) -> Result<(), ActionError>;
    /// Handle of the foreground window; 0 when there is none.
    fn foreground(&self) -> usize;
    /// `Other` also when the window's process cannot be read.
    fn kind(&self, window: usize) -> WindowKind;
    fn pause(&self, duration: Duration);
}

/// Splits a [`super::keys::text_sequence`] into characters: the press and release of one code
/// unit, or of both halves of a surrogate pair.
pub fn characters(mut strokes: &[TextStroke]) -> impl Iterator<Item = &[TextStroke]> {
    std::iter::from_fn(move || {
        let first = strokes.first()?;
        let pair = first.unicode && (0xD800..=0xDBFF).contains(&first.code);
        let length = if pair { 4 } else { 2 };
        let (character, rest) = strokes.split_at(length.min(strokes.len()));
        strokes = rest;
        Some(character)
    })
}

/// Types into the window that was in front at the start. It stops with a failure as soon as
/// another window, or none at all, is in front: the rest of a possibly private text must not
/// reach anything else. The one exception: typing into the Start menu makes Windows hand the
/// foreground to search, so it may move there, once.
fn type_text(sink: &impl Sink, strokes: &[TextStroke]) -> Result<(), ActionError> {
    let mut target = sink.foreground();
    if target == 0 {
        return Err(ActionError::Failed);
    }
    let mut may_hand_over = sink.kind(target) == WindowKind::StartMenu;
    for (index, character) in characters(strokes).enumerate() {
        if index > 0 {
            sink.pause(CHAR_PAUSE);
        }
        let mut waited = Duration::ZERO;
        loop {
            let front = sink.foreground();
            if front == target {
                break;
            }
            if !may_hand_over {
                return Err(ActionError::Failed);
            }
            if front != 0 {
                if sink.kind(front) != WindowKind::Search {
                    return Err(ActionError::Failed);
                }
                target = front;
                may_hand_over = false;
                break;
            }
            // No window in the middle of the handover: wait, typing nothing.
            if waited >= HANDOVER_WAIT {
                return Err(ActionError::Failed);
            }
            sink.pause(HANDOVER_STEP);
            waited += HANDOVER_STEP;
        }
        sink.send(character)?;
    }
    Ok(())
}

/// The one keyboard of the PC. While a text is being typed every other keyboard action is
/// refused with `busy`, never queued, so nothing lands inside the text or fires later.
#[derive(Debug, Default)]
pub struct Keyboard {
    typing: Mutex<bool>,
}

/// Frees the keyboard when a text ends, however it ends.
struct Typing<'a>(&'a Keyboard);

impl Drop for Typing<'_> {
    fn drop(&mut self) {
        *self.0.lock() = false;
    }
}

impl Keyboard {
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.typing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs a short, single-batch send (keys, media).
    pub fn keys(&self, send: impl FnOnce() -> Result<(), ActionError>) -> Result<(), ActionError> {
        // Held while sending, so a text cannot start in the middle of it.
        let typing = self.lock();
        if *typing {
            return Err(ActionError::Busy);
        }
        send()
    }

    /// Types a whole text; see [`type_text`].
    pub fn text(&self, sink: &impl Sink, strokes: &[TextStroke]) -> Result<(), ActionError> {
        {
            let mut typing = self.lock();
            if *typing {
                return Err(ActionError::Busy);
            }
            *typing = true;
        }
        let _typing = Typing(self);
        type_text(sink, strokes)
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::keys::{MAX_TEXT_CHARS, text_sequence};
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const WINDOW: usize = 7;
    const START: usize = 1;
    const SEARCH_BOX: usize = 2;

    /// Records the batches; the foreground window becomes `then` after `change_after` of them.
    #[derive(Default)]
    pub struct Recorder {
        pub batches: Mutex<Vec<Vec<TextStroke>>>,
        pub pauses: Mutex<Vec<Duration>>,
        pub start: Option<usize>,
        pub change_after: Option<usize>,
        pub then: usize,
        /// Looks that find no window before `then` shows up.
        pub gap: AtomicUsize,
        /// A second change: this window after this many batches.
        pub later: Option<(usize, usize)>,
        /// Every send after this many fails.
        pub fail_after: Option<usize>,
        /// How long each pause really takes.
        pub real_pause: Duration,
    }

    impl Sink for Recorder {
        fn send(&self, strokes: &[TextStroke]) -> Result<(), ActionError> {
            let mut batches = self.batches.lock().unwrap();
            if self.fail_after == Some(batches.len()) {
                return Err(ActionError::Failed);
            }
            batches.push(strokes.to_vec());
            Ok(())
        }
        fn foreground(&self) -> usize {
            let sent = self.batches.lock().unwrap().len();
            if let Some((after, window)) = self.later
                && sent >= after
            {
                return window;
            }
            match self.change_after {
                Some(after) if sent >= after => {
                    if self.gap.load(Ordering::SeqCst) > 0 {
                        self.gap.fetch_sub(1, Ordering::SeqCst);
                        0
                    } else {
                        self.then
                    }
                }
                _ => self.start.unwrap_or(WINDOW),
            }
        }
        fn kind(&self, window: usize) -> WindowKind {
            match window {
                START => WindowKind::StartMenu,
                SEARCH_BOX => WindowKind::Search,
                _ => WindowKind::Other,
            }
        }
        fn pause(&self, duration: Duration) {
            self.pauses.lock().unwrap().push(duration);
            std::thread::sleep(self.real_pause);
        }
    }

    fn sent(sink: &Recorder) -> Vec<Vec<TextStroke>> {
        sink.batches.lock().unwrap().clone()
    }

    #[test]
    fn one_batch_per_character_with_surrogate_pairs_together() {
        let strokes = text_sequence("a\u{20AC}\u{1F600}\n\tb");
        let sink = Recorder::default();
        Keyboard::default().text(&sink, &strokes).unwrap();
        let batches = sent(&sink);
        let codes: Vec<Vec<(u16, bool, bool)>> = batches
            .iter()
            .map(|b| b.iter().map(|s| (s.code, s.unicode, s.up)).collect())
            .collect();
        let tap = |code, unicode| vec![(code, unicode, false), (code, unicode, true)];
        assert_eq!(
            codes,
            [
                tap(0x61, true),
                tap(0x20AC, true),
                [tap(0xD83D, true), tap(0xDE00, true)].concat(),
                tap(0x0D, false),
                tap(0x09, false),
                tap(0x62, true),
            ]
        );
        assert_eq!(batches.concat(), strokes);
        // A pause between characters, none after the last one.
        assert_eq!(*sink.pauses.lock().unwrap(), [CHAR_PAUSE; 5]);
    }

    #[test]
    fn stops_when_another_window_or_none_comes_to_the_front() {
        let strokes = text_sequence("secret");
        for then in [WINDOW + 1, 0] {
            let sink = Recorder {
                change_after: Some(2),
                then,
                ..Recorder::default()
            };
            let keyboard = Keyboard::default();
            assert_eq!(keyboard.text(&sink, &strokes), Err(ActionError::Failed));
            assert_eq!(sent(&sink).len(), 2);
            // The keyboard is free again.
            assert_eq!(keyboard.keys(|| Ok(())), Ok(()));
        }
    }

    /// Types "calc" with the foreground moving from `start` to `then` after two characters.
    fn calc(start: usize, then: usize, gap: usize, later: Option<(usize, usize)>) -> Recorder {
        Recorder {
            start: Some(start),
            change_after: Some(2),
            then,
            gap: AtomicUsize::new(gap),
            later,
            ..Recorder::default()
        }
    }

    fn type_calc(sink: &Recorder) -> (Result<(), ActionError>, usize) {
        let result = Keyboard::default().text(sink, &text_sequence("calc"));
        (result, sent(sink).len())
    }

    #[test]
    fn the_start_menu_may_hand_over_to_search() {
        let sink = calc(START, SEARCH_BOX, 0, None);
        assert_eq!(type_calc(&sink), (Ok(()), 4));
    }

    #[test]
    fn the_handover_may_pass_through_no_window() {
        let sink = calc(START, SEARCH_BOX, 20, None);
        assert_eq!(type_calc(&sink), (Ok(()), 4));
        let pauses = sink.pauses.lock().unwrap().len();
        assert_eq!(pauses, 3 + 20);
    }

    #[test]
    fn a_gap_that_lasts_too_long_stops() {
        let sink = calc(START, SEARCH_BOX, 1000, None);
        assert_eq!(type_calc(&sink), (Err(ActionError::Failed), 2));
        let waited: Duration = sink.pauses.lock().unwrap()[2..].iter().sum();
        assert_eq!(waited, HANDOVER_WAIT);
    }

    #[test]
    fn the_foreground_moves_only_once() {
        for window in [START, WINDOW, 0] {
            let sink = calc(START, SEARCH_BOX, 0, Some((3, window)));
            assert_eq!(type_calc(&sink), (Err(ActionError::Failed), 3), "{window}");
        }
    }

    #[test]
    fn only_search_may_follow_the_start_menu_and_only_it() {
        for (start, then) in [(START, WINDOW), (WINDOW, SEARCH_BOX), (SEARCH_BOX, START)] {
            let sink = calc(start, then, 0, None);
            assert_eq!(type_calc(&sink), (Err(ActionError::Failed), 2), "{start}");
        }
    }

    #[test]
    fn shell_processes_are_told_by_their_full_path() {
        let kind = |path: &str| window_kind(path, r"C:\WINDOWS");
        assert_eq!(
            kind(
                r"C:\Windows\SystemApps\Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe"
            ),
            WindowKind::StartMenu
        );
        assert_eq!(
            kind(r"C:\WINDOWS\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"),
            WindowKind::Search
        );
        for other in [
            "SearchHost.exe",
            r"C:\Temp\SearchHost.exe",
            r"C:\Temp\SystemApps\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe",
            r"C:\WINDOWS\SystemApps\Other\StartMenuExperienceHost.exe",
        ] {
            assert_eq!(kind(other), WindowKind::Other, "{other}");
        }
    }

    #[test]
    fn types_nothing_without_a_foreground_window() {
        let sink = Recorder {
            start: Some(0),
            ..Recorder::default()
        };
        let result = Keyboard::default().text(&sink, &text_sequence("a"));
        assert_eq!(result, Err(ActionError::Failed));
        assert!(sent(&sink).is_empty());
    }

    #[test]
    fn a_failed_send_stops_the_text_and_frees_the_keyboard() {
        let sink = Recorder {
            fail_after: Some(1),
            ..Recorder::default()
        };
        let keyboard = Keyboard::default();
        let result = keyboard.text(&sink, &text_sequence("abc"));
        assert_eq!(result, Err(ActionError::Failed));
        assert_eq!(sent(&sink).len(), 1);
        assert_eq!(keyboard.keys(|| Ok(())), Ok(()));
    }

    #[test]
    fn nothing_else_is_typed_while_a_text_is() {
        let keyboard = Keyboard::default();
        let sink = Recorder {
            real_pause: Duration::from_millis(20),
            ..Recorder::default()
        };
        let strokes = text_sequence(&"a".repeat(15));
        std::thread::scope(|scope| {
            let long = scope.spawn(|| keyboard.text(&sink, &strokes));
            while sent(&sink).is_empty() {
                std::thread::yield_now();
            }
            let mut ran = false;
            let keys = keyboard.keys(|| {
                ran = true;
                Ok(())
            });
            assert_eq!(keys, Err(ActionError::Busy));
            assert!(!ran);
            let other = Recorder::default();
            let text = keyboard.text(&other, &text_sequence("b"));
            assert_eq!(text, Err(ActionError::Busy));
            assert!(sent(&other).is_empty());
            assert_eq!(long.join().unwrap(), Ok(()));
        });
        assert_eq!(sent(&sink).concat(), strokes);
        assert_eq!(keyboard.keys(|| Ok(())), Ok(()));
    }

    #[test]
    fn the_time_limit_grows_with_the_text() {
        let base = Duration::from_secs(5);
        let text = Action::Text {
            text: "\u{1F600}".repeat(MAX_TEXT_CHARS),
        };
        // Twice the nominal pause of the longest text still fits.
        assert!(time_limit(&text, base) >= base + CHAR_PAUSE * 2 * MAX_TEXT_CHARS as u32);
        let keys = Action::Keys {
            combo: vec!["a".into()],
        };
        assert_eq!(time_limit(&keys, base), base);
    }
}
