//! Decisions of the vendor-neutral GPU reader: which adapter to read, and what the raw numbers
//! Windows returns mean. Pure; the calls are in [`super::wddm`].

use std::cmp::Reverse;

const BYTES_PER_MB: f64 = 1024.0 * 1024.0;
pub const VENDOR_NVIDIA: u32 = 0x10DE;
/// Below this much dedicated memory the adapter is treated as integrated: what it has of its own
/// is only a small carve-out of system RAM and most of its memory is shared.
const INTEGRATED_BELOW: u64 = 1024 * 1024 * 1024;

/// What Windows says about one graphics adapter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdapterInfo {
    pub name: String,
    pub vendor_id: u32,
    /// Locally unique id; identifies the adapter until the driver is restarted.
    pub luid: u64,
    /// Bytes of its own memory.
    pub dedicated_memory: u64,
    /// Bytes of system memory it may borrow.
    pub shared_memory: u64,
    /// Rendered by the CPU, such as the Microsoft Basic Render Driver.
    pub software: bool,
    /// A remote desktop adapter.
    pub remote: bool,
    /// A virtual display (indirect display driver).
    pub indirect_display: bool,
    /// The host's GPU as seen from inside a virtual machine.
    pub paravirtualized: bool,
    /// The power-saving or the fast GPU of a laptop with both; often neither is set on desktops.
    pub hybrid_integrated: bool,
    pub hybrid_discrete: bool,
}

impl AdapterInfo {
    fn is_physical(&self) -> bool {
        !(self.software || self.remote || self.indirect_display || self.paravirtualized)
    }
}

/// The adapter to read: a physical one, the discrete before the integrated, then the one with the
/// most memory of its own. Deterministic whatever the order of the list, so it does not jump
/// between equal adapters.
pub fn pick(adapters: &[AdapterInfo]) -> Option<usize> {
    adapters
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_physical())
        .max_by_key(|(_, a)| {
            let rank = match (a.hybrid_discrete, a.hybrid_integrated) {
                (true, false) => 2,
                (false, true) => 0,
                _ => 1,
            };
            (rank, a.dedicated_memory, Reverse(a.luid))
        })
        .map(|(index, _)| index)
}

/// Bytes of GPU memory in use, by where they live.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryUse {
    pub dedicated: u64,
    pub shared: u64,
}

/// `(used, total)` VRAM in MB. A discrete GPU reports its dedicated memory, as NVML does. An
/// integrated one (under 1 GiB of its own) reports dedicated plus shared, because the carve-out
/// alone would look full while the GPU still has gigabytes to use.
pub fn vram(adapter: &AdapterInfo, used: Option<MemoryUse>) -> (Option<f32>, Option<f32>) {
    let integrated = adapter.dedicated_memory < INTEGRATED_BELOW;
    let shared = |bytes: u64| if integrated { bytes } else { 0 };
    let mb = |bytes: u64| (bytes as f64 / BYTES_PER_MB) as f32;
    let total = adapter
        .dedicated_memory
        .saturating_add(shared(adapter.shared_memory));
    (
        used.map(|u| mb(u.dedicated.saturating_add(shared(u.shared)))),
        (total > 0).then_some(mb(total)),
    )
}

/// Degrees Celsius from tenths of a degree. `max` is the driver's damage limit, 0 when unknown.
pub fn temperature(deci_celsius: u32, max: u32) -> Option<f32> {
    // Nothing above this is a temperature, whatever the driver claims as its limit.
    const IMPLAUSIBLE: u32 = 1500;
    let limit = if max == 0 {
        IMPLAUSIBLE
    } else {
        max.min(IMPLAUSIBLE)
    };
    (deci_celsius > 0 && deci_celsius <= limit).then_some(deci_celsius as f32 / 10.0)
}

/// A reading may pass the driver's stated maximum by a quarter (boost clocks, fan overshoot);
/// further out it is not a reading.
fn within(value: u64, max: u64) -> bool {
    max == 0 || value <= max.saturating_add(max / 4)
}

/// MHz from hertz. `max` is the driver's highest clock (overclocked), 0 when unknown.
pub fn megahertz(hertz: u64, max: u64) -> Option<f32> {
    (hertz > 0 && within(hertz, max)).then_some((hertz as f64 / 1e6) as f32)
}

/// Fan speed; `rpm` is `None` when the query failed. `max` is the fan's top speed, 0 when unknown.
/// A driver that states it does report the fan, so 0 is then a stopped fan (zero-rpm mode);
/// without it, 0 is what drivers lacking the reading return.
pub fn fan_rpm(rpm: Option<u32>, max: u32) -> Option<f32> {
    rpm.filter(|&rpm| (rpm > 0 || max > 0) && within(rpm.into(), max.into()))
        .map(|rpm| rpm as f32)
}

