//! Sensor snapshot: hardware readings merged per field from SideDeck's own readers (NVML, Windows
//! GPU statistics and counters), the sensor service (CPU and frame rates), the optional
//! LibreHardwareMonitor web server and MSI Afterburner, and the driverless system readings (disk,
//! network, uptime), sampled once per second.

pub mod afterburner;
pub mod catalog;
mod cpu;
mod gate;
mod gpu_generic;
pub mod lhm;
mod nvml;
mod perf;
pub mod service;
pub mod setup;
pub mod system;
mod wddm;
mod win;
mod winsys;

pub(crate) use win::{process_name, process_names, process_path, visible_windows, windows_dir};

use crate::autopage::{self, Foreground};
use crate::config::SensorsConfig;
use afterburner::{GPU_INDEX_AGGREGATE, MahmData};
use gate::Gate;
use serde::Serialize;
use service::{FpsService, ServiceState};
use sidedeck_sensors_ipc::{FpsList, ProcessFps};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

const BYTES_PER_MB: u64 = 1024 * 1024;
/// GPU readings come from the first GPU of the Afterburner mapping.
const PRIMARY_GPU: u32 = 0;
/// Sampling period.
const TICK: Duration = Duration::from_secs(1);
/// Sampling starts this long before the publishing deadline.
const SAMPLE_LEAD: Duration = Duration::from_millis(100);
/// Ticks without an entry that keep the game's last values (a loading hitch).
const HELD_TICKS: u8 = 2;
/// The list of games Windows knows is read again at most this often.
const GAMES_REFRESH: Duration = Duration::from_secs(60);

/// Everything the panel can display, as sent over the WebSocket. Missing values are `null`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub gpu: Gpu,
    pub cpu: Cpu,
    pub ram: Ram,
    pub fps: Fps,
    pub system: system::System,
    pub sources: Sources,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    pub name: Option<String>,
    /// Degrees Celsius.
    pub temp: Option<f32>,
    /// Percent.
    pub load: Option<f32>,
    /// MHz.
    pub core_clock: Option<f32>,
    /// MHz.
    pub mem_clock: Option<f32>,
    /// Watts.
    pub power: Option<f32>,
    /// MB.
    pub vram_used: Option<f32>,
    /// MB.
    pub vram_total: Option<f32>,
    /// Percent.
    pub fan_pct: Option<f32>,
    pub fan_rpm: Option<f32>,
    pub limits: Limits,
}

/// Performance-limit flags reported by Afterburner.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub power: Option<bool>,
    pub temp: Option<bool>,
    pub voltage: Option<bool>,
    pub no_load: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cpu {
    pub name: Option<String>,
    pub temp: Option<f32>,
    pub load: Option<f32>,
    pub clock: Option<f32>,
    pub power: Option<f32>,
    /// One entry per hardware thread, ordered by thread number.
    pub cores: Vec<Core>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Core {
    pub load: Option<f32>,
    pub temp: Option<f32>,
    pub clock: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ram {
    pub used_mb: Option<u64>,
    pub total_mb: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fps {
    pub value: Option<f32>,
    /// Average over the last 30 s; only from SideDeck's own measurement.
    pub avg: Option<f32>,
    /// 1% low over the last 30 s; only from SideDeck's own measurement.
    pub low: Option<f32>,
    pub app: Option<String>,
}

/// Which data sources currently answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sources {
    /// SideDeck's own readers (NVML, Windows counters) deliver data.
    pub native: bool,
    /// LibreHardwareMonitor's web server answers.
    pub lhm: bool,
    pub afterburner: bool,
    /// The CPU temperature and power service.
    pub cpu_service: ServiceState,
    /// The same service's frame measurements.
    pub fps_service: FpsService,
    /// Some GPU value shown is Windows' own reading of a non-NVIDIA adapter, which is
    /// experimental.
    pub gpu_experimental: bool,
}

/// Device names that do not change while the app runs.
#[derive(Debug, Clone, Default)]
pub struct Names {
    pub cpu: Option<String>,
    pub gpu: Option<String>,
}

fn flag(data: &MahmData, name: &str) -> Option<bool> {
    data.value(name, PRIMARY_GPU).map(|v| v > 0.5)
}

fn normalize_gpu(data: &MahmData) -> Gpu {
    let v = |name: &str| data.value(name, PRIMARY_GPU);
    // Afterburner publishes "Power" in watts; ignore a percentage variant.
    let power = data
        .entry("Power", PRIMARY_GPU)
        .filter(|e| e.units.eq_ignore_ascii_case("w"))
        .and_then(|e| e.data);
    let vram_total = data
        .entry("Memory usage", PRIMARY_GPU)
        .map(|e| e.max_limit)
        .filter(|m| m.is_finite() && *m > 0.0);
    Gpu {
        name: data.gpu_name.clone(),
        temp: v("GPU temperature"),
        load: v("GPU usage"),
        core_clock: v("Core clock"),
        mem_clock: v("Memory clock"),
        power,
        vram_used: v("Memory usage"),
        vram_total,
        fan_pct: v("Fan speed"),
        fan_rpm: v("Fan tachometer"),
        limits: Limits {
            power: flag(data, "Power limit"),
            temp: flag(data, "Temp limit"),
            voltage: flag(data, "Voltage limit"),
            no_load: flag(data, "No load limit"),
        },
    }
}

/// Parses `CPU<n> <metric>` entry names into `(n, metric)`.
fn core_metric(name: &str) -> Option<(u32, &str)> {
    let rest = name.strip_prefix("CPU")?;
    let (digits, metric) = rest.split_once(' ')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, metric))
}

