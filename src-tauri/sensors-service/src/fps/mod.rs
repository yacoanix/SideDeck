//! Frame rates of presenting processes, from a real-time ETW session. Passive: nothing is
//! injected or hooked and no game process is opened. Independent of the CPU readings.

mod etw;
mod events;
mod probe;
mod tracker;

use sidedeck_sensors_ipc::{FpsList, FpsReport, FpsState};
use std::time::{Duration, Instant};
use tracker::{Event, Tracker};

pub use etw::{EtwTracer, PROBE_SESSION, SERVICE_SESSION, stop_session};
pub use probe::probe;

const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(300);
/// A session must work this many ticks before the retry delay starts over.
const HEALTHY_TICKS: u32 = 30;
/// The compositor is looked for again every this many ticks (it can be restarted).
const COMPOSITOR_EVERY: u32 = 10;

/// Why there is no session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    AccessDenied,
    SessionLimit,
    Failed,
}

/// Starts trace sessions.
pub trait Tracer {
    type Trace: Trace;
    fn start(&mut self) -> Result<Self::Trace, Fault>;
}

/// A running session, stopped on drop.
pub trait Trace {
    fn ticks_per_second(&self) -> i64;
    /// The clock the event timestamps use.
    fn now(&self) -> i64;
    /// Moves the events received since the last call into `into` and returns the total number
    /// of events or buffers lost so far. Fails once the session is gone.
    fn drain(&mut self, into: &mut Vec<Event>) -> Result<u64, Fault>;
    /// Pids of the desktop compositor.
    fn compositors(&mut self) -> Vec<u32>;
}

struct Open<T> {
    trace: T,
    tracker: Tracker,
    ticks: u32,
}

pub struct FpsMonitor<T: Tracer> {
    tracer: T,
    open: Option<Open<T::Trace>>,
    events: Vec<Event>,
    retry_at: Option<Instant>,
    delay: Duration,
    fault: FpsState,
}

impl<T: Tracer> FpsMonitor<T> {
    pub fn new(tracer: T) -> Self {
        Self {
            tracer,
            open: None,
            events: Vec::new(),
            retry_at: None,
            delay: FIRST_RETRY,
            fault: FpsState::Failed,
        }
    }

    /// Stops the session. The backoff is kept.
    pub fn idle(&mut self) {
        self.open = None;
        self.events = Vec::new();
    }

    fn sample(&mut self) -> Result<FpsList, Fault> {
        if self.open.is_none() {
            let trace = self.tracer.start()?;
            self.open = Some(Open {
                tracker: Tracker::new(trace.ticks_per_second()),
                trace,
                ticks: 0,
            });
        }
        let open = self.open.as_mut().ok_or(Fault::Failed)?;
        if open.ticks.is_multiple_of(COMPOSITOR_EVERY) {
            open.tracker.ignore(open.trace.compositors());
        }
        self.events.clear();
        let lost = open.trace.drain(&mut self.events)?;
        // Before the events: what survived a loss is still good from here on.
        open.tracker.lost(lost);
        for &event in &self.events {
            open.tracker.handle(event);
        }
        open.ticks = open.ticks.wrapping_add(1);
        if open.ticks == HEALTHY_TICKS {
            self.delay = FIRST_RETRY;
        }
        Ok(open.tracker.report(open.trace.now()))
    }

