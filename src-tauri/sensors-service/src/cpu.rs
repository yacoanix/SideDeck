//! Which CPUs are read and how their registers are decoded. Pure, apart from [`detect`].
//! Sources: Linux `drivers/hwmon/k10temp.c` (models, temperature, Tctl offsets) and `intel_rapl`
//! / LibreHardwareMonitor `Amd17Cpu` (RAPL registers).

/// Reported (Tctl) temperature, SMN.
pub const SMN_TCTL: u32 = 0x0005_9800;
pub const MSR_RAPL_POWER_UNIT: u32 = 0xC001_0299;
pub const MSR_PACKAGE_ENERGY: u32 = 0xC001_029B;

const RANGE_SEL: u32 = 1 << 19;
const TJ_SEL: u32 = 0b11 << 16;

/// A CPU the service knows how to read. Intel would be a second variant with its own module
/// (`IntelMSR`); it is left out until it can be tested.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Supported {
    /// Degrees that Tctl reads above the real temperature.
    pub tctl_offset: f32,
}

/// `(family, model)` from CPUID leaf 1 EAX.
pub fn family_model(eax: u32) -> (u32, u32) {
    let base_family = (eax >> 8) & 0xF;
    let mut family = base_family;
    let mut model = (eax >> 4) & 0xF;
    if base_family == 0xF {
        family += (eax >> 20) & 0xFF;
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

pub fn identify(vendor: &[u8; 12], signature: u32, brand: &str) -> Option<Supported> {
    let (family, model) = family_model(signature);
    (vendor == b"AuthenticAMD" && known_model(family, model)).then(|| Supported {
        tctl_offset: tctl_offset(family, brand),
    })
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
    identify(&vendor, __cpuid(1).eax, &String::from_utf8_lossy(&brand))
}

/// Tctl in degrees Celsius.
pub fn tctl_celsius(raw: u32) -> f32 {
    let mut milli = (raw >> 21) as i32 * 125;
    if raw & RANGE_SEL != 0 || raw & TJ_SEL == TJ_SEL {
        milli -= 49_000;
    }
    milli as f32 / 1000.0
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

    #[test]
    fn identifies_supported_models_only() {
        let brand = "AMD Ryzen 7 3700X 8-Core Processor";
        assert_eq!(family_model(0x0087_0F10), (0x17, 0x71));
        assert_eq!(
            identify(AMD, 0x0087_0F10, brand),
            Some(Supported { tctl_offset: 0.0 })
        );
        // Family 19h model 21h (Zen 3 desktop) and 1Ah model 44h.
        assert!(identify(AMD, 0x00A2_0F10, "").is_some());
        assert!(identify(AMD, 0x00B4_0F40, "").is_some());
        // Family 15h, an unlisted 17h model, family 1Bh and Intel.
        assert_eq!(identify(AMD, 0x0060_0F12, ""), None);
        assert_eq!(identify(AMD, 0x0089_0F10, ""), None);
        assert_eq!(identify(AMD, 0x00C0_0F00, ""), None);
        assert_eq!(identify(b"GenuineIntel", 0x0087_0F10, ""), None);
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