fn normalize_cpu(data: &MahmData) -> Cpu {
    let v = |name: &str| data.value(name, GPU_INDEX_AGGREGATE);
    let mut cores: BTreeMap<u32, Core> = BTreeMap::new();
    for entry in &data.entries {
        let Some((n, metric)) = core_metric(&entry.name) else {
            continue;
        };
        let core = cores.entry(n).or_default();
        match metric {
            "usage" => core.load = entry.data,
            "temperature" => core.temp = entry.data,
            "clock" => core.clock = entry.data,
            _ => {}
        }
    }
    Cpu {
        name: None,
        temp: v("CPU temperature"),
        load: v("CPU usage"),
        clock: v("CPU clock"),
        power: v("CPU power"),
        cores: cores.into_values().collect(),
    }
}
/// Readings of one source for the GPU and the CPU, every field possibly missing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Partial {
    pub gpu: Gpu,
    pub cpu: Cpu,
}

impl Partial {
    fn from_mahm(data: &MahmData) -> Self {
        Self {
            gpu: normalize_gpu(data),
            cpu: normalize_cpu(data),
        }
    }
}

impl Limits {
    fn fill_from(&mut self, other: &Limits) {
        self.power = self.power.or(other.power);
        self.temp = self.temp.or(other.temp);
        self.voltage = self.voltage.or(other.voltage);
        self.no_load = self.no_load.or(other.no_load);
    }
}

impl Gpu {
    /// Fills every missing field from `other` (the lower-priority source).
    fn fill_from(&mut self, other: &Gpu) {
        self.name = self.name.take().or_else(|| other.name.clone());
        self.temp = self.temp.or(other.temp);
        self.load = self.load.or(other.load);
        self.core_clock = self.core_clock.or(other.core_clock);
        self.mem_clock = self.mem_clock.or(other.mem_clock);
        self.power = self.power.or(other.power);
        self.vram_used = self.vram_used.or(other.vram_used);
        self.vram_total = self.vram_total.or(other.vram_total);
        self.fan_pct = self.fan_pct.or(other.fan_pct);
        self.fan_rpm = self.fan_rpm.or(other.fan_rpm);
        self.limits.fill_from(&other.limits);
    }
}

impl Cpu {
    /// Fills every missing field from `other`. Threads are matched by index.
    fn fill_from(&mut self, other: &Cpu) {
        self.name = self.name.take().or_else(|| other.name.clone());
        self.temp = self.temp.or(other.temp);
        self.load = self.load.or(other.load);
        self.clock = self.clock.or(other.clock);
        self.power = self.power.or(other.power);
        if self.cores.len() < other.cores.len() {
            self.cores.resize(other.cores.len(), Core::default());
        }
        for (mine, theirs) in self.cores.iter_mut().zip(&other.cores) {
            mine.load = mine.load.or(theirs.load);
            mine.temp = mine.temp.or(theirs.temp);
            mine.clock = mine.clock.or(theirs.clock);
        }
    }
}

/// Merges the sources per field. `layers` is ordered by priority (native, sensor service,
/// LibreHardwareMonitor, Afterburner): the first source that has a value for a field wins.
/// [`build_snapshot`] ranks the experimental GPU readings below all of them. Pure.
pub fn merge(layers: &[&Partial]) -> Partial {
    let mut out = Partial::default();
    for layer in layers {
        out.gpu.fill_from(&layer.gpu);
        out.cpu.fill_from(&layer.cpu);
    }
    out
}

/// SideDeck's own measurement of the foreground application.
#[derive(Debug, Clone, PartialEq)]
pub struct OwnFps {
    pub process: ProcessFps,
    pub app: Option<String>,
}

/// Bridges short gaps in the service's entries for one process.
#[derive(Debug, Default)]
struct Hold {
    last: Option<OwnFps>,
    missing: u8,
}

