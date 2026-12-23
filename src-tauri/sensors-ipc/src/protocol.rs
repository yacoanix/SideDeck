//! Fixed-size, versioned frame. All integers and floats are little-endian.
//!
//! Version 2 (current), [`FRAME_LEN`] bytes. Version 1 is the first [`V1_LEN`] bytes of it and is
//! still decoded, without FPS, so that an app can use a service that has not been updated.
//!
//! | offset | size | field                                              |
//! | ------ | ---- | -------------------------------------------------- |
//! | 0      | 4    | magic `SDSN`                                       |
//! | 4      | 2    | version (2)                                        |
//! | 6      | 1    | CPU state                                          |
//! | 7      | 1    | flags: bit 0 temperature, bit 1 power              |
//! | 8      | 4    | CPU temperature, degrees Celsius (f32)             |
//! | 12     | 4    | CPU package power, watts (f32)                     |
//! | 16     | 8    | timestamp, Unix milliseconds (u64)                 |
//! | 24     | 1    | FPS state                                          |
//! | 25     | 1    | number of FPS entries (0 to 8)                     |
//! | 26     | 2    | zero                                               |
//! | 28     | 8x16 | entries: pid (u32), FPS, average, 1% low (f32 x 3) |
//!
//! An average or 1% low of 0 means "not available". Unused entries are all zeros.

pub const FRAME_LEN: usize = ENTRIES_AT + MAX_PROCESSES * ENTRY_LEN;
/// Length of a version 1 frame.
pub const V1_LEN: usize = 24;
/// Most processes a frame can carry.
pub const MAX_PROCESSES: usize = 8;
const ENTRIES_AT: usize = 28;
const ENTRY_LEN: usize = 16;
const MAGIC: [u8; 4] = *b"SDSN";
const VERSION: u16 = 2;
const HAS_TEMP: u8 = 1;
const HAS_POWER: u8 = 2;
const TEMP_RANGE: std::ops::RangeInclusive<f32> = -55.0..=150.0;
const POWER_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1500.0;
/// Highest frame rate that is carried.
pub const MAX_FPS: f32 = 10_000.0;

/// What the service can say about the CPU readings.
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

/// What the service can say about its frame measurements. Independent of [`State`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FpsState {
    Ok = 0,
    /// Windows refused to start the trace session.
    AccessDenied = 1,
    /// Windows has no free trace session.
    SessionLimit = 2,
    /// The session failed; the service is backing off.
    Failed = 3,
}

/// Frame rate of one presenting process. Numbers only: no names or paths cross the pipe.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ProcessFps {
    pub pid: u32,
    /// Over about the last second.
    pub fps: f32,
    pub avg: Option<f32>,
    pub low1: Option<f32>,
}

/// At most [`MAX_PROCESSES`] entries.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FpsList {
    entries: [ProcessFps; MAX_PROCESSES],
    len: usize,
}

impl FpsList {
    /// Ignores entries that are not valid on the wire, repeated pids and anything past the limit.
    pub fn push(&mut self, mut process: ProcessFps) {
        let valid = |v: f32| v > 0.0 && v <= MAX_FPS;
        process.avg = process.avg.filter(|&v| valid(v));
        process.low1 = process.low1.filter(|&v| valid(v));
        if self.len < MAX_PROCESSES
            && process.pid != 0
            && valid(process.fps)
            && self.as_slice().iter().all(|p| p.pid != process.pid)
        {
            self.entries[self.len] = process;
            self.len += 1;
        }
    }

