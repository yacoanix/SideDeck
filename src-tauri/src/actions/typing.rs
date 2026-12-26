//! Keyboard sending: typing a text in step with the app that reads it, and keeping other input
//! out of it. Pure logic over a [`Sink`], so it is tested without sending real input.
//!
//! Unicode input arrives as `VK_PACKET` key presses whose character is looked up when the app
//! reads them, not when they are sent: every one still queued by then becomes the newest one. So
//! the text goes one UTF-16 code unit at a time (the halves of a surrogate pair too), and the
//! next one waits until the app has read the last.
//!
//! Another thread's input queue cannot be inspected, so the wait is a few `WM_NULL` round trips.
//! `PeekMessage`/`GetMessage` serve sent messages first, then posted ones, then input. A stalled
//! app therefore answers when it pumps again, possibly before reading the key, and a later round
//! trip is answered after it has moved on. Strong evidence, not a guarantee: an app busy with many
//! posted messages could answer them all with the key still queued.

use super::keys::TextStroke;
use super::{Action, ActionError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Pause after each unit, so that it reaches the app's input queue before the app is asked.
pub const CHAR_PAUSE: Duration = Duration::from_millis(10);

/// Round trips after each unit, the pause between them (time to read the key), and how long one
/// may take before the text is given up.
const ROUND_TRIPS: usize = 3;
const SETTLE: Duration = Duration::from_millis(1);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(1);

/// Longest a whole text may take: a floor plus, per code unit, several times the usual cost.
const BUDGET_FLOOR: Duration = Duration::from_secs(3);
const BUDGET_PER_UNIT: Duration = Duration::from_millis(60);

fn typing_budget(units: usize) -> Duration {
    let units = u32::try_from(units).unwrap_or(u32::MAX);
    BUDGET_FLOOR.saturating_add(BUDGET_PER_UNIT.saturating_mul(units))
}

/// How long the action may take: `base`, plus the typing budget of a text. Typing stops itself
/// at its budget, so `base` is left over for the last wait.
pub fn time_limit(action: &Action, base: Duration) -> Duration {
    match action {
        Action::Text { text } => base.saturating_add(typing_budget(text.encode_utf16().count())),
        _ => base,
    }
}

/// Longest the Start menu may take to hand over to search, and how often to look meanwhile.
const HANDOVER_WAIT: Duration = Duration::from_millis(500);
const HANDOVER_STEP: Duration = Duration::from_millis(25);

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

/// How a window took a round trip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundTrip {
    Answered,
    /// The window no longer exists.
    Gone,
    /// Not in time, or the message could not be sent.
    NoAnswer,
}

/// What typing needs from the OS.
pub trait Sink {
    /// Sends the press and release of one code unit or key in a single batch. It must not leave
    /// a key held down, also when it fails.
    fn send(&self, strokes: &[TextStroke]) -> Result<(), ActionError>;
    /// Handle of the foreground window; 0 when there is none.
    fn foreground(&self) -> usize;
    /// Window with the keyboard focus, or else the foreground one; 0 when there is none.
    fn focus(&self) -> usize;
    /// `Other` also when the window's process cannot be read.
    fn kind(&self, window: usize) -> WindowKind;
    /// Sends `WM_NULL` to the window and waits at most `timeout` for its thread to take it.
    fn round_trip(&self, window: usize, timeout: Duration) -> RoundTrip;
    fn pause(&self, duration: Duration);
    fn now(&self) -> Instant;
}

/// Waits until the app behind `window` has read what was sent to it; see the module docs. A
/// window that disappears is replaced by the one with the focus now, and with none there is
/// nothing to wait for: the foreground check decides what happens next.
///
/// No answer fails the text, also when Windows refuses the message (a program running as
/// administrator): there is no telling what it has read, and it would drop the keys anyway.
fn settle(sink: &impl Sink, mut window: usize) -> Result<(), ActionError> {
    for round in 0..ROUND_TRIPS {
        if window == 0 {
            break;
        }
        if round > 0 {
            sink.pause(SETTLE);
        }
        match sink.round_trip(window, ANSWER_TIMEOUT) {
            RoundTrip::Answered => {}
            RoundTrip::Gone => window = sink.focus(),
            RoundTrip::NoAnswer => return Err(ActionError::Failed),
        }
    }
    Ok(())
}

