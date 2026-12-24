//! Which CPUs are read and how their registers are decoded. Pure, apart from [`detect`].
//!
//! AMD: Linux `drivers/hwmon/k10temp.c` (models, temperature, Tctl offsets) and `intel_rapl`
//! / LibreHardwareMonitor `Amd17Cpu` (RAPL registers).
//!
//! Intel (experimental: never run on hardware), from Linux v6.18:
//! - Models: `rapl_ids` in `drivers/powercap/intel_rapl_common.c` (client Core entries only),
//!   numbers from `arch/x86/include/asm/intel-family.h`.
//! - Temperature: `drivers/thermal/intel/intel_tcc.c`. `IA32_PACKAGE_THERM_STATUS`: bit 31
//!   reading valid, digital readout from bit 16 (7 or 8 bits by model, `temp_masks`) in degrees
//!   below TjMax. `MSR_TEMPERATURE_TARGET`: TjMax in bits 23:16. The TCC offset (bits 24 and up)
//!   only moves the throttling point, not the reference of the readout, so it is not applied.
//! - Power: `rapl_check_unit_core` in `intel_rapl_common.c`: energy unit 1 / 2^ESU J, ESU in
//!   bits 12:8 of `MSR_RAPL_POWER_UNIT`; `MSR_PKG_ENERGY_STATUS` counts in bits 31:0. The Atom
//!   models with another unit rule (`rapl_check_unit_atom`) are not in the list.

/// Reported (Tctl) temperature, SMN.
pub const SMN_TCTL: u32 = 0x0005_9800;
pub const MSR_AMD_RAPL_POWER_UNIT: u32 = 0xC001_0299;
pub const MSR_AMD_PACKAGE_ENERGY: u32 = 0xC001_029B;
pub const MSR_IA32_PACKAGE_THERM_STATUS: u32 = 0x1B1;
pub const MSR_TEMPERATURE_TARGET: u32 = 0x1A2;
pub const MSR_RAPL_POWER_UNIT: u32 = 0x606;
pub const MSR_PKG_ENERGY_STATUS: u32 = 0x611;

const RANGE_SEL: u32 = 1 << 19;
const TJ_SEL: u32 = 0b11 << 16;
const READING_VALID: u32 = 1 << 31;
/// TjMax of client Core parts is around 100; anything far from that is not believed.
const TJ_MAX_RANGE: std::ops::RangeInclusive<u32> = 70..=125;
/// CPUID leaf 6 EAX: digital thermal sensor and package thermal management.
const DTS: u32 = 1 << 0;
const PTM: u32 = 1 << 6;

/// A CPU the service knows how to read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Supported {
    Amd {
        /// Degrees that Tctl reads above the real temperature.
        tctl_offset: f32,
    },
    /// Experimental.
    Intel {
        /// Width of the package digital readout, `pkg_digital_readout` in `intel_tcc.c`.
        readout_mask: u32,
    },
}

/// `(family, model)` from CPUID leaf 1 EAX.
pub fn family_model(eax: u32) -> (u32, u32) {
    let base_family = (eax >> 8) & 0xF;
    let mut family = base_family;
    let mut model = (eax >> 4) & 0xF;
    if base_family == 0xF {
        family += (eax >> 20) & 0xFF;
    }
    if base_family == 0xF || base_family == 6 {
        model |= ((eax >> 16) & 0xF) << 4;
    }
    (family, model)
}

/// The models k10temp names explicitly. Anything else is left alone.
fn known_model(family: u32, model: u32) -> bool {
    match family {
        0x17 => matches!(
            model,
            0x01 | 0x08 | 0x11 | 0x18 | 0x31 | 0x47 | 0x60 | 0x68 | 0x71 | 0xA0..=0xAF
        ),
        0x19 => matches!(
            model,
            0x00 | 0x01 | 0x08 | 0x10..=0x1F | 0x21 | 0x40..=0x7F | 0xA0..=0xAF
        ),
        0x1A => matches!(model, 0x00..=0x1F | 0x40..=0x4F),
        _ => false,
    }
}

/// k10temp's `tctl_offset_table`, all family 17h.
fn tctl_offset(family: u32, brand: &str) -> f32 {
    const OFFSETS: [(&str, f32); 6] = [
        ("AMD Ryzen 5 1600X", 20.0),
        ("AMD Ryzen 7 1700X", 20.0),
        ("AMD Ryzen 7 1800X", 20.0),
        ("AMD Ryzen 7 2700X", 10.0),
        ("AMD Ryzen Threadripper 19", 27.0),
        ("AMD Ryzen Threadripper 29", 27.0),
    ];
    OFFSETS
        .iter()
        .find(|(name, _)| family == 0x17 && brand.contains(name))
        .map_or(0.0, |(_, offset)| *offset)
}