    /// Call once per second while somebody is listening.
    pub fn tick(&mut self, now: Instant) -> FpsReport {
        let report = |state, processes| FpsReport { state, processes };
        if self.retry_at.is_some_and(|at| now < at) {
            return report(self.fault, FpsList::default());
        }
        match self.sample() {
            Ok(processes) => {
                self.retry_at = None;
                report(FpsState::Ok, processes)
            }
            Err(fault) => {
                self.idle();
                self.fault = match fault {
                    Fault::AccessDenied => FpsState::AccessDenied,
                    Fault::SessionLimit => FpsState::SessionLimit,
                    Fault::Failed => FpsState::Failed,
                };
                self.retry_at = Some(now + self.delay);
                self.delay = (self.delay * 2).min(MAX_RETRY);
                report(self.fault, FpsList::default())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::tracker::Api;
    use super::tracker::tests::{SECOND, present};
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Sim {
        starts: u32,
        stops: u32,
        fail_start: Option<Fault>,
        dead: bool,
        now: i64,
        lost: u64,
        queue: Vec<Event>,
    }

    #[derive(Clone, Default)]
    struct SimTracer(Rc<RefCell<Sim>>);
    struct SimTrace(Rc<RefCell<Sim>>);

    impl Tracer for SimTracer {
        type Trace = SimTrace;
        fn start(&mut self) -> Result<SimTrace, Fault> {
            let mut sim = self.0.borrow_mut();
            sim.starts += 1;
            match sim.fail_start {
                Some(fault) => Err(fault),
                None => Ok(SimTrace(self.0.clone())),
            }
        }
    }

    impl Drop for SimTrace {
        fn drop(&mut self) {
            self.0.borrow_mut().stops += 1;
        }
    }

    impl Trace for SimTrace {
        fn ticks_per_second(&self) -> i64 {
            SECOND
        }
        fn now(&self) -> i64 {
            self.0.borrow().now
        }
        fn drain(&mut self, into: &mut Vec<Event>) -> Result<u64, Fault> {
            let mut sim = self.0.borrow_mut();
            if sim.dead {
                return Err(Fault::Failed);
            }
            into.append(&mut sim.queue);
            Ok(sim.lost)
        }
        fn compositors(&mut self) -> Vec<u32> {
            vec![4]
        }
    }

    fn setup() -> (FpsMonitor<SimTracer>, SimTracer, Instant) {
        let tracer = SimTracer::default();
        (FpsMonitor::new(tracer.clone()), tracer, Instant::now())
    }

    /// One second of presents of `pid` at 100 FPS.
    fn second_of(tracer: &SimTracer, pid: u32) {
        let mut sim = tracer.0.borrow_mut();
        for _ in 0..100 {
            sim.now += SECOND / 100;
            let now = sim.now;
            sim.queue.push(present(Api::Dxgi, pid, 1, now));
        }
    }

    #[test]
    fn reports_processes_but_not_the_compositor() {
        let (mut monitor, tracer, start) = setup();
        second_of(&tracer, 4);
        second_of(&tracer, 10);
        let report = monitor.tick(start);
        assert_eq!(report.state, FpsState::Ok);
        let pids: Vec<u32> = report.processes.as_slice().iter().map(|p| p.pid).collect();
        assert_eq!(pids, [10]);
    }

    #[test]
    fn idle_stops_the_session_and_forgets() {
        let (mut monitor, tracer, start) = setup();
        second_of(&tracer, 10);
        monitor.tick(start);
        monitor.idle();
        assert_eq!(tracer.0.borrow().stops, 1);
        assert!(monitor.tick(start).processes.as_slice().is_empty());
        assert_eq!(tracer.0.borrow().starts, 2);
    }

    #[test]
    fn faults_are_told_apart_and_back_off() {
        for (fault, state) in [
            (Fault::AccessDenied, FpsState::AccessDenied),
            (Fault::SessionLimit, FpsState::SessionLimit),
            (Fault::Failed, FpsState::Failed),
        ] {
            let (mut monitor, tracer, start) = setup();
            tracer.0.borrow_mut().fail_start = Some(fault);
            let mut attempts = Vec::new();
            for s in 0..100 {
                let before = tracer.0.borrow().starts;
                assert_eq!(monitor.tick(start + Duration::from_secs(s)).state, state);
                if tracer.0.borrow().starts != before {
                    attempts.push(s);
                }
            }
            assert_eq!(attempts, [0, 5, 15, 35, 75]);
        }
    }

    #[test]
    fn a_session_that_dies_is_stopped_and_restarted_later() {
        let (mut monitor, tracer, start) = setup();
        monitor.tick(start);
        tracer.0.borrow_mut().dead = true;
        assert_eq!(monitor.tick(start).state, FpsState::Failed);
        assert_eq!(tracer.0.borrow().stops, 1);
        tracer.0.borrow_mut().dead = false;
        let later = monitor.tick(start + Duration::from_secs(5));
        assert_eq!(later.state, FpsState::Ok);
    }

    #[test]
    fn lost_events_reset_the_statistics() {
        let (mut monitor, tracer, start) = setup();
        second_of(&tracer, 10);
        assert_eq!(monitor.tick(start).processes.as_slice().len(), 1);
        tracer.0.borrow_mut().lost = 3;
        assert!(monitor.tick(start).processes.as_slice().is_empty());
    }

    /// The CPU readings do not depend on the session.
    #[test]
    fn a_dead_session_does_not_touch_cpu_readings() {
        use crate::cpu::Supported;
        use crate::monitor::{Driver, Fault as CpuFault, Monitor, Session};
        struct NoCpu;
        struct Never;
        impl Session for Never {
            fn read_tctl(&mut self) -> Result<Option<u32>, CpuFault> {
                Err(CpuFault::Failed)
            }
            fn read_package_thermal(&mut self) -> Result<(u64, u64), CpuFault> {
                Err(CpuFault::Failed)
            }
            fn read_power_unit(&mut self) -> Result<u64, CpuFault> {
                Err(CpuFault::Failed)
            }
            fn read_package_energy(&mut self) -> Result<u32, CpuFault> {
                Err(CpuFault::Failed)
            }
        }
        impl Driver for NoCpu {
            type Session = Never;
            fn open(&mut self, _: Supported) -> Result<Never, CpuFault> {
                Ok(Never)
            }
        }
        // An unsupported CPU still gets FPS.
        let mut cpu = Monitor::new(NoCpu, None);
        let (mut fps, tracer, start) = setup();
        second_of(&tracer, 10);
        assert_eq!(fps.tick(start).state, FpsState::Ok);
        assert_eq!(
            cpu.tick(start, 0).state,
            sidedeck_sensors_ipc::State::UnsupportedCpu
        );
    }
}
