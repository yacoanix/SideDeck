//! `probe-fps`: what the service would measure, printed to the console. For testing on real
//! hardware from an elevated prompt, with its own session name.

use super::tracker::Tracker;
use super::{EtwTracer, PROBE_SESSION, Trace, Tracer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::core::BOOL;

static STOP: AtomicBool = AtomicBool::new(false);

/// Ctrl+C ends the loop so that the session is stopped, not left behind.
unsafe extern "system" fn on_console_control(_control: u32) -> BOOL {
    STOP.store(true, Ordering::SeqCst);
    true.into()
}

pub fn probe(seconds: u32) -> Result<(), String> {
    // SAFETY: the handler only sets a flag.
    let _ = unsafe { SetConsoleCtrlHandler(Some(on_console_control), true) };
    let mut trace = EtwTracer::new(PROBE_SESSION)
        .start()
        .map_err(|e| format!("cannot start the trace session (elevated prompt?): {e:?}"))?;
    if !trace.missing().is_empty() {
        println!("providers not enabled: {:?}", trace.missing());
    }
    let mut tracker = Tracker::new(trace.ticks_per_second());
    tracker.ignore(trace.compositors());
    let mut events = Vec::new();
    for second in 1..=seconds {
        std::thread::sleep(Duration::from_secs(1));
        if STOP.load(Ordering::SeqCst) {
            break;
        }
        events.clear();
        let lost = trace
            .drain(&mut events)
            .map_err(|e| format!("the trace session ended: {e:?}"))?;
        tracker.lost(lost);
        for &event in &events {
            tracker.handle(event);
        }
        println!(
            "[{second:>3} s] {} events, {lost} lost in total",
            events.len()
        );
        let value = |v: Option<f32>| v.map_or_else(|| "--".to_owned(), |v| format!("{v:.1}"));
        for p in tracker.report(trace.now()).as_slice() {
            println!(
                "    pid {:>6}  fps {:>7.1}  avg {:>7}  1% low {:>7}",
                p.pid,
                p.fps,
                value(p.avg),
                value(p.low1)
            );
        }
    }
    Ok(())
}