impl Hold {
    /// `own` is this tick's entry and `pid` the foreground game. The last entry of that same
    /// process is repeated for at most [`HELD_TICKS`] ticks while the service still measures.
    fn apply(
        &mut self,
        own: Option<OwnFps>,
        pid: Option<u32>,
        service: FpsService,
    ) -> Option<OwnFps> {
        if own.is_some() {
            self.missing = 0;
            self.last.clone_from(&own);
            return own;
        }
        let same = self.last.as_ref().map(|l| l.process.pid) == pid;
        if service == FpsService::Ok && same && self.missing < HELD_TICKS {
            self.missing += 1;
            return self.last.clone();
        }
        self.last = None;
        None
    }
}

/// The entry of the foreground process. Nothing else is ever used: a game in the background
/// does not show its FPS as if it were in front.
pub fn foreground_entry(list: &FpsList, foreground: Option<u32>) -> Option<ProcessFps> {
    let pid = foreground?;
    list.as_slice().iter().find(|p| p.pid == pid).copied()
}

/// The service's measurement of the foreground game; no values without one.
fn to_fps(own: Option<&OwnFps>) -> Fps {
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    own.map_or_else(Fps::default, |own| Fps {
        value: Some(tenth(own.process.fps)),
        avg: own.process.avg.map(tenth),
        low: own.process.low1.map(tenth),
        app: own.app.clone(),
    })
}

/// Raw output of every source for one tick; `None` means the source does not answer or is
/// disabled.
pub struct Readings<'a> {
    pub native: Option<&'a Partial>,
    /// The native GPU readings are the vendor-neutral ones of a non-NVIDIA adapter, which only
    /// fill what the other sources leave out.
    pub gpu_experimental: bool,
    pub service: Option<&'a Partial>,
    pub service_state: ServiceState,
    pub fps_state: FpsService,
    pub own_fps: Option<OwnFps>,
    pub lhm: Option<&'a Partial>,
    pub mahm: Option<&'a MahmData>,
    /// Disk, network and uptime readings of this tick.
    pub system: system::System,
}

/// Combines the raw readings into a [`Snapshot`]. Pure: all I/O happens in the caller.
pub fn build_snapshot(r: &Readings, names: &Names, ram: Option<(u64, u64)>) -> Snapshot {
    let mahm = r.mahm.map(Partial::from_mahm);
    let empty = Partial::default();
    let mut native = r.native.cloned().unwrap_or_default();
    // While experimental, the GPU half of the native readings goes last.
    let experimental = if r.gpu_experimental {
        std::mem::take(&mut native.gpu)
    } else {
        Gpu::default()
    };
    let layers = [
        &native,
        r.service.unwrap_or(&empty),
        r.lhm.unwrap_or(&empty),
        mahm.as_ref().unwrap_or(&empty),
    ];
    let mut merged = merge(&layers);
    let proven = merged.gpu.clone();
    merged.gpu.fill_from(&experimental);
    // A name is not a reading: it alone does not call for the notice.
    let gpu_experimental = merged.gpu
        != Gpu {
            name: merged.gpu.name.clone(),
            ..proven
        };
    // The registry names are the last resort, so a GPU that no source names still has one.
    merged.gpu.name = merged.gpu.name.or_else(|| names.gpu.clone());
    merged.cpu.name = merged.cpu.name.or_else(|| names.cpu.clone());

    Snapshot {
        gpu: merged.gpu,
        cpu: merged.cpu,
        ram: Ram {
            used_mb: ram.map(|(total, avail)| total.saturating_sub(avail) / BYTES_PER_MB),
            total_mb: ram.map(|(total, _)| total / BYTES_PER_MB),
        },
        fps: to_fps(r.own_fps.as_ref()),
        system: r.system.clone(),
        sources: Sources {
            native: r.native.is_some(),
            lhm: r.lhm.is_some(),
            afterburner: r.mahm.is_some(),
            cpu_service: r.service_state,
            fps_service: r.fps_state,
            gpu_experimental,
        },
    }
}

/// Everything that persists between ticks: open handles, previous counters and backoffs.
struct Sampler {
    config: SensorsConfig,
    names: Names,
    nvml: nvml::Nvml,
    /// Read only while NVML has no GPU to give.
    wddm: wddm::Wddm,
    cpu: cpu::CpuReader,
    service: service::Source,
    lhm: lhm::Source,
    system: system::SystemReader,
    /// Name of the last foreground process looked up.
    foreground: Option<(u32, Option<String>)>,
    /// What the automatic page switching saw on the last tick.
    seen: Option<Foreground>,
    gate: Gate,
    hold: Hold,
    /// Executable names Windows lists as games, and when they were read.
    games: (HashSet<String>, Option<Instant>),
}

impl Sampler {
    fn new(config: SensorsConfig) -> Self {
        Self {
            names: Names {
                cpu: win::cpu_name(),
                gpu: win::gpu_name(),
            },
            nvml: nvml::Nvml::default(),
            wddm: wddm::Wddm::default(),
            cpu: cpu::CpuReader::default(),
            service: service::Source::default(),
            lhm: lhm::Source::default(),
            system: system::SystemReader::default(),
            foreground: None,
            seen: None,
            gate: Gate::default(),
            hold: Hold::default(),
            games: (HashSet::new(), None),
            config,
        }
    }