/// The window a text goes to.
struct Target {
    window: usize,
    /// It is the Start menu, so the foreground may still move to search.
    may_hand_over: bool,
}

impl Target {
    /// Fails unless the target is still in front; `true` when it has just moved to search.
    /// `mid_character` also allows a moment without a window, so that the halves of a surrogate
    /// pair are only parted when another window has really taken over.
    fn check(&mut self, sink: &impl Sink, mid_character: bool) -> Result<bool, ActionError> {
        let mut waited = Duration::ZERO;
        loop {
            let front = sink.foreground();
            if front == self.window {
                return Ok(false);
            }
            if front != 0 {
                if !self.may_hand_over || sink.kind(front) != WindowKind::Search {
                    return Err(ActionError::Failed);
                }
                self.window = front;
                self.may_hand_over = false;
                return Ok(true);
            }
            // No window: wait, typing nothing.
            if !(self.may_hand_over || mid_character) || waited >= HANDOVER_WAIT {
                return Err(ActionError::Failed);
            }
            sink.pause(HANDOVER_STEP);
            waited += HANDOVER_STEP;
        }
    }
}

/// Types into the window that was in front at the start. It stops with a failure as soon as
/// another window, or none at all, is in front: the rest of a possibly private text must not
/// reach anything else. The one exception: typing into the Start menu makes Windows hand the
/// foreground to search, so it may move there, once.
fn type_text(sink: &impl Sink, strokes: &[TextStroke]) -> Result<(), ActionError> {
    // A press and a release per unit.
    let units = strokes.len() / 2;
    let deadline = sink.now() + typing_budget(units);
    let window = sink.foreground();
    if window == 0 {
        return Err(ActionError::Failed);
    }
    let mut target = Target {
        window,
        may_hand_over: sink.kind(window) == WindowKind::StartMenu,
    };
    // Nothing is typed into an app that does not answer.
    settle(sink, sink.focus())?;
    let mut mid_character = false;
    for (index, unit) in strokes.chunks(2).enumerate() {
        // Never between the halves of a pair.
        if !mid_character && sink.now() >= deadline {
            return Err(ActionError::Timeout);
        }
        while target.check(sink, mid_character)? {
            settle(sink, sink.focus())?;
        }
        // Asked before sending: an Enter or Tab may move the focus.
        let focus = sink.focus();
        sink.send(unit)?;
        let unicode = unit.first().is_some_and(|s| s.unicode);
        mid_character = unit
            .first()
            .is_some_and(|s| s.unicode && (0xD800..=0xDBFF).contains(&s.code));
        // Waited for after the last unit too, or a following text could overtake it. A plain
        // key at the end cannot be misread.
        if index + 1 < units || unicode {
            sink.pause(CHAR_PAUSE);
            settle(sink, focus)?;
        }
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
    use std::sync::OnceLock;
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
        /// How long each `CHAR_PAUSE` really takes.
        pub real_pause: Duration,
        /// How long the app is busy after reading input.
        pub stall: Duration,
        /// Answers round trips at once, whatever the app is doing: as not waiting at all.
        pub deaf: bool,
        /// Round trips that find the window gone.
        pub vanished: AtomicUsize,
        /// Virtual time.
        clock: Mutex<Duration>,
        origin: OnceLock<Instant>,
        app: Mutex<App>,
    }

    /// An app that looks a Unicode key's character up when it reads it, so every key still
    /// queued becomes the newest one.
    #[derive(Default)]
    struct App {
        queue: Vec<u16>,
        read: Vec<u16>,
        busy_until: Duration,
        /// It answered since the last key, so it reads the queue before answering again.
        answered: bool,
    }

    impl App {
        fn pump(&mut self, now: Duration, stall: Duration) {
            let Some(&newest) = self.queue.last() else {
                return;
            };
            if now >= self.busy_until {
                self.read.extend(self.queue.drain(..).map(|_| newest));
                self.busy_until = now + stall;
            }
        }
    }

    impl Recorder {
        /// Records as usual, taking `pause` of real time per typed unit.
        pub fn slow(pause: Duration) -> Self {
            Self {
                real_pause: pause,
                ..Self::default()
            }
        }

        /// What the app ends up with once it has read everything.
        fn received(&self) -> String {
            let mut app = self.app.lock().unwrap();
            let at = app.busy_until.max(*self.clock.lock().unwrap());
            app.pump(at, self.stall);
            String::from_utf16_lossy(&app.read)
        }
    }

    impl Sink for Recorder {
        fn send(&self, strokes: &[TextStroke]) -> Result<(), ActionError> {
            let mut batches = self.batches.lock().unwrap();
            if self.fail_after == Some(batches.len()) {
                return Err(ActionError::Failed);
            }
            batches.push(strokes.to_vec());
            let mut app = self.app.lock().unwrap();
            app.queue.extend(
                strokes
                    .iter()
                    .filter(|s| s.unicode && !s.up)
                    .map(|s| s.code),
            );
            app.answered = false;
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
        fn focus(&self) -> usize {
            WINDOW
        }
        fn round_trip(&self, _window: usize, timeout: Duration) -> RoundTrip {
            if self.vanished.load(Ordering::SeqCst) > 0 {
                self.vanished.fetch_sub(1, Ordering::SeqCst);
                return RoundTrip::Gone;
            }
            if self.deaf {
                return RoundTrip::Answered;
            }
            let mut clock = self.clock.lock().unwrap();
            let mut app = self.app.lock().unwrap();
            if app.answered {
                let at = app.busy_until.max(*clock);
                app.pump(at, self.stall);
            }
            let wait = app.busy_until.saturating_sub(*clock);
            if wait > timeout {
                *clock += timeout;
                return RoundTrip::NoAnswer;
            }
            *clock += wait;
            app.answered = true;
            RoundTrip::Answered
        }
        fn pause(&self, duration: Duration) {
            self.pauses.lock().unwrap().push(duration);
            let mut clock = self.clock.lock().unwrap();
            *clock += duration;
            self.app.lock().unwrap().pump(*clock, self.stall);
            drop(clock);
            if duration == CHAR_PAUSE {
                std::thread::sleep(self.real_pause);
            }
        }
        fn now(&self) -> Instant {
            *self.origin.get_or_init(Instant::now) + *self.clock.lock().unwrap()
        }
    }

    fn sent(sink: &Recorder) -> Vec<Vec<TextStroke>> {
        sink.batches.lock().unwrap().clone()
    }

    #[test]
    fn one_batch_per_code_unit_surrogate_halves_apart() {
        let strokes = text_sequence("a\u{20AC}\u{1F600}\n\tb");
        let sink = Recorder::default();
        Keyboard::default().text(&sink, &strokes).unwrap();
        let batches = sent(&sink);
        let codes: Vec<(u16, bool)> = batches.iter().map(|b| (b[0].code, b[0].unicode)).collect();
        assert_eq!(
            codes,
            [
                (0x61, true),
                (0x20AC, true),
                (0xD83D, true),
                (0xDE00, true),
                (0x0D, false),
                (0x09, false),
                (0x62, true),
            ]
        );
        assert!(batches.iter().all(|b| b.len() == 2 && !b[0].up && b[1].up));
        assert_eq!(batches.concat(), strokes);
        let pauses = sink.pauses.lock().unwrap();
        assert_eq!(pauses.iter().filter(|&&p| p == CHAR_PAUSE).count(), 7);
    }

    const EMOJI: &str = "emojis: \u{1F600}\u{1F389} fin";

    fn slow_app(stall: u64, deaf: bool) -> Recorder {
        Recorder {
            stall: Duration::from_millis(stall),
            deaf,
            ..Recorder::default()
        }
    }

    #[test]
    fn a_stalled_app_garbles_the_text_unless_waited_for() {
        for stall in [30, 100] {
            let strokes = text_sequence(EMOJI);

            let sink = slow_app(stall, true);
            Keyboard::default().text(&sink, &strokes).unwrap();
            assert_ne!(sink.received(), EMOJI, "{stall}");

            let sink = slow_app(stall, false);
            Keyboard::default().text(&sink, &strokes).unwrap();
            assert_eq!(sink.received(), EMOJI, "{stall}");
        }
    }

    #[test]
    fn an_app_that_does_not_answer_gets_nothing_more() {
        let sink = slow_app(5000, false);
        let keyboard = Keyboard::default();
        let result = keyboard.text(&sink, &text_sequence("abc"));
        assert_eq!(result, Err(ActionError::Failed));
        assert_eq!(sent(&sink).len(), 1);
        // Still stalled: the next text does not even start.
        let result = keyboard.text(&sink, &text_sequence("abc"));
        assert_eq!(result, Err(ActionError::Failed));
        assert_eq!(sent(&sink).len(), 1);
        assert_eq!(keyboard.keys(|| Ok(())), Ok(()));
    }

    #[test]
    fn an_app_too_slow_for_the_budget_times_out_between_characters() {
        let sink = slow_app(900, false);
        let keyboard = Keyboard::default();
        let result = keyboard.text(&sink, &text_sequence(&"\u{1F600}".repeat(10)));
        assert_eq!(result, Err(ActionError::Timeout));
        let units = sent(&sink).len();
        assert!(
            units > 0 && units < 20 && units.is_multiple_of(2),
            "{units}"
        );
        assert_eq!(keyboard.keys(|| Ok(())), Ok(()));
    }

    #[test]
    fn a_window_that_vanishes_while_waited_on_does_not_stop_the_text() {
        let sink = Recorder {
            vanished: AtomicUsize::new(2),
            ..Recorder::default()
        };
        Keyboard::default()
            .text(&sink, &text_sequence("abc"))
            .unwrap();
        assert_eq!(sink.received(), "abc");
    }

    #[test]
    fn a_moment_without_a_window_does_not_part_a_surrogate_pair() {
        let sink = Recorder {
            change_after: Some(1),
            then: WINDOW,
            gap: AtomicUsize::new(3),
            ..Recorder::default()
        };
        let result = Keyboard::default().text(&sink, &text_sequence("\u{1F600}"));
        assert_eq!(result, Ok(()));
        assert_eq!(sent(&sink).len(), 2);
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
    fn the_handover_survives_the_start_window_vanishing() {
        let sink = calc(START, SEARCH_BOX, 0, None);
        sink.vanished.store(4, Ordering::SeqCst);
        assert_eq!(type_calc(&sink), (Ok(()), 4));
    }

    #[test]
    fn the_handover_may_pass_through_no_window() {
        let sink = calc(START, SEARCH_BOX, 20, None);
        assert_eq!(type_calc(&sink), (Ok(()), 4));
        let pauses = sink.pauses.lock().unwrap();
        assert_eq!(pauses.iter().filter(|&&p| p == HANDOVER_STEP).count(), 20);
    }

    #[test]
    fn a_gap_that_lasts_too_long_stops() {
        let sink = calc(START, SEARCH_BOX, 1000, None);
        assert_eq!(type_calc(&sink), (Err(ActionError::Failed), 2));
        let pauses = sink.pauses.lock().unwrap();
        let steps = pauses.iter().filter(|&&p| p == HANDOVER_STEP);
        assert_eq!(steps.copied().sum::<Duration>(), HANDOVER_WAIT);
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
        // Longer than typing gives itself, and still finite.
        let budget = typing_budget(2 * MAX_TEXT_CHARS);
        assert_eq!(time_limit(&text, base), base + budget);
        assert!(budget < Duration::from_secs(150));
        let keys = Action::Keys {
            combo: vec!["a".into()],
        };
        assert_eq!(time_limit(&keys, base), base);
    }
}