/// Client Core models from Sandy Bridge on, with the readout mask of each.
fn intel_readout_mask(family: u32, model: u32) -> Option<u32> {
    if family != 6 {
        return None;
    }
    match model {
        // Sandy Bridge, Ivy Bridge, Haswell, Broadwell, Skylake, Kaby/Coffee Lake, Comet Lake,
        // Cannon Lake, Ice Lake, Rocket Lake.
        0x2A | 0x3A | 0x3C | 0x45 | 0x46 | 0x3D | 0x47 | 0x4E | 0x5E | 0x8E | 0x9E | 0xA5
        | 0xA6 | 0x66 | 0x7D | 0x7E | 0xA7 => Some(0x7F),
        // Tiger Lake, Alder Lake, Raptor Lake.
        0x8C | 0x8D | 0x97 | 0x9A | 0xB7 | 0xBA | 0xBF => Some(0xFF),
        // Meteor, Arrow, Lunar, Panther and Bartlett Lake: the default of `intel_tcc.c`.
        0xAA | 0xAC | 0xB5 | 0xC5 | 0xC6 | 0xBD | 0xCC | 0xD7 => Some(0xFF),
        _ => None,
    }
}

/// `thermal` is CPUID leaf 6 EAX, zero when there is no such leaf. The hypervisor bit is not
/// looked at: Windows sets it on real machines that run Hyper-V or memory integrity. Virtual
/// machines normally do not report the thermal bits.
pub fn identify(vendor: &[u8; 12], signature: u32, thermal: u32, brand: &str) -> Option<Supported> {
    let (family, model) = family_model(signature);
    match vendor {
        b"AuthenticAMD" => known_model(family, model).then(|| Supported::Amd {
            tctl_offset: tctl_offset(family, brand),
        }),
        b"GenuineIntel" if thermal & (DTS | PTM) == DTS | PTM => {
            intel_readout_mask(family, model).map(|readout_mask| Supported::Intel { readout_mask })
        }
        _ => None,
    }
}

/// The CPU of this machine, if supported.
pub fn detect() -> Option<Supported> {
    use std::arch::x86_64::__cpuid;
    let base = __cpuid(0);
    let mut vendor = [0u8; 12];
    vendor[0..4].copy_from_slice(&base.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&base.edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&base.ecx.to_le_bytes());
    let mut brand = Vec::with_capacity(48);
    if __cpuid(0x8000_0000).eax >= 0x8000_0004 {
        for leaf in 0x8000_0002..=0x8000_0004 {
            let r = __cpuid(leaf);
            for register in [r.eax, r.ebx, r.ecx, r.edx] {
                brand.extend_from_slice(&register.to_le_bytes());
            }
        }
    }
    let thermal = if base.eax >= 6 { __cpuid(6).eax } else { 0 };
    identify(
        &vendor,
        __cpuid(1).eax,
        thermal,
        &String::from_utf8_lossy(&brand),
    )
}

/// Tctl in degrees Celsius.
pub fn tctl_celsius(raw: u32) -> f32 {
    let mut milli = (raw >> 21) as i32 * 125;
    if raw & RANGE_SEL != 0 || raw & TJ_SEL == TJ_SEL {
        milli -= 49_000;
    }
    milli as f32 / 1000.0
}

/// Intel package temperature from the two registers; `None` when the reading is flagged
/// invalid or anything does not make sense.
pub fn package_celsius(status: u64, target: u64, readout_mask: u32) -> Option<f32> {
    let status = status as u32;
    let tj_max = (target as u32 >> 16) & 0xFF;
    if status & READING_VALID == 0 || !TJ_MAX_RANGE.contains(&tj_max) {
        return None;
    }
    tj_max
        .checked_sub((status >> 16) & readout_mask)
        .filter(|&celsius| celsius > 0)
        .map(|celsius| celsius as f32)
}

/// Joules per energy counter increment: 1 / 2^ESU, ESU = bits 12:8.
pub fn energy_unit_joules(unit_msr: u64) -> Option<f64> {
    let esu = ((unit_msr >> 8) & 0x1F) as i32;
    (esu != 0).then(|| 0.5f64.powi(esu))
}