    /// Whether the foreground process is a game. Its name and the list of games are only
    /// looked up again when the foreground process changes.
    fn foreground_game(&mut self, pid: Option<u32>) -> bool {
        if let Some(pid) = pid
            && self.foreground.as_ref().is_none_or(|f| f.0 != pid)
        {
            self.foreground = Some((pid, win::process_name(pid)));
            if self.games.1.is_none_or(|at| at.elapsed() >= GAMES_REFRESH) {
                self.games = (win::registered_games(), Some(Instant::now()));
            }
        }
        let name = self.foreground.as_ref().and_then(|f| f.1.as_deref());
        self.gate
            .allows(pid, name, &self.games.0, win::foreground_window().as_ref())
    }

    /// The service's entry for the foreground game, with its executable name.
    fn own_fps(&self, processes: &FpsList, pid: Option<u32>) -> Option<OwnFps> {
        Some(OwnFps {
            process: foreground_entry(processes, pid)?,
            app: self.foreground.as_ref().and_then(|f| f.1.clone()),
        })
    }

    /// The NVIDIA GPU through NVML, else whatever GPU Windows can report on. The second value
    /// says that the reading is the experimental one.
    fn gpu(&mut self) -> (Option<Gpu>, bool) {
        if let Some(gpu) = self.nvml.read() {
            self.wddm.release();
            return (Some(gpu), false);
        }
        match self.wddm.read() {
            Some((gpu, vendor)) => (Some(gpu), vendor != gpu_generic::VENDOR_NVIDIA),
            None => (None, false),
        }
    }

    /// Reads every enabled source once and builds a snapshot.
    fn sample(&mut self) -> Snapshot {
        let (gpu, gpu_experimental) = self.gpu();
        let cpu = self.cpu.read();
        let native = (gpu.is_some() || cpu.is_some()).then(|| Partial {
            gpu: gpu.unwrap_or_default(),
            cpu: cpu.unwrap_or_default(),
        });
        let service = self.service.read();
        let foreground = win::foreground_pid();
        let game = self.foreground_game(foreground);
        let playing = foreground.filter(|_| game);
        self.seen = foreground.and_then(|pid| {
            autopage::observe(
                pid,
                std::process::id(),
                self.foreground.as_ref().and_then(|f| f.1.as_deref()),
                win::foreground_class().as_deref(),
                game,
            )
        });
        let own_fps = self.own_fps(&service.processes, playing);
        let own_fps = self.hold.apply(own_fps, playing, service.fps_state);
        let lhm = self.lhm.read(self.config.lhm_enabled, self.config.lhm_port);
        let mahm = self
            .config
            .afterburner_enabled
            .then(afterburner::read)
            .and_then(Result::ok);
        build_snapshot(
            &Readings {
                native: native.as_ref(),
                gpu_experimental,
                service: service.cpu.as_ref(),
                service_state: service.cpu_state,
                fps_state: service.fps_state,
                own_fps,
                lhm: lhm.as_ref(),
                mahm: mahm.as_ref(),
                system: self.system.read(),
            },
            &self.names,
            win::memory_status(),
        )
    }
}

/// The publishing deadline after `previous`, which was just served at `now`. Counting from the
/// previous deadline keeps small delays from adding up. After a stall longer than a period the
/// schedule starts over, so missed ticks are not sent in a burst.
fn next_deadline(previous: Instant, now: Instant) -> Instant {
    let next = previous + TICK;
    if next > now { next } else { now + TICK }
}

fn sleep_until(at: Instant) {
    std::thread::sleep(at.saturating_duration_since(Instant::now()));
}

/// Starts the 1 Hz sampler on its own thread and returns the receiving side. The value is
/// `None` until the first reading is ready. The thread ends when every receiver is dropped.
/// Each tick also reports the program in front to `foreground` (it never enters a snapshot).
pub fn spawn_sampler(
    mut settings: watch::Receiver<SensorsConfig>,
    foreground: watch::Sender<Option<Foreground>>,
) -> watch::Receiver<Option<Arc<Snapshot>>> {
    let (tx, rx) = watch::channel(None);
    let spawned = std::thread::Builder::new()
        .name("sidedeck-sensors".into())
        .spawn(move || {
            let mut sampler = Sampler::new(settings.borrow_and_update().clone());
            // Sampling runs ahead of the deadline and the send waits for it, so the beat does
            // not depend on how long the sources took.
            let mut deadline = Instant::now() + SAMPLE_LEAD;
            loop {
                sleep_until(deadline - SAMPLE_LEAD);
                // Settings saved from the editor apply on the next tick.
                if settings.has_changed().unwrap_or(false) {
                    sampler.config = settings.borrow_and_update().clone();
                }
                let snapshot = Arc::new(sampler.sample());
                sleep_until(deadline);
                if tx.send(Some(snapshot)).is_err() {
                    break;
                }
                let _ = foreground.send(sampler.seen.take());
                deadline = next_deadline(deadline, Instant::now());
            }
        });
    if let Err(e) = spawned {
        eprintln!("sidedeck: cannot start the sensor thread: {e}");
    }
    rx
}
#[cfg(test)]
mod tests {
    use super::afterburner::tests::build;
    use super::*;

