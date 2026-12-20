//! Read-only Win32 calls behind [`super::system`]: network octets, fixed drives, uptime and the
//! disk throughput counters. All `unsafe` of that reader lives here.

#![allow(unsafe_code)]

use super::system::{Disk, Octets, counts_for_network, drive_letters, gb};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Performance::{
    PDH_FMT, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::core::PCWSTR;

const PDH_OK: u32 = 0;
/// `PDH_FMT_NOCAP100`: do not clamp a counter at 100.
const FORMAT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x0000_8000);
/// `PDH_CSTATUS_VALID_DATA` and `PDH_CSTATUS_NEW_DATA`.
const PDH_VALID: [u32; 2] = [0, 1];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Milliseconds since boot.
pub fn uptime_millis() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() }
}

/// Cumulative `(LUID, received, sent)` octets of every counted adapter, or `None` when the
/// table cannot be read. See [`counts_for_network`] for what counts.
pub fn network_octets() -> Option<Vec<Octets>> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: `table` is a valid out pointer; on success the OS allocates the table.
    if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
        return None;
    }
    // SAFETY: on success `table` points to `NumEntries` consecutive rows (the declared array
    // length of one is the C flexible-array idiom); the rows are only read before the table
    // is freed below.
    let rows: &[MIB_IF_ROW2] = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast(),
            (*table).NumEntries as usize,
        )
    };
    let adapters = rows
        .iter()
        .filter(|row| {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            counts_for_network(row.Type, flags, row.OperStatus == IfOperStatusUp)
        })
        // SAFETY: every member of the LUID union is a plain integer view of the same 64 bits.
        .map(|row| {
            (
                unsafe { row.InterfaceLuid.Value },
                row.InOctets,
                row.OutOctets,
            )
        })
        .collect();
    // SAFETY: `table` came from GetIfTable2 and is not used afterwards.
    unsafe { FreeMibTable(table.cast()) };
    Some(adapters)
}

/// The fixed drives with their free and total space, the Windows drive first.
pub fn fixed_drives() -> Vec<Disk> {
    let system_drive = std::env::var("SystemDrive")
        .ok()
        .and_then(|d| d.chars().next())
        .map(|c| c.to_ascii_uppercase());
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    let mut disks: Vec<Disk> = drive_letters(mask)
        .into_iter()
        .filter_map(|letter| {
            let root = wide(&format!("{letter}:\\"));
            // SAFETY: `root` is NUL-terminated and outlives the calls; the out pointers are valid.
            unsafe {
                if GetDriveTypeW(PCWSTR(root.as_ptr())) != DRIVE_FIXED {
                    return None;
                }
                let (mut free, mut total) = (0u64, 0u64);
                GetDiskFreeSpaceExW(
                    PCWSTR(root.as_ptr()),
                    Some(&mut free),
                    Some(&mut total),
                    None,
                )
                .ok()?;
                Some(Disk {
                    drive: format!("{letter}:"),
                    free_gb: gb(free),
                    total_gb: gb(total),
                    system: Some(letter) == system_drive,
                })
            }
        })
        .collect();
    disks.sort_by_key(|d| !d.system);
    disks
}

/// A PDH query for the read and write throughput of all physical disks.
pub struct DiskQuery {
    query: PDH_HQUERY,
    read: PDH_HCOUNTER,
    write: PDH_HCOUNTER,
}

// SAFETY: the handles are plain PDH identifiers only ever used from the sampler thread that
// owns the query.
unsafe impl Send for DiskQuery {}

impl DiskQuery {
    /// Opens the query and takes the first sample (rate counters need two).
    pub fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: `query` is a valid out pointer; a null data source means the local machine.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != PDH_OK {
            return None;
        }
        let add = |path: &str| {
            let mut counter = PDH_HCOUNTER::default();
            let wpath = wide(path);
            // SAFETY: the path is NUL-terminated; `counter` is a valid out pointer. The English
            // variant keeps the path independent of the Windows display language.
            let status =
                unsafe { PdhAddEnglishCounterW(query, PCWSTR(wpath.as_ptr()), 0, &mut counter) };
            (status == PDH_OK).then_some(counter)
        };
        let counters = (
            add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
            add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
        );
        let (Some(read), Some(write)) = counters else {
            // SAFETY: `query` was opened above and is not used afterwards.
            unsafe { PdhCloseQuery(query) };
            return None;
        };
        // SAFETY: `query` is valid.
        unsafe { PdhCollectQueryData(query) };
        Some(Self { query, read, write })
    }

    /// Collects a sample and returns `(read, write)` in bytes per second.
    pub fn read(&self) -> Option<(f64, f64)> {
        // SAFETY: `query` is valid.
        if unsafe { PdhCollectQueryData(self.query) } != PDH_OK {
            return None;
        }
        Some((value(self.read)?.max(0.0), value(self.write)?.max(0.0)))
    }
}

fn value(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut out = PDH_FMT_COUNTERVALUE::default();
    // SAFETY: `counter` belongs to an open query; `out` is a valid out buffer.
    let status = unsafe { PdhGetFormattedCounterValue(counter, FORMAT, None, &mut out) };
    if status != PDH_OK || !PDH_VALID.contains(&out.CStatus) {
        return None;
    }
    // SAFETY: the format requested is double, so that union member is the initialized one.
    let v = unsafe { out.Anonymous.doubleValue };
    v.is_finite().then_some(v)
}

impl Drop for DiskQuery {
    fn drop(&mut self) {
        // SAFETY: the query is closed exactly once; its counters are released with it.
        unsafe { PdhCloseQuery(self.query) };
    }
}
