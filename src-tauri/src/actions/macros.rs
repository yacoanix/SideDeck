//! `macro` buttons: a short ordered list of leaf actions and delays, run one after another.
//!
//! A macro runs on its own task, so a long one blocks neither the connection that started it nor
//! the sensor stream. Once started it runs to the end (or to the first failing step) even if the
//! device disconnects or the listener stops. Quitting the app drops it at the next await. A step
//! releases every key it presses in the same `SendInput` call, so no key is ever left held down
//! between steps or typed characters, delays included.

use super::sound::AudioDevice;
use super::{
    Action, ActionError, Executor, MediaKey, MicMode, Outcome, execute, is_valid_leaf, launch,
    typing,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Most steps in one macro.
pub const MAX_STEPS: usize = 20;
/// Shortest and longest `delay` step, in milliseconds.
pub const MIN_DELAY_MS: u32 = 10;
pub const MAX_DELAY_MS: u32 = 10_000;
/// Longest all the delays of a macro may add up to, in milliseconds.
pub const MAX_TOTAL_DELAY_MS: u32 = 30_000;

/// One step of a macro. Folders, page navigation, system commands and other macros are not
/// representable, so a config that asks for them does not parse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum MacroStep {
    Launch {
        target: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        cwd: Option<String>,
    },
    Keys {
        combo: Vec<String>,
    },
    Text {
        text: String,
    },
    Media {
        key: MediaKey,
    },
    MicMute {
        mode: MicMode,
    },
    Volume {
        level: u8,
    },
    AudioOutput {
        devices: Vec<AudioDevice>,
    },
    /// Waits before the next step.
    Delay {
        ms: u32,
    },
}

impl MacroStep {
    /// The action the step runs; `None` for a delay.
    fn action(&self) -> Option<Action> {
        Some(match self.clone() {
            Self::Launch { target, args, cwd } => Action::Launch { target, args, cwd },
            Self::Keys { combo } => Action::Keys { combo },
            Self::Text { text } => Action::Text { text },
            Self::Media { key } => Action::Media { key },
            Self::MicMute { mode } => Action::MicMute { mode },
            Self::Volume { level } => Action::Volume { level },
            Self::AudioOutput { devices } => Action::AudioOutput { devices },
            Self::Delay { .. } => return None,
        })
    }
}

/// Whether the step list is within the limits and every step is well formed.
pub fn valid_steps(steps: &[MacroStep]) -> bool {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return false;
    }
    let mut total: u32 = 0;
    steps.iter().all(|step| match step {
        MacroStep::Delay { ms } => {
            total = total.saturating_add(*ms);
            (MIN_DELAY_MS..=MAX_DELAY_MS).contains(ms) && total <= MAX_TOTAL_DELAY_MS
        }
        MacroStep::Launch { target, args, cwd } => {
            launch::valid_launch(target, args, cwd.as_deref())
        }
        other => other.action().is_some_and(|a| is_valid_leaf(&a)),
    })
}

/// The buttons whose macro is running, shared by every connection.
#[derive(Debug, Clone, Default)]
pub struct MacroRuns(Arc<Mutex<HashSet<String>>>);

impl MacroRuns {
    /// Marks the button's macro as running; `None` when it already is.
    pub fn try_start(&self, id: &str) -> Option<RunGuard> {
        let mut running = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        running.insert(id.to_owned()).then(|| RunGuard {
            runs: self.clone(),
            id: id.to_owned(),
        })
    }
}

