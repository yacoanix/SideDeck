//! The fixed list of sensors an indicator may show. This is the single source of truth: the
//! config validator only accepts these ids, and the editor reads the same table through the
//! `sensor_catalog` command (the TypeScript `SensorId` union mirrors it and a test keeps both in
//! sync).

use serde::{Deserialize, Serialize};

/// What a sensor delivers, which decides the indicator styles it can drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SensorKind {
    /// One number.
    Num,
    /// One number per CPU thread or per drive.
    Multi,
    /// On/off flags (the GPU limit reasons).
    Flags,
    /// A short text (a device or application name).
    Text,
}

/// Group shown in the editor's sensor list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SensorGroup {
    Gpu,
    Cpu,
    Memory,
    Fps,
    System,
}

/// Catalogue entry of one sensor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorInfo {
    pub id: SensorId,
    pub group: SensorGroup,
    pub kind: SensorKind,
    /// Unit of the displayed value (empty for flags and text).
    pub unit: &'static str,
    /// Suggested range of an indicator on this sensor.
    pub min: f64,
    pub max: f64,
    /// Decimal places of the displayed value.
    pub decimals: u8,
    /// `false` for sensors announced but not delivered yet; the editor greys them out.
    pub available: bool,
}

macro_rules! sensors {
    ($( $variant:ident, $id:literal, $group:ident, $kind:ident, $unit:literal,
        $min:literal, $max:literal, $dec:literal, $avail:literal; )*) => {
        /// Every sensor id a config may name. Anything else is rejected.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum SensorId {
            $( #[serde(rename = $id)] $variant, )*
        }

        /// The whole catalogue, in display order.
        pub const SENSORS: &[SensorInfo] = &[
            $( SensorInfo {
                id: SensorId::$variant,
                group: SensorGroup::$group,
                kind: SensorKind::$kind,
                unit: $unit,
                min: $min,
                max: $max,
                decimals: $dec,
                available: $avail,
            }, )*
        ];

        impl SensorId {
            /// The id as written in `config.json` and in the TypeScript union.
            pub fn as_str(self) -> &'static str {
                match self { $( Self::$variant => $id, )* }
            }
        }
    };
}