    fn names() -> Names {
        Names {
            cpu: Some("Test CPU".into()),
            gpu: Some("Registry GPU".into()),
        }
    }

    fn sample_data() -> MahmData {
        afterburner::parse(&build(
            &[
                ("GPU temperature", "C", 45.0, 0),
                ("GPU usage", "%", 12.0, 0),
                ("Memory usage", "MB", 2579.0, 0),
                ("Core clock", "MHz", 210.0, 0),
                ("Memory clock", "MHz", 405.0, 0),
                ("Power", "W", 38.5, 0),
                ("Fan speed", "%", 53.0, 0),
                ("Fan tachometer", "RPM", 1001.0, 0),
                ("Power limit", "", 0.0, 0),
                ("No load limit", "", 1.0, 0),
                ("CPU2 usage", "%", 7.0, 1),
                ("CPU1 usage", "%", 13.0, 0),
                ("CPU1 temperature", "C", 59.0, 0),
                ("CPU temperature", "C", 60.0, GPU_INDEX_AGGREGATE),
                ("CPU usage", "%", 5.5, GPU_INDEX_AGGREGATE),
                ("CPU clock", "MHz", 4300.0, GPU_INDEX_AGGREGATE),
                ("CPU power", "W", f32::MAX, GPU_INDEX_AGGREGATE),
            ],
            Some("Afterburner GPU"),
        ))
        .unwrap()
    }

