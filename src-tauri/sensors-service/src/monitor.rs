//! What to read and when, with the hardware behind a trait. One [`Monitor::tick`] per second
//! while somebody is listening.

use crate::cpu::{self, Supported};
use sidedeck_sensors_ipc::{Frame, State};
use std::time::{Duration, Instant};

/// Why the driver cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// PawnIO is not installed or its library is not trusted.
    Missing,
    Failed,
}

/// Opens the driver and loads the read-only module of the CPU's vendor.
pub trait Driver {
    type Session: Session;
    fn open(&mut self, cpu: Supported) -> Result<Self::Session, Fault>;
}

/// An open driver handle, closed on drop. Reads only, and no register can be chosen.
pub trait Session {
    /// AMD: the Tctl register, read under the PCI mutex; `None` when the mutex was not obtained.
    fn read_tctl(&mut self) -> Result<Option<u32>, Fault>;
    /// Intel: `IA32_PACKAGE_THERM_STATUS` and `MSR_TEMPERATURE_TARGET`.
    fn read_package_thermal(&mut self) -> Result<(u64, u64), Fault>;
    fn read_power_unit(&mut self) -> Result<u64, Fault>;
    fn read_package_energy(&mut self) -> Result<u32, Fault>;
}

const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(300);
/// A register read takes microseconds; anything this slow is treated as a fault.
const MAX_READ: Duration = Duration::from_millis(500);
/// Older energy readings (suspend, stall) are only used as a new baseline.
const MAX_ENERGY_GAP: Duration = Duration::from_secs(10);
/// The energy counter standing still this many ticks in a row is a fault.
const MAX_STUCK: u32 = 5;
/// No client Core CPU draws this much: more means the Intel reading is wrong.
const MAX_INTEL_WATTS: f32 = 1000.0;

struct Open<S> {
    session: S,
    unit_joules: f64,
    energy: Option<(u32, Instant)>,
    stuck: u32,
}

pub struct Monitor<D: Driver> {
    driver: D,
    cpu: Option<Supported>,
    open: Option<Open<D::Session>>,
    retry_at: Option<Instant>,
    delay: Duration,
    fault: State,
}

fn timed<T>(read: impl FnOnce() -> Result<T, Fault>) -> Result<T, Fault> {
    let start = Instant::now();
    let value = read()?;
    if start.elapsed() > MAX_READ {
        return Err(Fault::Failed);
    }
    Ok(value)
}

impl<D: Driver> Monitor<D> {
    pub fn new(driver: D, cpu: Option<Supported>) -> Self {
        Self {
            driver,
            cpu,
            open: None,
            retry_at: None,
            delay: FIRST_RETRY,
            fault: State::DriverError,
        }
    }

    /// Closes the driver handle. The backoff is kept.
    pub fn idle(&mut self) {
        self.open = None;
    }

    fn sample(
        &mut self,
        cpu: Supported,
        now: Instant,
    ) -> Result<(Option<f32>, Option<f32>), Fault> {
        if self.open.is_none() {
            let mut session = self.driver.open(cpu)?;
            let unit = timed(|| session.read_power_unit())?;
            self.open = Some(Open {
                unit_joules: cpu::energy_unit_joules(unit).ok_or(Fault::Failed)?,
                session,
                energy: None,
                stuck: 0,
            });
        }
        let open = self.open.as_mut().ok_or(Fault::Failed)?;

        let temp = match cpu {
            Supported::Amd { tctl_offset } => match timed(|| open.session.read_tctl())? {
                Some(0 | u32::MAX) => return Err(Fault::Failed),
                Some(raw) => Some(cpu::tctl_celsius(raw) - tctl_offset),
                None => None,
            },
            Supported::Intel { readout_mask } => {
                let (status, target) = timed(|| open.session.read_package_thermal())?;
                cpu::package_celsius(status, target, readout_mask)
            }
        };

        let energy = timed(|| open.session.read_package_energy())?;
        let mut power = None;
        if let Some((previous, at)) = open.energy {
            let elapsed = now.saturating_duration_since(at);
            if elapsed <= MAX_ENERGY_GAP {
                power = cpu::watts(previous, energy, open.unit_joules, elapsed.as_secs_f64())
                    .filter(|&watts| {
                        !matches!(cpu, Supported::Intel { .. }) || watts <= MAX_INTEL_WATTS
                    });
                open.stuck = if previous == energy {
                    open.stuck + 1
                } else {
                    0
                };
                if open.stuck >= MAX_STUCK {
                    return Err(Fault::Failed);
                }
            }
        }
        open.energy = Some((energy, now));
        Ok((temp, power))
    }

