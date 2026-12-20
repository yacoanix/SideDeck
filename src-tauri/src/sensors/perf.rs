//! Windows performance data used by the native CPU reader: per-processor times from
//! `NtQuerySystemInformation` and the clock from PDH. Neither needs a driver or admin rights.
//! All `unsafe` of this reader lives here.

#![allow(unsafe_code)]

use super::cpu::CpuTimes;
use windows::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessorPerformanceInformation,
};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::GetSystemInfo;
use windows::Win32::System::WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION;
use windows::core::PCWSTR;

const PDH_OK: u32 = 0;
/// `PDH_CSTATUS_VALID_DATA` and `PDH_CSTATUS_NEW_DATA`.
const PDH_VALID: [u32; 2] = [0, 1];

fn logical_processors() -> usize {
    let mut info = Default::default();
    // SAFETY: `info` is a valid out buffer.
    unsafe { GetSystemInfo(&mut info) };
    (info.dwNumberOfProcessors as usize).clamp(1, 1024)
}

/// Cumulative idle/kernel/user times of every logical processor (kernel includes idle). `None`
/// when the call fails.
pub fn processor_times() -> Option<Vec<CpuTimes>> {
    let count = logical_processors();
    let mut raw = vec![SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default(); count];
    let bytes = std::mem::size_of_val(raw.as_slice()) as u32;
    let mut returned = 0u32;
    // SAFETY: `raw` is writable for `bytes` bytes, as the information class requires.
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            raw.as_mut_ptr().cast(),
            bytes,
            &mut returned,
        )
    };
    if status.is_err() {
        return None;
    }
    let filled = (returned as usize
        / std::mem::size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>())
    .min(count);
    raw.truncate(filled);
    Some(
        raw.iter()
            .map(|r| CpuTimes {
                idle: r.IdleTime.max(0) as u64,
                kernel: r.KernelTime.max(0) as u64,
                user: r.UserTime.max(0) as u64,
            })
            .collect(),
    )
}

/// A PDH query with two counters whose product is the current CPU clock.
pub struct ClockQuery {
    query: PDH_HQUERY,
    performance: PDH_HCOUNTER,
    frequency: PDH_HCOUNTER,
}

// SAFETY: the handles are plain PDH identifiers only ever used from the sampler thread that
// owns the query.
unsafe impl Send for ClockQuery {}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl ClockQuery {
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
            add(r"\Processor Information(_Total)\% Processor Performance"),
            add(r"\Processor Information(_Total)\Processor Frequency"),
        );
        let (Some(performance), Some(frequency)) = counters else {
            // SAFETY: `query` was opened above and is not used afterwards.
            unsafe { PdhCloseQuery(query) };
            return None;
        };
        let this = Self {
            query,
            performance,
            frequency,
        };
        // SAFETY: `query` is valid.
        unsafe { PdhCollectQueryData(this.query) };
        Some(this)
    }

    /// Collects a sample and returns the current clock in MHz (base frequency times the
    /// performance percentage, so boost shows above the base clock).
    pub fn clock_mhz(&self) -> Option<f32> {
        // SAFETY: `query` is valid.
        if unsafe { PdhCollectQueryData(self.query) } != PDH_OK {
            return None;
        }
        let performance = self.value(self.performance)?;
        let frequency = self.value(self.frequency)?;
        let mhz = performance * frequency / 100.0;
        (mhz.is_finite() && mhz > 0.0).then_some(mhz as f32)
    }

    fn value(&self, counter: PDH_HCOUNTER) -> Option<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: `counter` belongs to the open query; `value` is a valid out buffer.
        let status =
            unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
        if status != PDH_OK || !PDH_VALID.contains(&value.CStatus) {
            return None;
        }
        // SAFETY: the format requested is double, so that union member is the initialized one.
        Some(unsafe { value.Anonymous.doubleValue })
    }
}

impl Drop for ClockQuery {
    fn drop(&mut self) {
        // SAFETY: the query is closed exactly once; its counters are released with it.
        unsafe { PdhCloseQuery(self.query) };
    }
}