/// Frees the macro when dropped.
#[derive(Debug)]
pub struct RunGuard {
    runs: MacroRuns,
    id: String,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.runs
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

/// Runs the steps in order and stops at the first failing one. `step_timeout` bounds each step on
/// its own (delays do not count; a text step also gets its typing time). A step that exceeds it
/// cannot be interrupted, so `guard` stays taken until that step returns.
pub async fn run(
    exec: Arc<dyn Executor>,
    steps: &[MacroStep],
    guard: RunGuard,
    step_timeout: Duration,
) -> Result<Outcome, ActionError> {
    if !valid_steps(steps) {
        return Err(ActionError::Invalid);
    }
    let mut outcome = Outcome::default();
    for step in steps {
        if let MacroStep::Delay { ms } = step {
            tokio::time::sleep(Duration::from_millis(u64::from(*ms))).await;
            continue;
        }
        let action = step.action().ok_or(ActionError::Invalid)?;
        let exec = exec.clone();
        let limit = typing::time_limit(&action, step_timeout);
        let mut task = tokio::task::spawn_blocking(move || execute(exec.as_ref(), &action));
        match tokio::time::timeout(limit, &mut task).await {
            Ok(done) => {
                let done = done.map_err(|_| ActionError::Failed)??;
                outcome.mic_muted = done.mic_muted.or(outcome.mic_muted);
            }
            Err(_) => {
                tokio::spawn(async move {
                    let _ = task.await;
                    drop(guard);
                });
                return Err(ActionError::Timeout);
            }
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::super::tests::Fake;
    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    fn steps(json: &str) -> Vec<MacroStep> {
        serde_json::from_str(json).unwrap()
    }

    fn guard() -> RunGuard {
        MacroRuns::default().try_start("m").unwrap()
    }

    fn calls(fake: &Fake) -> Vec<String> {
        fake.calls.lock().unwrap().clone()
    }

    #[test]
    fn serializes_as_tagged_objects_and_round_trips() {
        let json = r#"[{"kind":"keys","combo":["a"]},{"kind":"delay","ms":20},{"kind":"text","text":"x"},{"kind":"media","key":"mute"},{"kind":"micMute","mode":"toggle"},{"kind":"launch","target":"a.exe","args":[],"cwd":null}]"#;
        assert_eq!(serde_json::to_string(&steps(json)).unwrap(), json);
    }

    #[test]
    fn nesting_navigation_and_system_steps_do_not_parse() {
        for kind in [
            r#"{"kind":"macro","steps":[]}"#,
            r#"{"kind":"folder","pages":[]}"#,
            r#"{"kind":"openPage","pageId":"p"}"#,
            r#"{"kind":"system","command":"lock"}"#,
        ] {
            assert!(serde_json::from_str::<MacroStep>(kind).is_err(), "{kind}");
        }
    }

    #[test]
    fn step_count_and_delay_limits() {
        let delay = |ms| MacroStep::Delay { ms };
        assert!(!valid_steps(&[]));
        assert!(valid_steps(&vec![delay(10); MAX_STEPS]));
        assert!(!valid_steps(&vec![delay(10); MAX_STEPS + 1]));
        assert!(valid_steps(&[delay(MIN_DELAY_MS)]));
        assert!(!valid_steps(&[delay(MIN_DELAY_MS - 1)]));
        assert!(valid_steps(&[delay(MAX_DELAY_MS)]));
        assert!(!valid_steps(&[delay(MAX_DELAY_MS + 1)]));
        assert!(valid_steps(&[delay(10_000), delay(10_000), delay(10_000)]));
        assert!(!valid_steps(&[
            delay(10_000),
            delay(10_000),
            delay(10_000),
            delay(10)
        ]));
        assert!(!valid_steps(&steps(r#"[{"kind":"keys","combo":["no"]}]"#)));
        assert!(!valid_steps(&steps(r#"[{"kind":"text","text":""}]"#)));
    }

    #[tokio::test]
    async fn sound_steps_are_validated_and_run() {
        let list = steps(
            r#"[{"kind":"audioOutput","devices":[{"id":"a","name":"A"}]},
                {"kind":"volume","level":30}]"#,
        );
        let fake = Arc::new(Fake::default());
        run(fake.clone(), &list, guard(), TIMEOUT).await.unwrap();
        let calls = calls(&fake);
        assert!(calls[0].starts_with("sound Output"), "{calls:?}");
        assert_eq!(calls[1], "sound Volume(30)");
        assert!(!valid_steps(&steps(r#"[{"kind":"volume","level":101}]"#)));
        assert!(!valid_steps(&steps(
            r#"[{"kind":"audioOutput","devices":[]}]"#
        )));
    }

    #[tokio::test]
    async fn runs_the_steps_in_order_and_waits_for_delays() {
        let fake = Arc::new(Fake::default());
        let list = steps(
            r#"[{"kind":"text","text":"a"},{"kind":"delay","ms":60},
                {"kind":"micMute","mode":"toggle"},{"kind":"launch","target":"a.exe"}]"#,
        );
        let start = std::time::Instant::now();
        let outcome = run(fake.clone(), &list, guard(), TIMEOUT).await.unwrap();
        assert!(start.elapsed() >= Duration::from_millis(60));
        assert_eq!(outcome.mic_muted, Some(true));
        let calls = calls(&fake);
        assert_eq!(calls.len(), 3, "{calls:?}");
        assert!(calls[0].starts_with("text "));
        assert!(calls[1].starts_with("mic "));
        assert!(calls[2].starts_with("launch "));
    }

    #[tokio::test]
    async fn stops_at_the_first_failing_step() {
        let fake = Arc::new(Fake {
            fail_launch: true,
            ..Fake::default()
        });
        let list = steps(
            r#"[{"kind":"media","key":"mute"},{"kind":"launch","target":"a.exe"},
                {"kind":"media","key":"next"}]"#,
        );
        let result = run(fake.clone(), &list, guard(), TIMEOUT).await;
        assert_eq!(result, Err(ActionError::Failed));
        assert_eq!(calls(&fake).len(), 1);
    }

    #[tokio::test]
    async fn a_hung_step_times_out_and_keeps_the_macro_busy_until_it_returns() {
        let fake = Arc::new(Fake {
            step_sleep: Duration::from_millis(300),
            ..Fake::default()
        });
        let runs = MacroRuns::default();
        let list = steps(r#"[{"kind":"media","key":"mute"},{"kind":"media","key":"next"}]"#);
        let guard = runs.try_start("m").unwrap();
        let result = run(fake.clone(), &list, guard, Duration::from_millis(30)).await;
        assert_eq!(result, Err(ActionError::Timeout));
        assert!(runs.try_start("m").is_none());
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(runs.try_start("m").is_some());
        assert_eq!(calls(&fake).len(), 1, "the next step must not run");
    }

    #[tokio::test]
    async fn a_long_text_step_gets_its_typing_time() {
        let fake = Arc::new(Fake {
            step_sleep: Duration::from_millis(300),
            ..Fake::default()
        });
        let list = steps(r#"[{"kind":"text","text":"twenty characters!!!"}]"#);
        let result = run(fake.clone(), &list, guard(), Duration::from_millis(30)).await;
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(calls(&fake).len(), 1);
    }

    #[test]
    fn one_run_per_button_at_a_time() {
        let runs = MacroRuns::default();
        let first = runs.try_start("a").unwrap();
        assert!(runs.clone().try_start("a").is_none());
        assert!(runs.try_start("b").is_some());
        drop(first);
        assert!(runs.try_start("a").is_some());
    }
}
