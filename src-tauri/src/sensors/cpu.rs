//! Native CPU reader: total and per-thread load from the kernel's cumulative processor times
//! and the current clock from the performance counters. Temperature and power need a driver
//! and are therefore left to LibreHardwareMonitor or Afterburner.

use super::perf::{self, ClockQuery};
use super::{Core, Cpu};

/// Cumulative processor times in 100 ns units. `kernel` includes `idle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

/// Load in percent between two readings, or `None` when no time elapsed (or the counters went
/// backwards, which means the readings are not comparable).
pub fn load_between(prev: &CpuTimes, cur: &CpuTimes) -> Option<f32> {
    let busy_total = |t: &CpuTimes| t.kernel.checked_add(t.user);
    let total = busy_total(cur)?.checked_sub(busy_total(prev)?)?;
    let idle = cur.idle.checked_sub(prev.idle)?;
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle);
    Some((busy as f64 * 100.0 / total as f64) as f32)
}

/// Total load of all threads, weighting each by the time it covered.
pub fn total_load(prev: &[CpuTimes], cur: &[CpuTimes]) -> Option<f32> {
    let (mut total, mut idle) = (0u64, 0u64);
    for (p, c) in prev.iter().zip(cur) {
        total += (c.kernel + c.user).checked_sub(p.kernel + p.user)?;
        idle += c.idle.checked_sub(p.idle)?;
    }
    if total == 0 {
        return None;
    }
    Some((total.saturating_sub(idle) as f64 * 100.0 / total as f64) as f32)
}

/// Holds the previous reading so each tick only costs two cheap calls.
#[derive(Default)]
pub struct CpuReader {
    prev: Option<Vec<CpuTimes>>,
    clock: Option<ClockQuery>,
    /// Counters could not be opened; do not retry every second.
    clock_failed: bool,
}

impl CpuReader {
    /// Reads load and clock. The first call has nothing to compare with and reports no load.
    pub fn read(&mut self) -> Option<Cpu> {
        if self.clock.is_none() && !self.clock_failed {
            self.clock = ClockQuery::open();
            self.clock_failed = self.clock.is_none();
        }
        let times = perf::processor_times();
        let mut cpu = Cpu {
            clock: self.clock.as_ref().and_then(ClockQuery::clock_mhz),
            ..Cpu::default()
        };
        if let Some(cur) = &times
            && let Some(prev) = self.prev.as_ref().filter(|p| p.len() == cur.len())
        {
            cpu.load = total_load(prev, cur);
            cpu.cores = prev
                .iter()
                .zip(cur)
                .map(|(p, c)| Core {
                    load: load_between(p, c),
                    ..Core::default()
                })
                .collect();
        }
        self.prev = times;
        (cpu.load.is_some() || cpu.clock.is_some()).then_some(cpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(idle: u64, kernel: u64, user: u64) -> CpuTimes {
        CpuTimes { idle, kernel, user }
    }

    #[test]
    fn load_is_busy_share_of_the_interval() {
        // Interval: 1000 total ticks (kernel 700 incl. idle 600, user 300), 400 busy.
        let load = load_between(&t(100, 200, 100), &t(700, 900, 400)).unwrap();
        assert!((load - 40.0).abs() < 1e-4, "{load}");
    }

    #[test]
    fn fully_idle_and_fully_busy() {
        assert_eq!(load_between(&t(0, 0, 0), &t(500, 500, 0)), Some(0.0));
        assert_eq!(load_between(&t(0, 0, 0), &t(0, 0, 500)), Some(100.0));
    }

    #[test]
    fn no_elapsed_time_or_going_backwards_has_no_load() {
        assert_eq!(load_between(&t(5, 10, 10), &t(5, 10, 10)), None);
        assert_eq!(load_between(&t(500, 600, 600), &t(100, 200, 200)), None);
    }

    #[test]
    fn idle_larger_than_total_is_clamped() {
        assert_eq!(load_between(&t(0, 0, 0), &t(200, 100, 0)), Some(0.0));
    }

    #[test]
    fn total_load_weights_all_threads() {
        let prev = [t(0, 0, 0), t(0, 0, 0)];
        // Thread 0 fully busy for 1000, thread 1 fully idle for 1000 -> 50 %.
        let cur = [t(0, 0, 1000), t(1000, 1000, 0)];
        assert_eq!(total_load(&prev, &cur), Some(50.0));
        assert_eq!(total_load(&prev, &prev), None);
    }
}
