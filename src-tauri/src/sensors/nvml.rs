//! Native NVIDIA GPU reader through NVML (`nvml.dll`, shipped with the display driver).
//!
//! The library is loaded at runtime from fixed system locations, never from the search path, so
//! the app runs unchanged on machines without an NVIDIA GPU and cannot be tricked into loading
//! a planted DLL. NVML is read-only here and needs no administrator rights.
//!
//! AMD GPUs are not covered natively: ADLX is a C++ COM-style interface without a C ABI and
//! cannot be called safely from Rust without a shim. They are still reported through
//! LibreHardwareMonitor or Afterburner.

#![allow(unsafe_code)]

use super::{Gpu, Limits};
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::time::{Duration, Instant};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR};

const BYTES_PER_MB: f64 = 1024.0 * 1024.0;
const NVML_SUCCESS: c_int = 0;
const TEMPERATURE_GPU: c_uint = 0;
const CLOCK_GRAPHICS: c_uint = 0;
const CLOCK_MEM: c_uint = 2;
const NAME_BUFFER: usize = 96;
/// Retry delay after NVML is missing or stops answering.
const RETRY_AFTER: Duration = Duration::from_secs(30);

// Clock throttle reason bits (`nvmlClocksThrottleReasons*` / `nvmlClocksEventReason*`).
const REASON_GPU_IDLE: u64 = 0x1;
const REASON_SW_POWER_CAP: u64 = 0x4;
const REASON_SW_THERMAL: u64 = 0x20;
const REASON_HW_THERMAL: u64 = 0x40;
const REASON_HW_POWER_BRAKE: u64 = 0x80;

/// Maps the NVML throttle-reason bitmask to SideDeck's limit flags. NVML does not expose a
/// voltage limit, so that flag stays unknown.
pub fn limits_from_reasons(reasons: u64) -> Limits {
    let any = |mask: u64| Some(reasons & mask != 0);
    Limits {
        power: any(REASON_SW_POWER_CAP | REASON_HW_POWER_BRAKE),
        temp: any(REASON_SW_THERMAL | REASON_HW_THERMAL),
        voltage: None,
        no_load: any(REASON_GPU_IDLE),
    }
}

type Device = *mut c_void;
type FnInit = unsafe extern "C" fn() -> c_int;
type FnCount = unsafe extern "C" fn(*mut c_uint) -> c_int;
type FnHandle = unsafe extern "C" fn(c_uint, *mut Device) -> c_int;
type FnName = unsafe extern "C" fn(Device, *mut c_char, c_uint) -> c_int;
type FnU32 = unsafe extern "C" fn(Device, *mut c_uint) -> c_int;
type FnTemp = unsafe extern "C" fn(Device, c_uint, *mut c_uint) -> c_int;
type FnClock = unsafe extern "C" fn(Device, c_uint, *mut c_uint) -> c_int;
type FnU64 = unsafe extern "C" fn(Device, *mut u64) -> c_int;
type FnUtil = unsafe extern "C" fn(Device, *mut Utilization) -> c_int;
type FnMem = unsafe extern "C" fn(Device, *mut MemoryInfo) -> c_int;
type FnFanRpm = unsafe extern "C" fn(Device, *mut FanSpeedInfo) -> c_int;

#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
#[derive(Default)]
struct MemoryInfo {
    total: u64,
    free: u64,
    used: u64,
}

/// `nvmlFanSpeedInfo_v1_t`.
#[repr(C)]
#[derive(Default)]
struct FanSpeedInfo {
    version: c_uint,
    fan: c_uint,
    speed: c_uint,
}

/// Version word of `nvmlFanSpeedInfo_v1_t`: structure size | (1 << 24).
const FAN_SPEED_INFO_V1: c_uint = (std::mem::size_of::<FanSpeedInfo>() as c_uint) | (1 << 24);

/// Entry points of one loaded `nvml.dll`. Optional ones are missing on older drivers.
struct Api {
    device: Device,
    name: FnName,
    temperature: FnTemp,
    utilization: FnUtil,
    clock: FnClock,
    power: FnU32,
    memory: FnMem,
    fan: FnU32,
    reasons: Option<FnU64>,
    fan_rpm: Option<FnFanRpm>,
}

