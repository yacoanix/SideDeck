//! System readings that need no driver, no admin rights and no other program: disk throughput,
//! free space of the fixed drives, network throughput and the PC uptime. Everything is sampled
//! by the same 1 Hz loop as the other sensors; free space only every [`DISK_REFRESH_TICKS`]
//! ticks because it changes slowly.

use super::winsys;
use serde::Serialize;
use std::time::Instant;

/// Free space is read every this many ticks (seconds).
const DISK_REFRESH_TICKS: u32 = 15;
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
    (secs > 0.0).then(|| (bytes as f64 * 8.0 / secs / 1_000_000.0) as f32)
}

/// Whether an adapter counts for the network speed: up, real hardware and Ethernet or Wi-Fi.
/// Virtual switches, VPN tunnels and the loopback would count the same traffic twice.
pub fn counts_for_network(if_type: u32, hardware: bool, up: bool) -> bool {
    use windows::Win32::NetworkManagement::IpHelper::{IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211};
    up && hardware && matches!(if_type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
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

/// Cumulative network octets and when they were read.
struct NetSample {
    at: Instant,
    received: u64,
    sent: u64,
}

/// Keeps what is needed between ticks: the previous network counters, the open performance
/// query and the last drive list.
#[derive(Default)]
pub struct SystemReader {
    net: Option<NetSample>,
    disk_query: Option<winsys::DiskQuery>,
    /// The counters could not be opened; do not retry every second.
    disk_query_failed: bool,
    disks: Vec<Disk>,
    ticks: u32,
}

impl SystemReader {
    /// One reading. The first call reports no rates (they need two samples).
    pub fn read(&mut self) -> System {
        if self.disk_query.is_none() && !self.disk_query_failed {
            self.disk_query = winsys::DiskQuery::open();
            self.disk_query_failed = self.disk_query.is_none();
        }
        let disk = self.disk_query.as_ref().and_then(winsys::DiskQuery::read);

        let (mut net_down, mut net_up) = (None, None);
        let now = Instant::now();
        let cur = winsys::network_octets().map(|(received, sent)| NetSample {
            at: now,
            received,
            sent,
        });
        if let (Some(prev), Some(cur)) = (&self.net, &cur) {
            let secs = cur.at.duration_since(prev.at).as_secs_f64();
            net_down = mbps(prev.received, cur.received, secs);
            net_up = mbps(prev.sent, cur.sent, secs);
        }
        self.net = cur;

        if self.ticks.is_multiple_of(DISK_REFRESH_TICKS) {
            self.disks = winsys::fixed_drives();
        }
        self.ticks = self.ticks.wrapping_add(1);

        System {
            disk_read: disk.map(|(read, _)| (read / BYTES_PER_MB) as f32),
            disk_write: disk.map(|(_, write)| (write / BYTES_PER_MB) as f32),
            net_down,
            net_up,
            uptime_hours: Some(uptime_hours(winsys::uptime_millis())),
            disks: self.disks.clone(),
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
    fn only_up_physical_ethernet_and_wifi_adapters_count() {
        let ok = |t, hw, up| counts_for_network(t, hw, up);
        assert!(ok(IF_TYPE_ETHERNET_CSMACD, true, true));
        assert!(ok(IF_TYPE_IEEE80211, true, true));
        assert!(!ok(IF_TYPE_ETHERNET_CSMACD, true, false));
        assert!(!ok(IF_TYPE_ETHERNET_CSMACD, false, true)); // virtual switch, TAP adapter
        assert!(!ok(IF_TYPE_SOFTWARE_LOOPBACK, true, true));
        assert!(!ok(131, true, true)); // tunnel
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