    pub fn as_slice(&self) -> &[ProcessFps] {
        &self.entries[..self.len]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FpsReport {
    pub state: FpsState,
    pub processes: FpsList,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub state: State,
    pub temp: Option<f32>,
    pub power: Option<f32>,
    pub timestamp_ms: u64,
    /// `None` only when decoded from a version 1 service.
    pub fps: Option<FpsReport>,
}

/// What the first bytes of a stream say about the next frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Header {
    Incomplete,
    Frame(usize),
    /// A protocol newer than this build knows.
    Newer,
    Invalid,
}

pub(crate) fn header(bytes: &[u8]) -> Header {
    let Some(head) = bytes.get(..6) else {
        return Header::Incomplete;
    };
    if head[0..4] != MAGIC {
        return Header::Invalid;
    }
    match u16::from_le_bytes([head[4], head[5]]) {
        1 => Header::Frame(V1_LEN),
        VERSION => Header::Frame(FRAME_LEN),
        v if v > VERSION => Header::Newer,
        _ => Header::Invalid,
    }
}

fn word(bytes: &[u8], at: usize) -> [u8; 4] {
    [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
}

impl Frame {
    /// Out-of-range values are sent as missing. A missing FPS report is sent as failed.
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
        out[24] = self.fps.map_or(FpsState::Failed, |f| f.state) as u8;
        let processes = self.fps.map(|f| f.processes).unwrap_or_default();
        out[25] = processes.as_slice().len() as u8;
        for (entry, p) in out[ENTRIES_AT..]
            .as_chunks_mut::<ENTRY_LEN>()
            .0
            .iter_mut()
            .zip(processes.as_slice())
        {
            entry[0..4].copy_from_slice(&p.pid.to_le_bytes());
            entry[4..8].copy_from_slice(&p.fps.to_le_bytes());
            entry[8..12].copy_from_slice(&p.avg.unwrap_or(0.0).to_le_bytes());
            entry[12..16].copy_from_slice(&p.low1.unwrap_or(0.0).to_le_bytes());
        }
        out
    }

    /// Rejects anything that is not exactly a valid version 1 or 2 frame.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if header(bytes) != Header::Frame(bytes.len()) {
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
            let v = f32::from_le_bytes(word(bytes, at));
            range.contains(&v).then_some(Some(v))
        };
        let mut time = [0u8; 8];
        time.copy_from_slice(&bytes[16..24]);
        let fps = if bytes.len() == FRAME_LEN {
            Some(decode_fps(bytes)?)
        } else {
            None
        };
        Some(Self {
            state,
            temp: value(HAS_TEMP, 8, TEMP_RANGE)?,
            power: value(HAS_POWER, 12, POWER_RANGE)?,
            timestamp_ms: u64::from_le_bytes(time),
            fps,
        })
    }
}

