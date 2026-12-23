//! Fixed-size, versioned frame. All integers and floats are little-endian.
//!
//! | offset | size | field                                   |
//! | ------ | ---- | --------------------------------------- |
//! | 0      | 4    | magic `SDSN`                            |
//! | 4      | 2    | version (1)                             |
//! | 6      | 1    | state                                   |
//! | 7      | 1    | flags: bit 0 temperature, bit 1 power   |
//! | 8      | 4    | CPU temperature, degrees Celsius (f32)  |
//! | 12     | 4    | CPU package power, watts (f32)          |
//! | 16     | 8    | timestamp, Unix milliseconds (u64)      |

pub const FRAME_LEN: usize = 24;
const MAGIC: [u8; 4] = *b"SDSN";
const VERSION: u16 = 1;
const HAS_TEMP: u8 = 1;
const HAS_POWER: u8 = 2;
const TEMP_RANGE: std::ops::RangeInclusive<f32> = -55.0..=150.0;
const POWER_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1500.0;

/// What the service can say about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Ok = 0,
    /// The CPU is not one the service knows how to read; the driver is not touched.
    UnsupportedCpu = 1,
    /// PawnIO is not installed, or its library cannot be trusted.
    PawnIoMissing = 2,
    /// The driver or the module failed; the service is backing off.
    DriverError = 3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub state: State,
    pub temp: Option<f32>,
    pub power: Option<f32>,
    pub timestamp_ms: u64,
}

impl Frame {
    /// Out-of-range values are sent as missing.
    pub fn encode(&self) -> [u8; FRAME_LEN] {
        let temp = self.temp.filter(|v| TEMP_RANGE.contains(v));
        let power = self.power.filter(|v| POWER_RANGE.contains(v));
        let mut out = [0u8; FRAME_LEN];
        out[0..4].copy_from_slice(&MAGIC);
        out[4..6].copy_from_slice(&VERSION.to_le_bytes());
        out[6] = self.state as u8;
        out[7] =
            if temp.is_some() { HAS_TEMP } else { 0 } | if power.is_some() { HAS_POWER } else { 0 };
        out[8..12].copy_from_slice(&temp.unwrap_or(0.0).to_le_bytes());
        out[12..16].copy_from_slice(&power.unwrap_or(0.0).to_le_bytes());
        out[16..24].copy_from_slice(&self.timestamp_ms.to_le_bytes());
        out
    }

    /// Rejects anything that is not exactly a valid version 1 frame.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; FRAME_LEN] = bytes.try_into().ok()?;
        let word = |at: usize| [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
        if bytes[0..4] != MAGIC || u16::from_le_bytes([bytes[4], bytes[5]]) != VERSION {
            return None;
        }
        let state = match bytes[6] {
            0 => State::Ok,
            1 => State::UnsupportedCpu,
            2 => State::PawnIoMissing,
            3 => State::DriverError,
            _ => return None,
        };
        let flags = bytes[7];
        if flags & !(HAS_TEMP | HAS_POWER) != 0 {
            return None;
        }
        let value = |flag: u8, at: usize, range: std::ops::RangeInclusive<f32>| {
            if flags & flag == 0 {
                return Some(None);
            }
            let v = f32::from_le_bytes(word(at));
            range.contains(&v).then_some(Some(v))
        };
        let mut time = [0u8; 8];
        time.copy_from_slice(&bytes[16..24]);
        Some(Self {
            state,
            temp: value(HAS_TEMP, 8, TEMP_RANGE)?,
            power: value(HAS_POWER, 12, POWER_RANGE)?,
            timestamp_ms: u64::from_le_bytes(time),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame {
        Frame {
            state: State::Ok,
            temp: Some(55.5),
            power: Some(65.0),
            timestamp_ms: 1_700_000_000_123,
        }
    }

    #[test]
    fn round_trip() {
        assert_eq!(Frame::decode(&frame().encode()), Some(frame()));
        let empty = Frame {
            state: State::PawnIoMissing,
            temp: None,
            power: None,
            ..frame()
        };
        assert_eq!(Frame::decode(&empty.encode()), Some(empty));
    }

    #[test]
    fn out_of_range_values_are_not_sent() {
        let bad = Frame {
            temp: Some(f32::NAN),
            power: Some(-1.0),
            ..frame()
        };
        let decoded = Frame::decode(&bad.encode()).unwrap();
        assert_eq!((decoded.temp, decoded.power), (None, None));
    }

    #[test]
    fn rejects_wrong_sizes_and_fields() {
        let good = frame().encode();
        assert!(Frame::decode(&good[..23]).is_none());
        assert!(Frame::decode(&[good.as_slice(), &[0]].concat()).is_none());
        for (at, value) in [(0, b'X'), (4, 2), (6, 4), (7, 4)] {
            let mut bad = good;
            bad[at] = value;
            assert!(Frame::decode(&bad).is_none(), "offset {at}");
        }
        for (at, value) in [(8, 500.0f32), (8, f32::INFINITY), (12, f32::NAN)] {
            let mut bad = good;
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert!(Frame::decode(&bad).is_none(), "offset {at}");
        }
    }
}
