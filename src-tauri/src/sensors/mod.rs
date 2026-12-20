//! Sensor snapshot: hardware readings normalized from MSI Afterburner, RTSS and Windows,
//! sampled once per second.

pub mod afterburner;
pub mod rtss;
mod win;

use afterburner::{GPU_INDEX_AGGREGATE, MahmData, MahmError};
use rtss::{AppFps, RtssError};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

const BYTES_PER_MB: u64 = 1024 * 1024;
/// GPU readings come from the first GPU of the Afterburner mapping.
const PRIMARY_GPU: u32 = 0;

/// Everything the panel can display, as sent over the WebSocket. Missing values are `null`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub gpu: Gpu,
    pub cpu: Cpu,
    pub ram: Ram,
    pub fps: Fps,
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
    pub app: Option<String>,
}

/// Which data sources currently answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sources {
    pub afterburner: bool,
    pub rtss: bool,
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

fn normalize_gpu(data: &MahmData, names: &Names) -> Gpu {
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
        name: data.gpu_name.clone().or_else(|| names.gpu.clone()),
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

fn normalize_cpu(data: &MahmData, names: &Names) -> Cpu {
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
        name: names.cpu.clone(),
        temp: v("CPU temperature"),
        load: v("CPU usage"),
        clock: v("CPU clock"),
        power: v("CPU power"),
        cores: cores.into_values().collect(),
    }
}

/// Combines the raw readings into a [`Snapshot`]. Pure: all I/O happens in the caller.
pub fn build_snapshot(
    mahm: &Result<MahmData, MahmError>,
    fps: &Result<Option<AppFps>, RtssError>,
    names: &Names,
    ram: Option<(u64, u64)>,
) -> Snapshot {
    let (gpu, cpu) = match mahm {
        Ok(data) => (normalize_gpu(data, names), normalize_cpu(data, names)),
        Err(_) => (
            Gpu {
                name: names.gpu.clone(),
                ..Gpu::default()
            },
            Cpu {
                name: names.cpu.clone(),
                ..Cpu::default()
            },
        ),
    };
    let fps_out = match fps {
        Ok(Some(app)) => Fps {
            value: Some(app.fps),
            app: Some(app.app.clone()),
        },
        _ => Fps::default(),
    };
    Snapshot {
        gpu,
        cpu,
        ram: Ram {
            used_mb: ram.map(|(total, avail)| total.saturating_sub(avail) / BYTES_PER_MB),
            total_mb: ram.map(|(total, _)| total / BYTES_PER_MB),
        },
        fps: fps_out,
        sources: Sources {
            afterburner: mahm.is_ok(),
            rtss: fps.is_ok(),
        },
    }
}

/// Reads every source once and builds a snapshot.
pub fn sample(names: &Names) -> Snapshot {
    build_snapshot(
        &afterburner::read(),
        &rtss::read(),
        names,
        win::memory_status(),
    )
}

/// Spawns the 1 Hz sampler on the async runtime and returns the receiving side. The value is
/// `None` until the first reading is ready. The sampler
/// stops when every receiver is dropped.
pub fn spawn_sampler() -> watch::Receiver<Option<Arc<Snapshot>>> {
    let (tx, rx) = watch::channel(None);
    tauri::async_runtime::spawn(async move {
        let names = Names {
            cpu: win::cpu_name(),
            gpu: win::gpu_name(),
        };
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let names = names.clone();
            let Ok(snapshot) = tauri::async_runtime::spawn_blocking(move || sample(&names)).await
            else {
                continue;
            };
            if tx.send(Some(Arc::new(snapshot))).is_err() {
                break;
            }
        }
    });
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

    #[test]
    fn normalizes_a_full_reading() {
        let fps = Ok(Some(AppFps {
            fps: 143.9,
            app: "game.exe".into(),
        }));
        let snap = build_snapshot(
            &Ok(sample_data()),
            &fps,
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
        assert_eq!(snap.fps.value, Some(143.9));
        assert_eq!(snap.fps.app.as_deref(), Some("game.exe"));
        assert!(snap.sources.afterburner && snap.sources.rtss);
    }

    #[test]
    fn missing_sources_yield_nulls_and_flags() {
        let snap = build_snapshot(
            &Err(MahmError::Unavailable),
            &Err(RtssError::Unavailable),
            &names(),
            None,
        );
        assert_eq!(snap.gpu.name.as_deref(), Some("Registry GPU"));
        assert_eq!(snap.gpu.temp, None);
        assert!(snap.cpu.cores.is_empty());
        assert_eq!(snap.ram, Ram::default());
        assert!(!snap.sources.afterburner && !snap.sources.rtss);

        let json = serde_json::to_value(&snap).unwrap();
        assert!(json["gpu"]["temp"].is_null());
        assert!(json["gpu"]["limits"]["noLoad"].is_null());
        assert_eq!(json["sources"]["afterburner"], false);
        assert!(json["ram"]["usedMb"].is_null());
    }

    #[test]
    fn rtss_up_without_hooked_app_is_not_an_error() {
        let snap = build_snapshot(&Err(MahmError::Closing), &Ok(None), &names(), None);
        assert!(!snap.sources.afterburner);
        assert!(snap.sources.rtss);
        assert_eq!(snap.fps, Fps::default());
    }

    #[test]
    fn power_in_percent_is_ignored() {
        let data = afterburner::parse(&build(&[("Power", "%", 80.0, 0)], None)).unwrap();
        assert_eq!(normalize_gpu(&data, &names()).power, None);
    }

    #[test]
    fn core_metric_parses_thread_entries() {
        assert_eq!(core_metric("CPU12 usage"), Some((12, "usage")));
        assert_eq!(core_metric("CPU usage"), None);
        assert_eq!(core_metric("CPUx usage"), None);
        assert_eq!(core_metric("GPU usage"), None);
    }
}