// SAFETY: the device handle is an opaque NVML index and NVML calls are thread-safe; the value
// is only used from the sampler thread anyway.
unsafe impl Send for Api {}

/// Lazily initialized NVML session with backoff, so a missing or broken driver costs nothing.
#[derive(Default)]
pub struct Nvml {
    api: Option<Api>,
    retry_at: Option<Instant>,
}

impl Nvml {
    /// Reads the primary NVIDIA GPU, or `None` when there is none or NVML does not answer.
    pub fn read(&mut self) -> Option<Gpu> {
        if self.api.is_none() {
            if self.retry_at.is_some_and(|t| Instant::now() < t) {
                return None;
            }
            self.api = Api::load();
            if self.api.is_none() {
                self.retry_at = Some(Instant::now() + RETRY_AFTER);
                return None;
            }
        }
        let gpu = self.api.as_ref().and_then(Api::sample);
        if gpu.is_none() {
            // The driver was reset or the GPU disappeared: start over after a pause.
            self.api = None;
            self.retry_at = Some(Instant::now() + RETRY_AFTER);
        }
        gpu
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn ok<T>(code: c_int, value: T) -> Option<T> {
    (code == NVML_SUCCESS).then_some(value)
}

impl Api {
    /// Loads NVML, initializes it and picks the GPU with the most memory (the discrete one).
    fn load() -> Option<Self> {
        let module = [
            r"nvml.dll",
            r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll",
        ]
        .iter()
        .find_map(|path| {
            let w = wide(path);
            // SAFETY: NUL-terminated path. The bare name is resolved in System32 only; the
            // second one is absolute (the flag is ignored for absolute paths).
            unsafe { LoadLibraryExW(PCWSTR(w.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok() }
        })?;

        macro_rules! sym {
            ($name:literal as $ty:ty) => {{
                let bytes = concat!($name, "\0");
                // SAFETY: NUL-terminated symbol name; the transmuted signature is the
                // documented NVML one. `module` is never unloaded.
                let ptr = unsafe { GetProcAddress(module, PCSTR(bytes.as_ptr())) };
                ptr.map(|p| unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(p)
                })
            }};
        }

        let init: FnInit = sym!("nvmlInit_v2" as FnInit)?;
        let count: FnCount = sym!("nvmlDeviceGetCount_v2" as FnCount)?;
        let handle: FnHandle = sym!("nvmlDeviceGetHandleByIndex_v2" as FnHandle)?;
        let name: FnName = sym!("nvmlDeviceGetName" as FnName)?;
        let temperature: FnTemp = sym!("nvmlDeviceGetTemperature" as FnTemp)?;
        let utilization: FnUtil = sym!("nvmlDeviceGetUtilizationRates" as FnUtil)?;
        let clock: FnClock = sym!("nvmlDeviceGetClockInfo" as FnClock)?;
        let power: FnU32 = sym!("nvmlDeviceGetPowerUsage" as FnU32)?;
        let memory: FnMem = sym!("nvmlDeviceGetMemoryInfo" as FnMem)?;
        let fan: FnU32 = sym!("nvmlDeviceGetFanSpeed" as FnU32)?;
        let reasons = sym!("nvmlDeviceGetCurrentClocksEventReasons" as FnU64)
            .or_else(|| sym!("nvmlDeviceGetCurrentClocksThrottleReasons" as FnU64));
        let fan_rpm = sym!("nvmlDeviceGetFanSpeedRPM" as FnFanRpm);

        // SAFETY: documented NVML initialization; every out pointer is a valid local.
        unsafe {
            if init() != NVML_SUCCESS {
                return None;
            }
            let mut n = 0;
            ok(count(&mut n), ())?;
            let mut best: Option<(u64, Device)> = None;
            for index in 0..n.min(16) {
                let mut dev: Device = std::ptr::null_mut();
                if handle(index, &mut dev) != NVML_SUCCESS {
                    continue;
                }
                let mut mem = MemoryInfo::default();
                let total = if memory(dev, &mut mem) == NVML_SUCCESS {
                    mem.total
                } else {
                    0
                };
                if best.is_none_or(|(t, _)| total > t) {
                    best = Some((total, dev));
                }
            }
            let (_, device) = best?;
            Some(Self {
                device,
                name,
                temperature,
                utilization,
                clock,
                power,
                memory,
                fan,
                reasons,
                fan_rpm,
            })
        }
    }

    /// One reading. `None` only when nothing at all could be read (the session is dead).
    fn sample(&self) -> Option<Gpu> {
        let d = self.device;
        // SAFETY: `d` was returned by NVML and all out pointers are valid locals.
        unsafe {
            let mut gpu = Gpu::default();

            let mut buf = [0 as c_char; NAME_BUFFER];
            if (self.name)(d, buf.as_mut_ptr(), NAME_BUFFER as c_uint) == NVML_SUCCESS {
                let bytes: Vec<u8> = buf
                    .iter()
                    .take_while(|&&c| c != 0)
                    .map(|&c| c as u8)
                    .collect();
                let name = String::from_utf8_lossy(&bytes).trim().to_owned();
                gpu.name = (!name.is_empty()).then_some(name);
            }

            let mut v: c_uint = 0;
            gpu.temp = ok((self.temperature)(d, TEMPERATURE_GPU, &mut v), v as f32);
            let mut util = Utilization::default();
            gpu.load = ok((self.utilization)(d, &mut util), util.gpu as f32);
            gpu.core_clock = ok((self.clock)(d, CLOCK_GRAPHICS, &mut v), v as f32);
            gpu.mem_clock = ok((self.clock)(d, CLOCK_MEM, &mut v), v as f32);
            gpu.power = ok((self.power)(d, &mut v), v as f32 / 1000.0);
            let mut mem = MemoryInfo::default();
            if (self.memory)(d, &mut mem) == NVML_SUCCESS {
                gpu.vram_used = Some((mem.used as f64 / BYTES_PER_MB) as f32);
                gpu.vram_total = Some((mem.total as f64 / BYTES_PER_MB) as f32);
            }
            gpu.fan_pct = ok((self.fan)(d, &mut v), v as f32);
            if let Some(fan_rpm) = self.fan_rpm {
                let mut info = FanSpeedInfo {
                    version: FAN_SPEED_INFO_V1,
                    ..FanSpeedInfo::default()
                };
                if fan_rpm(d, &mut info) == NVML_SUCCESS {
                    gpu.fan_rpm = Some(info.speed as f32);
                }
            }
            if let Some(reasons) = self.reasons {
                let mut bits = 0u64;
                if reasons(d, &mut bits) == NVML_SUCCESS {
                    gpu.limits = limits_from_reasons(bits);
                }
            }

            let alive = gpu.temp.is_some() || gpu.load.is_some() || gpu.vram_total.is_some();
            alive.then_some(gpu)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_gpu_reports_no_load_only() {
        let l = limits_from_reasons(REASON_GPU_IDLE);
        assert_eq!(l.no_load, Some(true));
        assert_eq!(l.power, Some(false));
        assert_eq!(l.temp, Some(false));
        assert_eq!(l.voltage, None);
    }

    #[test]
    fn power_and_thermal_reasons_map_to_their_flags() {
        let l = limits_from_reasons(REASON_SW_POWER_CAP);
        assert_eq!(
            (l.power, l.temp, l.no_load),
            (Some(true), Some(false), Some(false))
        );
        let l = limits_from_reasons(REASON_HW_POWER_BRAKE);
        assert_eq!(l.power, Some(true));
        let l = limits_from_reasons(REASON_SW_THERMAL);
        assert_eq!((l.power, l.temp), (Some(false), Some(true)));
        let l = limits_from_reasons(REASON_HW_THERMAL | REASON_SW_POWER_CAP);
        assert_eq!((l.power, l.temp), (Some(true), Some(true)));
    }

    #[test]
    fn unrelated_reasons_are_ignored() {
        // Applications clocks setting (0x2), sync boost (0x10), display clock setting (0x100).
        let l = limits_from_reasons(0x2 | 0x10 | 0x100);
        assert_eq!(
            (l.power, l.temp, l.no_load),
            (Some(false), Some(false), Some(false))
        );
    }

    #[test]
    fn fan_info_version_encodes_struct_size() {
        assert_eq!(FAN_SPEED_INFO_V1, 12 | (1 << 24));
    }
}