/// Watts between two readings of the 32-bit counter (at most one wrap).
pub fn watts(previous: u32, current: u32, unit_joules: f64, seconds: f64) -> Option<f32> {
    let delta = current.wrapping_sub(previous);
    (delta != 0 && seconds > 0.0).then(|| (f64::from(delta) * unit_joules / seconds) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMD: &[u8; 12] = b"AuthenticAMD";
    const INTEL: &[u8; 12] = b"GenuineIntel";

    #[test]
    fn identifies_supported_models_only() {
        let brand = "AMD Ryzen 7 3700X 8-Core Processor";
        assert_eq!(family_model(0x0087_0F10), (0x17, 0x71));
        assert_eq!(
            identify(AMD, 0x0087_0F10, 0, brand),
            Some(Supported::Amd { tctl_offset: 0.0 })
        );
        // Family 19h model 21h (Zen 3 desktop) and 1Ah model 44h.
        assert!(identify(AMD, 0x00A2_0F10, 0, "").is_some());
        assert!(identify(AMD, 0x00B4_0F40, 0, "").is_some());
        // Family 15h, an unlisted 17h model, family 1Bh and an AMD signature on Intel.
        assert_eq!(identify(AMD, 0x0060_0F12, 0, ""), None);
        assert_eq!(identify(AMD, 0x0089_0F10, 0, ""), None);
        assert_eq!(identify(AMD, 0x00C0_0F00, 0, ""), None);
        assert_eq!(identify(INTEL, 0x0087_0F10, DTS | PTM, ""), None);
    }

    #[test]
    fn identifies_listed_intel_core_models() {
        // Leaf 6 EAX as a desktop Core reports it.
        let thermal = 0x0000_27F7;
        let intel = |signature| identify(INTEL, signature, thermal, "");
        assert_eq!(family_model(0x0009_06EA), (6, 0x9E));
        for (signature, readout_mask) in [
            (0x0002_06A7, 0x7F), // Sandy Bridge
            (0x0009_06EA, 0x7F), // Coffee Lake
            (0x000A_0671, 0x7F), // Rocket Lake
            (0x0009_0672, 0xFF), // Alder Lake
            (0x000B_0671, 0xFF), // Raptor Lake
            (0x000C_0662, 0xFF), // Arrow Lake
        ] {
            assert_eq!(
                intel(signature),
                Some(Supported::Intel { readout_mask }),
                "{signature:#x}"
            );
        }
        for signature in [
            0x0001_06A5, // Nehalem, before the range
            0x0003_06F2, // Haswell server
            0x0005_0654, // Skylake server
            0x0003_0678, // Silvermont, another energy unit
            0x000B_06E0, // Gracemont Atom
            0x000F_06A0, // unknown model
            0x00C0_0F1A, // family 1Bh
        ] {
            assert_eq!(intel(signature), None, "{signature:#x}");
        }
        // Missing digital sensor, package sensor or leaf 6; another vendor.
        for thermal in [0, DTS, PTM] {
            assert_eq!(identify(INTEL, 0x0009_06EA, thermal, ""), None);
        }
        assert_eq!(identify(AMD, 0x0009_06EA, thermal, ""), None);
        assert_eq!(identify(b"CentaurHauls", 0x0009_06EA, thermal, ""), None);
    }

    #[test]
    fn tctl_offsets() {
        for (brand, offset) in [
            ("AMD Ryzen 7 1800X Eight-Core", 20.0),
            ("AMD Ryzen 7 2700X Eight-Core", 10.0),
            ("AMD Ryzen Threadripper 2950X", 27.0),
            ("AMD Ryzen 7 2700 Eight-Core", 0.0),
        ] {
            assert_eq!(tctl_offset(0x17, brand), offset, "{brand}");
        }
        assert_eq!(tctl_offset(0x19, "AMD Ryzen 7 2700X"), 0.0);
    }

    #[test]
    fn temperature_decoding() {
        assert_eq!(tctl_celsius(404 << 21), 50.5);
        assert_eq!(tctl_celsius((796 << 21) | (1 << 19)), 50.5);
        assert_eq!(tctl_celsius((796 << 21) | (0b11 << 16)), 50.5);
        assert_eq!(tctl_celsius((404 << 21) | (0b01 << 16)), 50.5);
        assert_eq!(tctl_celsius(0x6A8B_0000), 57.5);
    }

    #[test]
    fn intel_temperature_decoding() {
        // TjMax 100 with a TCC offset of 10, which must not change the result.
        let target = 0x0A64_1400;
        let status = |readout: u64| 0x8000_0000 | (readout << 16) | 0x0800;
        assert_eq!(package_celsius(status(45), target, 0x7F), Some(55.0));
        assert_eq!(package_celsius(status(0), target, 0x7F), Some(100.0));
        // Bit 23 belongs to the readout only on the newer models.
        assert_eq!(package_celsius(status(0x80 | 45), target, 0x7F), Some(55.0));
        assert_eq!(package_celsius(status(0x80 | 45), target, 0xFF), None);
        // Flagged invalid, all zeros, and a readout at or past TjMax.
        assert_eq!(package_celsius(45 << 16, target, 0x7F), None);
        assert_eq!(package_celsius(0, 0, 0x7F), None);
        assert_eq!(package_celsius(status(100), target, 0x7F), None);
        assert_eq!(package_celsius(u64::MAX, u64::MAX, 0xFF), None);
        for tj_max in [0u64, 40, 69, 126, 255] {
            assert_eq!(
                package_celsius(status(10), tj_max << 16, 0x7F),
                None,
                "{tj_max}"
            );
        }
    }

    #[test]
    fn power_decoding() {
        assert_eq!(energy_unit_joules(0x000A_1003), Some(1.0 / 65536.0));
        assert_eq!(energy_unit_joules(0), None);
        let unit = 1.0 / 65536.0;
        assert_eq!(watts(0, 65 * 65536, unit, 1.0), Some(65.0));
        assert_eq!(watts(u32::MAX - 65535, 0, unit, 0.5), Some(2.0));
        assert_eq!(watts(7, 7, unit, 1.0), None);
        assert_eq!(watts(0, 1, unit, 0.0), None);
    }
}