    fn readings<'a>(
        native: Option<&'a Partial>,
        lhm: Option<&'a Partial>,
        mahm: Option<&'a MahmData>,
    ) -> Readings<'a> {
        Readings {
            native,
            gpu_experimental: false,
            service: None,
            service_state: ServiceState::NotInstalled,
            fps_state: FpsService::NotInstalled,
            own_fps: None,
            lhm,
            mahm,
            system: system::System::default(),
        }
    }

    #[test]
    fn afterburner_alone_normalizes_a_full_reading() {
        let data = sample_data();
        let snap = build_snapshot(
            &readings(None, None, Some(&data)),
            &names(),
            Some((32 * 1024 * 1024 * 1024, 12 * 1024 * 1024 * 1024)),
        );
        assert_eq!(snap.gpu.name.as_deref(), Some("Afterburner GPU"));
        assert_eq!(snap.gpu.temp, Some(45.0));
        assert_eq!(snap.gpu.load, Some(12.0));
        assert_eq!(snap.gpu.vram_used, Some(2579.0));
        assert_eq!(snap.gpu.vram_total, Some(8192.0));
        assert_eq!(snap.gpu.power, Some(38.5));
        assert_eq!(snap.gpu.fan_rpm, Some(1001.0));
        assert_eq!(snap.gpu.limits.power, Some(false));
        assert_eq!(snap.gpu.limits.no_load, Some(true));
        assert_eq!(snap.gpu.limits.temp, None);
        assert_eq!(snap.cpu.name.as_deref(), Some("Test CPU"));
        assert_eq!(snap.cpu.load, Some(5.5));
        assert_eq!(snap.cpu.power, None);
        assert_eq!(snap.cpu.cores.len(), 2);
        assert_eq!(snap.cpu.cores[0].load, Some(13.0));
        assert_eq!(snap.cpu.cores[0].temp, Some(59.0));
        assert_eq!(snap.cpu.cores[1].load, Some(7.0));
        assert_eq!(snap.ram.total_mb, Some(32768));
        assert_eq!(snap.ram.used_mb, Some(20480));
        // Only the sensor service measures FPS.
        assert_eq!(snap.fps, Fps::default());
        assert!(snap.sources.afterburner);
        assert!(!snap.sources.native && !snap.sources.lhm);
    }

    #[test]
    fn missing_sources_yield_nulls_and_flags() {
        let snap = build_snapshot(&readings(None, None, None), &names(), None);
        assert_eq!(snap.gpu.name.as_deref(), Some("Registry GPU"));
        assert_eq!(snap.cpu.name.as_deref(), Some("Test CPU"));
        assert_eq!(snap.gpu.temp, None);
        assert!(snap.cpu.cores.is_empty());
        assert_eq!(snap.ram, Ram::default());
        assert_eq!(snap.sources, Sources::default());

        let json = serde_json::to_value(&snap).unwrap();
        assert!(json["gpu"]["temp"].is_null());
        assert!(json["gpu"]["limits"]["noLoad"].is_null());
        assert_eq!(json["sources"]["afterburner"], false);
        assert_eq!(json["sources"]["native"], false);
        assert_eq!(json["sources"]["lhm"], false);
        assert!(json["ram"]["usedMb"].is_null());
    }

    #[test]
    fn system_readings_reach_the_snapshot() {
        let r = Readings {
            system: system::System {
                disk_read: Some(12.5),
                net_down: Some(80.0),
                uptime_hours: Some(3.5),
                disks: vec![system::Disk {
                    drive: "C:".into(),
                    free_gb: 100.0,
                    total_gb: 500.0,
                    system: true,
                }],
                ..system::System::default()
            },
            ..readings(None, None, None)
        };
        let json = serde_json::to_value(build_snapshot(&r, &names(), None)).unwrap();
        assert_eq!(json["system"]["diskRead"], 12.5);
        assert!(json["system"]["diskWrite"].is_null());
        assert_eq!(json["system"]["netDown"], 80.0);
        assert_eq!(json["system"]["uptimeHours"], 3.5);
        assert_eq!(json["system"]["disks"][0]["drive"], "C:");
        assert_eq!(json["system"]["disks"][0]["freeGb"], 100.0);
        // Present even when nothing could be read.
        let empty =
            serde_json::to_value(build_snapshot(&readings(None, None, None), &names(), None))
                .unwrap();
        assert_eq!(empty["system"]["disks"], serde_json::json!([]));
    }

    #[test]
    fn power_in_percent_is_ignored() {
        let data = afterburner::parse(&build(&[("Power", "%", 80.0, 0)], None)).unwrap();
        assert_eq!(normalize_gpu(&data).power, None);
    }

    #[test]
    fn core_metric_parses_thread_entries() {
        assert_eq!(core_metric("CPU12 usage"), Some((12, "usage")));
        assert_eq!(core_metric("CPU usage"), None);
        assert_eq!(core_metric("CPUx usage"), None);
        assert_eq!(core_metric("GPU usage"), None);
    }

    fn native() -> Partial {
        Partial {
            gpu: Gpu {
                name: Some("Native GPU".into()),
                temp: Some(50.0),
                load: Some(20.0),
                limits: Limits {
                    power: Some(true),
                    voltage: None,
                    ..Limits::default()
                },
                ..Gpu::default()
            },
            cpu: Cpu {
                load: Some(11.0),
                clock: Some(4000.0),
                cores: vec![
                    Core {
                        load: Some(10.0),
                        ..Core::default()
                    },
                    Core {
                        load: Some(12.0),
                        ..Core::default()
                    },
                ],
                ..Cpu::default()
            },
        }
    }

    fn lhm_partial() -> Partial {
        Partial {
            gpu: Gpu {
                name: Some("LHM GPU".into()),
                temp: Some(51.0),
                fan_rpm: Some(1200.0),
                limits: Limits {
                    voltage: Some(false),
                    power: Some(false),
                    ..Limits::default()
                },
                ..Gpu::default()
            },
            cpu: Cpu {
                temp: Some(61.0),
                power: Some(47.0),
                load: Some(99.0),
                ..Cpu::default()
            },
        }
    }

    #[test]
    fn native_wins_over_lhm_which_wins_over_afterburner() {
        let (n, l, data) = (native(), lhm_partial(), sample_data());
        let snap = build_snapshot(&readings(Some(&n), Some(&l), Some(&data)), &names(), None);
        // GPU: native > LHM > Afterburner, field by field.
        assert_eq!(snap.gpu.name.as_deref(), Some("Native GPU"));
        assert_eq!(snap.gpu.temp, Some(50.0));
        assert_eq!(snap.gpu.load, Some(20.0));
        assert_eq!(snap.gpu.fan_rpm, Some(1200.0));
        assert_eq!(snap.gpu.power, Some(38.5));
        assert_eq!(snap.gpu.limits.power, Some(true));
        assert_eq!(snap.gpu.limits.voltage, Some(false));
        assert_eq!(snap.gpu.limits.no_load, Some(true));
        // CPU: temperature and power come from LHM (native has none), load stays native.
        assert_eq!(snap.cpu.temp, Some(61.0));
        assert_eq!(snap.cpu.power, Some(47.0));
        assert_eq!(snap.cpu.load, Some(11.0));
        assert_eq!(snap.cpu.clock, Some(4000.0));
        // Native threads keep their load, Afterburner adds the per-thread temperature.
        assert_eq!(snap.cpu.cores.len(), 2);
        assert_eq!(snap.cpu.cores[0].load, Some(10.0));
        assert_eq!(snap.cpu.cores[0].temp, Some(59.0));
        assert_eq!(snap.cpu.cores[1].load, Some(12.0));
        assert_eq!(snap.cpu.name.as_deref(), Some("Test CPU"));
        assert!(snap.sources.native && snap.sources.lhm && snap.sources.afterburner);
    }

    /// What the reader of a non-NVIDIA GPU delivers, next to the native CPU readings.
    fn generic() -> Partial {
        Partial {
            gpu: Gpu {
                name: Some("Generic GPU".into()),
                temp: Some(70.0),
                load: Some(80.0),
                vram_total: Some(4096.0),
                fan_rpm: Some(0.0),
                ..Gpu::default()
            },
            cpu: native().cpu,
        }
    }

    fn experimental_snapshot(lhm: Option<&Partial>, mahm: Option<&MahmData>) -> Snapshot {
        let generic = generic();
        let r = Readings {
            gpu_experimental: true,
            ..readings(Some(&generic), lhm, mahm)
        };
        build_snapshot(&r, &names(), None)
    }

    #[test]
    fn experimental_gpu_readings_give_way_to_afterburner() {
        let data = sample_data();
        let snap = experimental_snapshot(None, Some(&data));
        assert_eq!(snap.gpu.name.as_deref(), Some("Afterburner GPU"));
        assert_eq!(snap.gpu.temp, Some(45.0));
        assert_eq!(snap.gpu.load, Some(12.0));
        assert_eq!(snap.gpu.vram_total, Some(8192.0));
        assert_eq!(snap.gpu.fan_rpm, Some(1001.0));
        // Afterburner has everything the generic reading had, so nothing of it is shown.
        assert!(!snap.sources.gpu_experimental);
        // The native CPU readings keep their priority.
        assert_eq!(snap.cpu.load, Some(11.0));
        assert!(snap.sources.native);
    }

    #[test]
    fn experimental_gpu_readings_fill_only_the_gaps() {
        let lhm = lhm_partial();
        let snap = experimental_snapshot(Some(&lhm), None);
        assert_eq!(snap.gpu.name.as_deref(), Some("LHM GPU"));
        assert_eq!(snap.gpu.temp, Some(51.0));
        assert_eq!(snap.gpu.fan_rpm, Some(1200.0));
        assert_eq!(snap.gpu.load, Some(80.0));
        assert_eq!(snap.gpu.vram_total, Some(4096.0));
        assert!(snap.sources.gpu_experimental);
    }

    #[test]
    fn experimental_gpu_readings_stand_alone() {
        let snap = experimental_snapshot(None, None);
        assert_eq!(snap.gpu, generic().gpu);
        assert!(snap.sources.gpu_experimental);
        // A name by itself is not worth a notice.
        let mut name_only = Partial::default();
        name_only.gpu.name = Some("Generic GPU".into());
        let r = Readings {
            gpu_experimental: true,
            ..readings(Some(&name_only), None, None)
        };
        assert!(!build_snapshot(&r, &names(), None).sources.gpu_experimental);
    }

    #[test]
    fn nvidia_readings_stay_first() {
        let (n, l, data) = (native(), lhm_partial(), sample_data());
        let snap = build_snapshot(&readings(Some(&n), Some(&l), Some(&data)), &names(), None);
        assert_eq!(snap.gpu.temp, Some(50.0));
        assert_eq!(snap.gpu.load, Some(20.0));
        assert!(!snap.sources.gpu_experimental);
    }

    #[test]
    fn the_service_beats_the_third_party_sources_for_cpu_readings() {
        let (l, data) = (lhm_partial(), sample_data());
        let mut service = Partial::default();
        service.cpu.temp = Some(55.0);
        let r = Readings {
            service: Some(&service),
            service_state: ServiceState::Ok,
            ..readings(None, Some(&l), Some(&data))
        };
        let snap = build_snapshot(&r, &names(), None);
        assert_eq!(snap.cpu.temp, Some(55.0));
        // What the service misses still comes from the others.
        assert_eq!(snap.cpu.power, Some(47.0));
        assert_eq!(snap.sources.cpu_service, ServiceState::Ok);
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["sources"]["cpuService"], "ok");
    }

    #[test]
    fn lhm_beats_afterburner_for_cpu_temperature() {
        let (l, data) = (lhm_partial(), sample_data());
        let snap = build_snapshot(&readings(None, Some(&l), Some(&data)), &names(), None);
        assert_eq!(snap.cpu.temp, Some(61.0));
        assert_eq!(snap.cpu.load, Some(99.0));
        assert!(!snap.sources.native);
    }

    #[test]
    fn merge_fills_threads_beyond_the_first_source() {
        let mut first = Partial::default();
        first.cpu.cores = vec![Core {
            load: Some(1.0),
            ..Core::default()
        }];
        let mut second = Partial::default();
        second.cpu.cores = vec![
            Core {
                load: Some(9.0),
                temp: Some(40.0),
                clock: None,
            },
            Core {
                load: Some(2.0),
                ..Core::default()
            },
        ];
        let merged = merge(&[&first, &second]);
        assert_eq!(merged.cpu.cores.len(), 2);
        assert_eq!(merged.cpu.cores[0].load, Some(1.0));
        assert_eq!(merged.cpu.cores[0].temp, Some(40.0));
        assert_eq!(merged.cpu.cores[1].load, Some(2.0));
        assert_eq!(merge(&[]), Partial::default());
    }

    #[test]
    fn registry_name_only_fills_a_gap() {
        let n = native();
        let snap = build_snapshot(&readings(Some(&n), None, None), &names(), None);
        assert_eq!(snap.gpu.name.as_deref(), Some("Native GPU"));
        let snap = build_snapshot(&readings(None, None, None), &names(), None);
        assert_eq!(snap.gpu.name.as_deref(), Some("Registry GPU"));
    }

    fn list(pids: &[u32]) -> FpsList {
        let mut list = FpsList::default();
        for &pid in pids {
            list.push(ProcessFps {
                pid,
                fps: pid as f32 + 0.04,
                avg: Some(100.0),
                low1: Some(80.06),
            });
        }
        list
    }

    #[test]
    fn only_the_foreground_process_is_picked() {
        let processes = list(&[10, 20]);
        assert_eq!(foreground_entry(&processes, Some(20)).unwrap().pid, 20);
        assert_eq!(foreground_entry(&processes, Some(30)), None);
        assert_eq!(foreground_entry(&processes, None), None);
    }

    #[test]
    fn fps_comes_only_from_the_service_measurement() {
        let own = OwnFps {
            process: list(&[60]).as_slice()[0],
            app: Some("game.exe".into()),
        };
        let r = Readings {
            own_fps: Some(own),
            fps_state: FpsService::Ok,
            ..readings(None, None, None)
        };
        let fps = build_snapshot(&r, &names(), None).fps;
        assert_eq!(
            (fps.value, fps.avg, fps.low, fps.app.as_deref()),
            (Some(60.0), Some(100.0), Some(80.1), Some("game.exe"))
        );
        // Without the service there is no value, not zero.
        let json =
            serde_json::to_value(build_snapshot(&readings(None, None, None), &names(), None))
                .unwrap();
        assert!(json["fps"]["value"].is_null());
    }

    #[test]
    fn a_short_gap_keeps_the_last_value_of_the_same_process_only() {
        let own = |pid| {
            Some(OwnFps {
                process: list(&[pid]).as_slice()[0],
                app: None,
            })
        };
        let ok = FpsService::Ok;
        let mut hold = Hold::default();
        assert_eq!(hold.apply(None, Some(10), ok), None);
        assert_eq!(hold.apply(own(10), Some(10), ok), own(10));
        assert_eq!(hold.apply(None, Some(10), ok), own(10));
        assert_eq!(hold.apply(None, Some(10), ok), own(10));
        assert_eq!(hold.apply(None, Some(10), ok), None);
        assert_eq!(hold.apply(None, Some(10), ok), None);
        // A new entry starts the count again.
        hold.apply(own(10), Some(10), ok);
        hold.apply(None, Some(10), ok);
        hold.apply(own(10), Some(10), ok);
        hold.apply(None, Some(10), ok);
        assert_eq!(hold.apply(None, Some(10), ok), own(10));
        // Never to another process, no game in front, or a service that stopped measuring.
        for (pid, state) in [
            (Some(20), ok),
            (None, ok),
            (Some(10), FpsService::Error),
            (Some(10), FpsService::Waiting),
        ] {
            hold.apply(own(10), Some(10), ok);
            assert_eq!(hold.apply(None, pid, state), None);
            assert_eq!(hold.apply(None, Some(10), ok), None);
        }
    }

    #[test]
    fn uneven_work_does_not_shift_the_schedule() {
        let start = Instant::now();
        let mut deadline = start;
        for (tick, late_ms) in [0, 260, 3, 900, 0, 999].into_iter().enumerate() {
            assert_eq!(deadline, start + TICK * tick as u32);
            deadline = next_deadline(deadline, deadline + Duration::from_millis(late_ms));
        }
    }

    #[test]
    fn a_long_stall_skips_the_missed_ticks() {
        let start = Instant::now();
        let woke = start + Duration::from_millis(3_600_250);
        let next = next_deadline(start, woke);
        assert_eq!(next, woke + TICK);
        assert_eq!(next_deadline(next, next), next + TICK);
        assert_eq!(next_deadline(start, start + TICK), start + TICK * 2);
    }

    /// Manual check against the real machine: `cargo test live_snapshot -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real hardware"]
    fn live_snapshot() {
        let mut sampler = Sampler::new(SensorsConfig::default());
        for _ in 0..4 {
            std::thread::sleep(Duration::from_secs(1));
            println!("{}", serde_json::to_string(&sampler.sample()).unwrap());
        }
    }
}