/// `bytes` is [`FRAME_LEN`] long.
fn decode_fps(bytes: &[u8]) -> Option<FpsReport> {
    let state = match bytes[24] {
        0 => FpsState::Ok,
        1 => FpsState::AccessDenied,
        2 => FpsState::SessionLimit,
        3 => FpsState::Failed,
        _ => return None,
    };
    let count = usize::from(bytes[25]);
    let used = ENTRIES_AT + count * ENTRY_LEN;
    if count > MAX_PROCESSES || bytes[26..28] != [0, 0] || bytes[used..].iter().any(|&b| b != 0) {
        return None;
    }
    let mut processes = FpsList::default();
    for entry in bytes[ENTRIES_AT..used].as_chunks::<ENTRY_LEN>().0 {
        let number = |at| f32::from_le_bytes(word(entry, at));
        // Zero is "missing"; everything else (NaN included) must be in range.
        let optional = |at| match number(at) {
            0.0 => Some(None),
            v => (v > 0.0 && v <= MAX_FPS).then_some(Some(v)),
        };
        let pid = u32::from_le_bytes(word(entry, 0));
        let fps = number(4);
        if pid == 0 || !(fps > 0.0 && fps <= MAX_FPS) {
            return None;
        }
        let before = processes.as_slice().len();
        processes.push(ProcessFps {
            pid,
            fps,
            avg: optional(8)?,
            low1: optional(12)?,
        });
        // A repeated pid.
        if processes.as_slice().len() == before {
            return None;
        }
    }
    Some(FpsReport { state, processes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32) -> ProcessFps {
        ProcessFps {
            pid,
            fps: 144.0,
            avg: Some(120.5),
            low1: None,
        }
    }

    fn frame() -> Frame {
        let mut processes = FpsList::default();
        processes.push(process(100));
        processes.push(process(200));
        Frame {
            state: State::Ok,
            temp: Some(55.5),
            power: Some(65.0),
            timestamp_ms: 1_700_000_000_123,
            fps: Some(FpsReport {
                state: FpsState::Ok,
                processes,
            }),
        }
    }

    #[test]
    fn round_trip() {
        assert_eq!(FRAME_LEN, 156);
        assert_eq!(Frame::decode(&frame().encode()), Some(frame()));
        let empty = Frame {
            state: State::PawnIoMissing,
            temp: None,
            power: None,
            fps: Some(FpsReport {
                state: FpsState::AccessDenied,
                processes: FpsList::default(),
            }),
            ..frame()
        };
        assert_eq!(Frame::decode(&empty.encode()), Some(empty));
    }

    #[test]
    fn a_version_1_frame_has_cpu_readings_and_no_fps() {
        let mut old = frame().encode()[..V1_LEN].to_vec();
        old[4] = 1;
        let decoded = Frame::decode(&old).unwrap();
        assert_eq!((decoded.temp, decoded.fps), (Some(55.5), None));
        // A version 2 frame is neither the length nor the version a version 1 app accepts.
        let new = frame().encode();
        assert_ne!(u16::from_le_bytes([new[4], new[5]]), 1);
        assert!(Frame::decode(&new[..V1_LEN]).is_none());
    }

    #[test]
    fn headers() {
        let good = frame().encode();
        assert_eq!(header(&good[..5]), Header::Incomplete);
        assert_eq!(header(&good), Header::Frame(FRAME_LEN));
        let mut newer = good;
        newer[4] = 3;
        assert_eq!(header(&newer), Header::Newer);
        newer[4] = 0;
        assert_eq!(header(&newer), Header::Invalid);
    }

    #[test]
    fn the_list_is_bounded_and_clean() {
        let mut list = FpsList::default();
        for pid in 0..20 {
            list.push(process(pid));
        }
        assert_eq!(list.as_slice().len(), MAX_PROCESSES);
        let mut list = FpsList::default();
        list.push(ProcessFps {
            fps: f32::NAN,
            ..process(1)
        });
        list.push(process(2));
        list.push(process(2));
        assert_eq!(list.as_slice().len(), 1);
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
        assert!(Frame::decode(&good[..FRAME_LEN - 1]).is_none());
        assert!(Frame::decode(&[good.as_slice(), &[0]].concat()).is_none());
        // Magic, version, CPU state, flags, FPS state, count, reserved, a count that leaves
        // data in an unused entry, and padding after the last entry.
        for (at, value) in [
            (0, b'X'),
            (4, 3),
            (6, 4),
            (7, 4),
            (24, 4),
            (25, 9),
            (26, 1),
            (25, 1),
            (FRAME_LEN - 1, 1),
        ] {
            let mut bad = good;
            bad[at] = value;
            assert!(Frame::decode(&bad).is_none(), "offset {at}");
        }
        // CPU values; then the first entry's FPS, average and 1% low.
        for (at, value) in [
            (8, 500.0f32),
            (8, f32::INFINITY),
            (12, f32::NAN),
            (32, 0.0),
            (32, f32::NAN),
            (32, 20_000.0),
            (36, -1.0),
            (40, f32::NAN),
        ] {
            let mut bad = good;
            bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
            assert!(Frame::decode(&bad).is_none(), "offset {at} {value}");
        }
        // Zero and repeated pids.
        for pid in [0u32, 200] {
            let mut bad = good;
            bad[28..32].copy_from_slice(&pid.to_le_bytes());
            assert!(Frame::decode(&bad).is_none(), "pid {pid}");
        }
    }
}