sensors! {
    // GPU
    GpuTemp,     "gpu.temp",       Gpu,    Num,   "\u{b0}C", 0.0, 100.0,   0, true;
    GpuLoad,     "gpu.load",       Gpu,    Num,   "%",       0.0, 100.0,   0, true;
    GpuClock,    "gpu.clock",      Gpu,    Num,   "MHz",     0.0, 3000.0,  0, true;
    GpuMemClock, "gpu.memclock",   Gpu,    Num,   "MHz",     0.0, 14000.0, 0, true;
    GpuPower,    "gpu.power",      Gpu,    Num,   "W",       0.0, 350.0,   0, true;
    GpuFan,      "gpu.fan",        Gpu,    Num,   "%",       0.0, 100.0,   0, true;
    GpuFanRpm,   "gpu.fanrpm",     Gpu,    Num,   "rpm",     0.0, 3500.0,  0, true;
    GpuVram,     "gpu.vram",       Gpu,    Num,   "GB",      0.0, 12.0,    1, true;
    GpuLimits,   "gpu.limits",     Gpu,    Flags, "",        0.0, 1.0,     0, true;
    GpuName,     "gpu.name",       Gpu,    Text,  "",        0.0, 1.0,     0, true;
    GpuHotspot,  "gpu.hot",        Gpu,    Num,   "\u{b0}C", 0.0, 120.0,   0, false;
    GpuMemTemp,  "gpu.memtemp",    Gpu,    Num,   "\u{b0}C", 0.0, 120.0,   0, false;
    // CPU
    CpuTemp,     "cpu.temp",       Cpu,    Num,   "\u{b0}C", 0.0, 100.0,   0, true;
    CpuLoad,     "cpu.load",       Cpu,    Num,   "%",       0.0, 100.0,   0, true;
    CpuClock,    "cpu.clock",      Cpu,    Num,   "MHz",     0.0, 5500.0,  0, true;
    CpuPower,    "cpu.power",      Cpu,    Num,   "W",       0.0, 200.0,   0, true;
    CpuCores,    "cpu.cores",      Cpu,    Multi, "%",       0.0, 100.0,   0, true;
    CpuCoresTemp,  "cpu.cores.temp",  Cpu, Multi, "\u{b0}C", 0.0, 100.0,   0, true;
    CpuCoresClock, "cpu.cores.clock", Cpu, Multi, "MHz",     0.0, 5500.0,  0, true;
    CpuName,     "cpu.name",       Cpu,    Text,  "",        0.0, 1.0,     0, true;
    CpuPackage,  "cpu.pkg",        Cpu,    Num,   "\u{b0}C", 0.0, 100.0,   0, false;
    CpuCcdPower, "cpu.ccdp",       Cpu,    Num,   "W",       0.0, 200.0,   0, false;
    // Memory
    Ram,         "ram",            Memory, Num,   "GB",      0.0, 32.0,    1, true;
    // FPS
    Fps,         "fps",            Fps,    Num,   "FPS",     0.0, 240.0,   0, true;
    FpsApp,      "fps.app",        Fps,    Text,  "",        0.0, 1.0,     0, true;
    FpsAvg,      "fps.avg",        Fps,    Num,   "FPS",     0.0, 240.0,   0, true;
    FpsLow,      "fps.low",        Fps,    Num,   "FPS",     0.0, 240.0,   0, true;
    FpsLow01,    "fps.low01",      Fps,    Num,   "FPS",     0.0, 240.0,   0, false;
    FpsFrametime, "fps.ft",        Fps,    Num,   "ms",      0.0, 50.0,    1, false;
    // System
    DiskRead,    "sys.dr",         System, Num,   "MB/s",    0.0, 500.0,   0, true;
    DiskWrite,   "sys.dw",         System, Num,   "MB/s",    0.0, 500.0,   0, true;
    DiskFree,    "sys.free",       System, Num,   "GB",      0.0, 1000.0,  0, true;
    Disks,       "sys.disks",      System, Multi, "%",       0.0, 100.0,   0, true;
    NetDown,     "sys.nd",         System, Num,   "Mb/s",    0.0, 1000.0,  0, true;
    NetUp,       "sys.nu",         System, Num,   "Mb/s",    0.0, 1000.0,  0, true;
    Uptime,      "sys.up",         System, Num,   "h",       0.0, 168.0,   0, true;
    // Drawn from the tablet's own clock; the PC sends nothing for it.
    Clock,       "sys.clock",      System, Text,  "",        0.0, 1.0,     0, true;
}

impl SensorId {
    /// The catalogue entry of this sensor.
    pub fn info(self) -> &'static SensorInfo {
        // The table is generated from the enum, so every id is present exactly once.
        SENSORS.iter().find(|s| s.id == self).unwrap_or(&SENSORS[0])
    }

    pub fn kind(self) -> SensorKind {
        self.info().kind
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_round_trip_through_json() {
        let mut seen = HashSet::new();
        for info in SENSORS {
            assert!(
                seen.insert(info.id.as_str()),
                "duplicate {}",
                info.id.as_str()
            );
            let json = serde_json::to_string(&info.id).unwrap();
            assert_eq!(json, format!("\"{}\"", info.id.as_str()));
            assert_eq!(serde_json::from_str::<SensorId>(&json).unwrap(), info.id);
            assert_eq!(info.id.info().id, info.id);
            assert!(info.min < info.max, "{}", info.id.as_str());
        }
    }

    #[test]
    fn unknown_ids_do_not_parse() {
        for bad in ["\"gpu.nope\"", "\"\"", "\"GPU.TEMP\"", "5", "null"] {
            assert!(serde_json::from_str::<SensorId>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn announced_sensors_are_marked_unavailable() {
        for id in [
            SensorId::FpsLow01,
            SensorId::FpsFrametime,
            SensorId::CpuPackage,
            SensorId::CpuCcdPower,
            SensorId::GpuHotspot,
            SensorId::GpuMemTemp,
        ] {
            assert!(!id.info().available, "{}", id.as_str());
        }
        assert!(SensorId::DiskRead.info().available);
    }

    /// The TypeScript union in `src/lib/api/config.ts` must list exactly these ids.
    #[test]
    fn typescript_union_matches_the_catalogue() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/lib/api/config.ts");
        let text = std::fs::read_to_string(path).unwrap();
        let start = text.find("export type SensorId").expect("SensorId type");
        let end = start + text[start..].find(';').unwrap();
        let block = &text[start..end];
        let listed: HashSet<&str> = block.split('"').skip(1).step_by(2).collect();
        let expected: HashSet<&str> = SENSORS.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(listed, expected);
    }
}