/// Load in percent: the busiest engine over the interval, which is the figure Task Manager shows.
/// `prev` and `cur` are each engine's cumulative running time and `elapsed` the time between
/// them, all in 100 ns units. Engines run in parallel, so they are never added up.
pub fn busiest_engine(prev: &[Option<i64>], cur: &[Option<i64>], elapsed: u64) -> Option<f32> {
    if elapsed == 0 || prev.len() != cur.len() {
        return None;
    }
    prev.iter()
        .zip(cur)
        .filter_map(|(p, c)| (*c)?.checked_sub((*p)?).filter(|run| *run >= 0))
        .max()
        .map(|run| (run as f64 * 100.0 / elapsed as f64).min(100.0) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn gpu(name: &str, luid: u64, dedicated_memory: u64) -> AdapterInfo {
        AdapterInfo {
            name: name.into(),
            luid,
            dedicated_memory,
            ..AdapterInfo::default()
        }
    }

    fn picked(adapters: &[AdapterInfo]) -> Option<&str> {
        pick(adapters).map(|i| adapters[i].name.as_str())
    }

    #[test]
    fn software_remote_and_virtual_adapters_are_never_read() {
        let big = |f: fn(&mut AdapterInfo)| {
            let mut a = gpu("virtual", 1, 64 * GIB);
            f(&mut a);
            a
        };
        let fakes = [
            big(|a| a.software = true),
            big(|a| a.remote = true),
            big(|a| a.indirect_display = true),
            big(|a| a.paravirtualized = true),
        ];
        assert_eq!(picked(&fakes), None);
        assert_eq!(picked(&[]), None);
        let mut all = fakes.to_vec();
        all.push(gpu("real", 2, 128 * 1024 * 1024));
        assert_eq!(picked(&all), Some("real"));
    }

    #[test]
    fn the_discrete_gpu_wins_over_the_integrated_one() {
        let desktop = [gpu("apu", 1, GIB / 2), gpu("card", 2, 8 * GIB)];
        assert_eq!(picked(&desktop), Some("card"));
        // A laptop whose integrated GPU has a larger carve-out than the discrete one's memory.
        let mut integrated = gpu("apu", 1, 8 * GIB);
        integrated.hybrid_integrated = true;
        let mut discrete = gpu("card", 2, 4 * GIB);
        discrete.hybrid_discrete = true;
        assert_eq!(picked(&[integrated, discrete]), Some("card"));
    }

    #[test]
    fn equal_adapters_give_the_same_choice_in_any_order() {
        let (a, b) = (gpu("a", 10, 8 * GIB), gpu("b", 20, 8 * GIB));
        assert_eq!(picked(&[a.clone(), b.clone()]), Some("a"));
        assert_eq!(picked(&[b, a]), Some("a"));
    }

    #[test]
    fn a_discrete_gpu_counts_dedicated_memory_only() {
        let mut card = gpu("card", 1, 8 * GIB);
        card.shared_memory = 16 * GIB;
        let used = MemoryUse {
            dedicated: GIB,
            shared: GIB / 2,
        };
        assert_eq!(vram(&card, Some(used)), (Some(1024.0), Some(8192.0)));
        assert_eq!(vram(&card, None), (None, Some(8192.0)));
    }

    #[test]
    fn an_integrated_gpu_counts_shared_memory_too() {
        let mut igpu = gpu("igpu", 1, GIB / 8);
        igpu.shared_memory = 8 * GIB;
        let used = MemoryUse {
            dedicated: GIB / 16,
            shared: GIB,
        };
        assert_eq!(vram(&igpu, Some(used)), (Some(1088.0), Some(8320.0)));
        assert_eq!(vram(&gpu("none", 1, 0), None), (None, None));
    }

    #[test]
    fn missing_and_impossible_values_are_unavailable() {
        assert_eq!(temperature(455, 1000), Some(45.5));
        assert_eq!(temperature(0, 1000), None);
        assert_eq!(temperature(1001, 1000), None);
        assert_eq!(temperature(455, 0), Some(45.5));
        assert_eq!(temperature(u32::MAX, u32::MAX), None);
        assert_eq!(megahertz(1_905_000_000, 2_100_000_000), Some(1905.0));
        assert_eq!(megahertz(0, 2_100_000_000), None);
        assert_eq!(megahertz(2_200_000_000, 2_100_000_000), Some(2200.0));
        assert_eq!(megahertz(3_000_000_000, 2_100_000_000), None);
        assert_eq!(megahertz(210_000_000, 0), Some(210.0));
        assert_eq!(fan_rpm(Some(1500), 3000), Some(1500.0));
        assert_eq!(fan_rpm(Some(3100), 3000), Some(3100.0));
        assert_eq!(fan_rpm(Some(65535), 3000), None);
        assert_eq!(fan_rpm(Some(900), 0), Some(900.0));
    }

    #[test]
    fn a_stopped_fan_is_zero_only_when_the_driver_reports_the_fan() {
        assert_eq!(fan_rpm(Some(0), 3000), Some(0.0));
        assert_eq!(fan_rpm(Some(0), 0), None);
        // A failed query is not a stopped fan.
        assert_eq!(fan_rpm(None, 3000), None);
    }

    #[test]
    fn load_is_the_busiest_engine_not_the_sum() {
        let prev = [Some(0), Some(100), Some(0)];
        let cur = [Some(3_000_000), Some(6_000_100), Some(5_000_000)];
        assert_eq!(busiest_engine(&prev, &cur, 10_000_000), Some(60.0));
    }

    #[test]
    fn load_needs_two_comparable_readings() {
        assert_eq!(busiest_engine(&[Some(0)], &[Some(5)], 0), None);
        assert_eq!(busiest_engine(&[], &[Some(5)], 10), None);
        assert_eq!(busiest_engine(&[None], &[Some(5)], 10), None);
        // A counter that went backwards (driver reset) is skipped, the others still count.
        assert_eq!(busiest_engine(&[Some(9)], &[Some(1)], 10), None);
        assert_eq!(
            busiest_engine(&[Some(9), Some(0)], &[Some(1), Some(5)], 10),
            Some(50.0)
        );
        // Timer jitter cannot push it past 100.
        assert_eq!(busiest_engine(&[Some(0)], &[Some(11)], 10), Some(100.0));
    }
}
