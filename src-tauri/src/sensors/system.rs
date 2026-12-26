//! System readings that need no driver, no admin rights and no other program: disk throughput,
//! free space of the fixed drives, network throughput and the PC uptime. Everything is sampled
//! by the same 1 Hz loop as the other sensors; free space is refreshed every [`DISK_REFRESH_SECS`]
//! seconds by its own thread, because a sleeping disk can block that call.

use super::winsys;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The drive thread refreshes the free space every this many seconds.
const DISK_REFRESH_SECS: u32 = 15;
const BYTES_PER_MB: f64 = 1_000_000.0;
const BYTES_PER_GB: f64 = 1_073_741_824.0;
const MS_PER_HOUR: f64 = 3_600_000.0;

/// What the panel can show about the PC itself. Missing values are `null`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct System {
    /// Read throughput of all physical disks, MB/s.
    pub disk_read: Option<f32>,
    /// Write throughput of all physical disks, MB/s.
    pub disk_write: Option<f32>,
    /// Download speed, summed over the active physical network adapters, Mbit/s.
    pub net_down: Option<f32>,
    /// Upload speed, Mbit/s.
    pub net_up: Option<f32>,
    /// Time since the PC booted, in hours.
    pub uptime_hours: Option<f32>,
    /// The fixed drives, system drive first.
    pub disks: Vec<Disk>,
}

/// One fixed drive.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    /// Drive letter with a colon, such as `C:`.
    pub drive: String,
    pub free_gb: f32,
    pub total_gb: f32,
    /// Windows is installed on this drive.
    pub system: bool,
}

impl Disk {
    /// Used space in percent.
    pub fn used_pct(&self) -> f32 {
        if self.total_gb > 0.0 {
            ((self.total_gb - self.free_gb) / self.total_gb * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        }
    }
}

/// Megabits per second between two octet counters. `None` when no time passed or the counter
/// went backwards (adapter reset or removed).
pub fn mbps(prev: u64, cur: u64, secs: f64) -> Option<f32> {
    let bytes = cur.checked_sub(prev)?;
    (secs > 0.0).then_some((bytes as f64 * 8.0 / secs / 1_000_000.0) as f32)
}

/// Bits of `MIB_IF_ROW2.InterfaceAndOperStatusFlags`.
pub const FLAG_HARDWARE: u8 = 0b001;
pub const FLAG_FILTER: u8 = 0b010;
pub const FLAG_CONNECTOR_PRESENT: u8 = 0b100;

/// Whether an adapter counts for the network speed: up, real hardware with a connector, not an
/// NDIS filter module, and Ethernet or Wi-Fi. Virtual switches, VPN tunnels, the loopback and
/// the filter modules layered on a NIC (WFP, QoS Packet Scheduler, Npcap) all repeat the same
/// traffic and would multiply the speed.
pub fn counts_for_network(if_type: u32, flags: u8, up: bool) -> bool {
    use windows::Win32::NetworkManagement::IpHelper::{IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211};
    up && flags & FLAG_HARDWARE != 0
        && flags & FLAG_FILTER == 0
        && flags & FLAG_CONNECTOR_PRESENT != 0
        && matches!(if_type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
}

/// Cumulative octets of one adapter, keyed by its interface LUID.
pub type Octets = (u64, u64, u64);

/// Bytes `(received, sent)` moved since the previous sample, summed per adapter. Adapters
/// without a previous sample (just came up) and counters that went backwards are skipped, so a
/// new adapter's lifetime total never shows up as one huge spike.
pub fn net_delta(prev: &HashMap<u64, (u64, u64)>, cur: &[Octets]) -> (u64, u64) {
    let (mut received, mut sent) = (0u64, 0u64);
    for &(luid, rx, tx) in cur {
        let Some(&(prev_rx, prev_tx)) = prev.get(&luid) else {
            continue;
        };
        if let (Some(dr), Some(ds)) = (rx.checked_sub(prev_rx), tx.checked_sub(prev_tx)) {
            received = received.saturating_add(dr);
            sent = sent.saturating_add(ds);
        }
    }
    (received, sent)
}

/// Letters of the drives set in a `GetLogicalDrives` mask.
pub fn drive_letters(mask: u32) -> Vec<char> {
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, c)| c)
        .collect()
}

pub fn uptime_hours(millis: u64) -> f32 {
    (millis as f64 / MS_PER_HOUR) as f32
}

pub fn gb(bytes: u64) -> f32 {
    (bytes as f64 / BYTES_PER_GB) as f32
}

/// Network counters of every counted adapter and when they were read.
struct NetSample {
    at: Instant,
    adapters: HashMap<u64, (u64, u64)>,
}

/// Keeps what is needed between ticks: the previous network counters, the open performance
/// query, and the drive list that a background thread refreshes.
#[derive(Default)]
pub struct SystemReader {
    net: Option<NetSample>,
    disk_query: Option<winsys::DiskQuery>,
    /// The counters could not be opened; do not retry every second.
    disk_query_failed: bool,
    disks: Arc<Mutex<Vec<Disk>>>,
    stop: Arc<AtomicBool>,
    drive_thread_started: bool,
}