    pub fn tick(&mut self, now: Instant, timestamp_ms: u64) -> Frame {
        let frame = |state, temp, power| Frame {
            state,
            temp,
            power,
            timestamp_ms,
            fps: None,
        };
        let Some(cpu) = self.cpu else {
            return frame(State::UnsupportedCpu, None, None);
        };
        if self.retry_at.is_some_and(|at| now < at) {
            return frame(self.fault, None, None);
        }
        match self.sample(cpu, now) {
            Ok((temp, power)) => {
                self.retry_at = None;
                self.delay = FIRST_RETRY;
                frame(State::Ok, temp, power)
            }
            Err(fault) => {
                // Closes the handle; no retry until the delay passes.
                self.open = None;
                self.fault = match fault {
                    Fault::Missing => State::PawnIoMissing,
                    Fault::Failed => State::DriverError,
                };
                self.retry_at = Some(now + self.delay);
                self.delay = (self.delay * 2).min(MAX_RETRY);
                frame(self.fault, None, None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Sim {
        opens: u32,
        closes: u32,
        fail_open: Option<Fault>,
        fail_read: bool,
        busy: bool,
        tctl: u32,
        thermal: (u64, u64),
        opened_for: Option<Supported>,
        energy: u32,
        step: u32,
        unit: Option<u64>,
    }

    #[derive(Clone, Default)]
    struct SimDriver(Rc<RefCell<Sim>>);
    struct SimSession(Rc<RefCell<Sim>>);

    impl Driver for SimDriver {
        type Session = SimSession;
        fn open(&mut self, cpu: Supported) -> Result<SimSession, Fault> {
            let mut sim = self.0.borrow_mut();
            sim.opens += 1;
            sim.opened_for = Some(cpu);
            match sim.fail_open {
                Some(fault) => Err(fault),
                None => Ok(SimSession(self.0.clone())),
            }
        }
    }

    impl Drop for SimSession {
        fn drop(&mut self) {
            self.0.borrow_mut().closes += 1;
        }
    }

    impl Session for SimSession {
        fn read_tctl(&mut self) -> Result<Option<u32>, Fault> {
            let sim = self.0.borrow();
            if sim.fail_read {
                return Err(Fault::Failed);
            }
            Ok((!sim.busy).then_some(sim.tctl))
        }
        fn read_package_thermal(&mut self) -> Result<(u64, u64), Fault> {
            let sim = self.0.borrow();
            if sim.fail_read {
                return Err(Fault::Failed);
            }
            Ok(sim.thermal)
        }
        fn read_power_unit(&mut self) -> Result<u64, Fault> {
            Ok(self.0.borrow().unit.unwrap_or(0x000A_1003))
        }
        fn read_package_energy(&mut self) -> Result<u32, Fault> {
            let mut sim = self.0.borrow_mut();
            sim.energy = sim.energy.wrapping_add(sim.step);
            Ok(sim.energy)
        }
    }

    fn setup() -> (Monitor<SimDriver>, SimDriver, Instant) {
        let driver = SimDriver::default();
        {
            let mut sim = driver.0.borrow_mut();
            sim.tctl = 404 << 21;
            sim.step = 65 * 65536;
        }
        let cpu = Some(Supported::Amd { tctl_offset: 10.0 });
        (Monitor::new(driver.clone(), cpu), driver, Instant::now())
    }

    const INTEL: Supported = Supported::Intel { readout_mask: 0x7F };

    /// 45 degrees below a TjMax of 100, and 65 W.
    fn setup_intel() -> (Monitor<SimDriver>, SimDriver, Instant) {
        let driver = SimDriver::default();
        {
            let mut sim = driver.0.borrow_mut();
            sim.thermal = (0x8000_0000 | (45 << 16), 100 << 16);
            sim.unit = Some(0x000A_0E03);
            sim.step = 65 << 14;
        }
        let monitor = Monitor::new(driver.clone(), Some(INTEL));
        (monitor, driver, Instant::now())
    }

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn reads_temperature_and_power() {
        let (mut monitor, driver, start) = setup();
        let first = monitor.tick(start, 1);
        assert_eq!(
            (first.state, first.temp, first.power),
            (State::Ok, Some(40.5), None)
        );
        let second = monitor.tick(at(start, 1), 2);
        assert_eq!(second.power, Some(65.0));
        assert_eq!(driver.0.borrow().opens, 1);
    }

    #[test]
    fn unsupported_cpu_never_touches_the_driver() {
        let driver = SimDriver::default();
        let mut monitor = Monitor::new(driver.clone(), None);
        for s in 0..10 {
            let frame = monitor.tick(at(Instant::now(), s), 0);
            assert_eq!(frame.state, State::UnsupportedCpu);
        }
        assert_eq!(driver.0.borrow().opens, 0);
    }

    #[test]
    fn faults_close_the_handle_and_back_off_with_a_cap() {
        let (mut monitor, driver, start) = setup();
        driver.0.borrow_mut().fail_read = true;
        let mut attempts = Vec::new();
        for s in 0..1500 {
            let before = driver.0.borrow().opens;
            assert_eq!(monitor.tick(at(start, s), 0).state, State::DriverError);
            if driver.0.borrow().opens != before {
                attempts.push(s);
            }
        }
        assert_eq!(attempts, [0, 5, 15, 35, 75, 155, 315, 615, 915, 1215]);
        let sim = driver.0.borrow();
        assert_eq!(sim.opens, sim.closes);
    }

    #[test]
    fn missing_pawnio_is_reported_and_recovers() {
        let (mut monitor, driver, start) = setup();
        driver.0.borrow_mut().fail_open = Some(Fault::Missing);
        assert_eq!(monitor.tick(start, 0).state, State::PawnIoMissing);
        driver.0.borrow_mut().fail_open = None;
        assert_eq!(monitor.tick(at(start, 1), 0).state, State::PawnIoMissing);
        assert_eq!(monitor.tick(at(start, 5), 0).state, State::Ok);
    }

    #[test]
    fn idle_closes_the_handle_and_drops_the_baseline() {
        let (mut monitor, driver, start) = setup();
        monitor.tick(start, 0);
        monitor.idle();
        assert_eq!(driver.0.borrow().closes, 1);
        assert_eq!(monitor.tick(at(start, 1), 0).power, None);
        assert_eq!(driver.0.borrow().opens, 2);
    }

    #[test]
    fn busy_mutex_skips_only_the_temperature() {
        let (mut monitor, driver, start) = setup();
        monitor.tick(start, 0);
        driver.0.borrow_mut().busy = true;
        let frame = monitor.tick(at(start, 1), 0);
        assert_eq!(
            (frame.state, frame.temp, frame.power),
            (State::Ok, None, Some(65.0))
        );
    }

    #[test]
    fn a_long_gap_and_a_stuck_counter() {
        let (mut monitor, driver, start) = setup();
        monitor.tick(start, 0);
        assert_eq!(monitor.tick(at(start, 60), 0).power, None);
        driver.0.borrow_mut().step = 0;
        for s in 61..65 {
            assert_eq!(monitor.tick(at(start, s), 0).state, State::Ok);
        }
        assert_eq!(monitor.tick(at(start, 65), 0).state, State::DriverError);
    }

    #[test]
    fn impossible_register_values_are_faults() {
        for raw in [0, u32::MAX] {
            let (mut monitor, driver, start) = setup();
            driver.0.borrow_mut().tctl = raw;
            assert_eq!(monitor.tick(start, 0).state, State::DriverError);
        }
    }

    #[test]
    fn reads_an_intel_package() {
        let (mut monitor, driver, start) = setup_intel();
        let first = monitor.tick(start, 1);
        assert_eq!(
            (first.state, first.temp, first.power),
            (State::Ok, Some(55.0), None)
        );
        assert_eq!(monitor.tick(at(start, 1), 2).power, Some(65.0));
        assert_eq!(driver.0.borrow().opened_for, Some(INTEL));
    }

    #[test]
    fn intel_values_that_make_no_sense_are_not_sent() {
        let (mut monitor, driver, start) = setup_intel();
        monitor.tick(start, 0);
        {
            let mut sim = driver.0.borrow_mut();
            sim.thermal.0 = 45 << 16;
            sim.step = 2000 << 14;
        }
        let frame = monitor.tick(at(start, 1), 0);
        assert_eq!(
            (frame.state, frame.temp, frame.power),
            (State::Ok, None, None)
        );
    }

    #[test]
    fn a_failed_intel_read_or_a_zero_unit_gives_no_values() {
        for break_it in [
            |sim: &mut Sim| sim.fail_read = true,
            |sim: &mut Sim| sim.unit = Some(0),
        ] {
            let (mut monitor, driver, start) = setup_intel();
            break_it(&mut driver.0.borrow_mut());
            let frame = monitor.tick(start, 0);
            assert_eq!(
                (frame.state, frame.temp, frame.power),
                (State::DriverError, None, None)
            );
            let sim = driver.0.borrow();
            assert_eq!(sim.opens, sim.closes);
        }
    }
}