impl Drop for SystemReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl SystemReader {
    /// Starts the thread that scans the fixed drives. `GetDiskFreeSpaceExW` can block for many
    /// seconds on a spun-down or failing disk, which must never stall the shared 1 Hz sampler,
    /// so the sampler only copies the last result.
    fn start_drive_thread(&mut self) {
        self.drive_thread_started = true;
        let (disks, stop) = (self.disks.clone(), self.stop.clone());
        let spawned = std::thread::Builder::new()
            .name("sidedeck-drives".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let scan = winsys::fixed_drives();
                    *disks.lock().unwrap_or_else(PoisonError::into_inner) = scan;
                    for _ in 0..DISK_REFRESH_SECS {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("sidedeck: cannot start the drive thread: {e}");
        }
    }

    /// One reading. The first call reports no rates (they need two samples).
    pub fn read(&mut self) -> System {
        if !self.drive_thread_started {
            self.start_drive_thread();
        }
        // The tick that opens the query only primes it: reading right after the opening
        // collection would measure a few microseconds.
        let mut disk = None;
        if self.disk_query.is_none() && !self.disk_query_failed {
            self.disk_query = winsys::DiskQuery::open();
            self.disk_query_failed = self.disk_query.is_none();
        } else {
            disk = self.disk_query.as_ref().and_then(winsys::DiskQuery::read);
        }

        let (mut net_down, mut net_up) = (None, None);
        let cur = winsys::network_octets().map(|list| NetSample {
            at: Instant::now(),
            adapters: list.iter().map(|&(l, rx, tx)| (l, (rx, tx))).collect(),
        });
        if let (Some(prev), Some(cur)) = (&self.net, &cur) {
            let secs = cur.at.duration_since(prev.at).as_secs_f64();
            let list: Vec<Octets> = cur
                .adapters
                .iter()
                .map(|(&l, &(rx, tx))| (l, rx, tx))
                .collect();
            let (rx, tx) = net_delta(&prev.adapters, &list);
            net_down = mbps(0, rx, secs);
            net_up = mbps(0, tx, secs);
        }
        self.net = cur;

        System {
            disk_read: disk.map(|(read, _)| (read / BYTES_PER_MB) as f32),
            disk_write: disk.map(|(_, write)| (write / BYTES_PER_MB) as f32),
            net_down,
            net_up,
            uptime_hours: Some(uptime_hours(winsys::uptime_millis())),
            disks: self
                .disks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::NetworkManagement::IpHelper::{
        IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_SOFTWARE_LOOPBACK,
    };

    #[test]
    fn rates_from_octet_counters() {
        // 12.5 MB in 2 s is 50 Mbit/s.
        assert_eq!(mbps(1_000, 12_501_000, 2.0), Some(50.0));
        assert_eq!(mbps(5, 5, 1.0), Some(0.0));
        // Counter went backwards (adapter reset) or no time elapsed: no value, no panic.
        assert_eq!(mbps(10, 5, 1.0), None);
        assert_eq!(mbps(0, 5, 0.0), None);
        assert_eq!(mbps(0, u64::MAX, 1.0).map(f32::is_finite), Some(true));
    }

    #[test]
    fn only_real_up_ethernet_and_wifi_adapters_count() {
        let all = FLAG_HARDWARE | FLAG_CONNECTOR_PRESENT;
        let ok = counts_for_network;
        assert!(ok(IF_TYPE_ETHERNET_CSMACD, all, true));
        assert!(ok(IF_TYPE_IEEE80211, all, true));
        assert!(!ok(IF_TYPE_ETHERNET_CSMACD, all, false));
        // Virtual switch or TAP adapter: no hardware bit.
        assert!(!ok(IF_TYPE_ETHERNET_CSMACD, FLAG_CONNECTOR_PRESENT, true));
        // NDIS filter module (WFP, QoS, Npcap) repeats the NIC's counters.
        assert!(!ok(IF_TYPE_ETHERNET_CSMACD, all | FLAG_FILTER, true));
        assert!(!ok(IF_TYPE_ETHERNET_CSMACD, FLAG_HARDWARE, true));
        assert!(!ok(IF_TYPE_SOFTWARE_LOOPBACK, all, true));
        assert!(!ok(131, all, true)); // tunnel
    }

    #[test]
    fn deltas_are_summed_per_adapter_and_new_adapters_are_skipped() {
        let prev = HashMap::from([(1, (1_000, 500)), (2, (10, 10))]);
        // Adapter 1 moved 100/50, adapter 2 was reset (backwards), adapter 3 just came up with a
        // big lifetime total that must not count.
        let cur = [
            (1, 1_100, 550),
            (2, 5, 5),
            (3, 9_000_000_000, 9_000_000_000),
        ];
        assert_eq!(net_delta(&prev, &cur), (100, 50));
        assert_eq!(net_delta(&HashMap::new(), &cur), (0, 0));
        assert_eq!(net_delta(&prev, &[]), (0, 0));
    }

    #[test]
    fn drive_masks_and_units() {
        assert_eq!(drive_letters(0b1101), ['A', 'C', 'D']);
        assert_eq!(drive_letters(0), Vec::<char>::new());
        assert_eq!(drive_letters(1 << 25), ['Z']);
        assert_eq!(uptime_hours(90 * 60 * 1000), 1.5);
        assert_eq!(gb(2 * 1_073_741_824), 2.0);
        let d = Disk {
            drive: "C:".into(),
            free_gb: 25.0,
            total_gb: 100.0,
            system: true,
        };
        assert_eq!(d.used_pct(), 75.0);
        assert_eq!(Disk { total_gb: 0.0, ..d }.used_pct(), 0.0);
    }

    /// Manual check against the real machine: `cargo test live_system -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real machine"]
    fn live_system() {
        let mut reader = SystemReader::default();
        for _ in 0..4 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let started = Instant::now();
            let reading = reader.read();
            println!("{reading:?} (took {:?})", started.elapsed());
        }
    }
}
