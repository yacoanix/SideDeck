//! FPS of the foreground application from the RivaTuner Statistics Server shared memory
//! (`RTSSSharedMemoryV2`), opened read-only on every read. The layout is documented in
//! `docs/architecture.md`; parsing is pure and works on a byte slice.

use super::win::{self, ShmError};

const SIGNATURE: u32 = 0x5254_5353; // 'RTSS'
const SIGNATURE_CLOSING: u32 = 0xDEAD;
const MIN_VERSION: u32 = 0x0002_0000;
const HEADER_LEN: usize = 36;
const MAX_LEN: usize = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;

// Offsets inside an application entry.
const ENTRY_PID: usize = 0;
const ENTRY_NAME: usize = 4;
const NAME_LEN: usize = 260;
const ENTRY_TIME0: usize = 268;
const ENTRY_TIME1: usize = 272;
const ENTRY_FRAMES: usize = 276;
const ENTRY_FRAME_TIME: usize = 280;
const ENTRY_MIN_SIZE: usize = 284;

/// A hooked application is considered idle when its last sample is older than this (ms).
const STALE_AFTER_MS: u32 = 3000;

/// Why a buffer could not be interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RtssError {
    /// The mapping does not exist (RTSS is not running).
    Unavailable,
    /// RTSS is shutting down (`0xDEAD` signature).
    Closing,
    /// The signature is not `RTSS` or the version is older than 2.0.
    BadSignature,
    /// Sizes and offsets do not fit in the buffer.
    Malformed,
}

/// FPS of one hooked application.
#[derive(Debug, Clone, PartialEq)]
pub struct AppFps {
    /// Frames per second, rounded to one decimal.
    pub fps: f32,
    /// Executable file name without its directory.
    pub app: String,
}

fn u32_at(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes = buf.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// `(entry_size, array_offset, entry_count)` after validating signature and version.
fn parse_header(buf: &[u8]) -> Result<(usize, usize, usize), RtssError> {
    match u32_at(buf, 0).ok_or(RtssError::Malformed)? {
        SIGNATURE => {}
        SIGNATURE_CLOSING => return Err(RtssError::Closing),
        _ => return Err(RtssError::BadSignature),
    }
    if u32_at(buf, 4).ok_or(RtssError::Malformed)? < MIN_VERSION {
        return Err(RtssError::BadSignature);
    }
    let entry_size = u32_at(buf, 8).ok_or(RtssError::Malformed)? as usize;
    let offset = u32_at(buf, 12).ok_or(RtssError::Malformed)? as usize;
    let count = u32_at(buf, 16).ok_or(RtssError::Malformed)? as usize;
    if entry_size < ENTRY_MIN_SIZE || offset < HEADER_LEN || count > MAX_ENTRIES {
        return Err(RtssError::Malformed);
    }
    Ok((entry_size, offset, count))
}

fn required_len(buf: &[u8]) -> Option<usize> {
    let (entry_size, offset, count) = parse_header(buf).ok()?;
    offset.checked_add(entry_size.checked_mul(count)?)
}

fn file_name(raw: &[u8]) -> String {
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let path: String = raw[..end].iter().map(|&b| char::from(b)).collect();
    path.rsplit(['\\', '/']).next().unwrap_or("").to_owned()
}

/// Computes the FPS of an entry from its sampling window, falling back to the last frame time.
fn entry_fps(time0: u32, time1: u32, frames: u32, frame_time_us: u32) -> Option<f32> {
    let span = time1.wrapping_sub(time0);
    let fps = if frames > 0 && span > 0 && span < 60_000 {
        frames as f32 * 1000.0 / span as f32
    } else if frame_time_us > 0 {
        1_000_000.0 / frame_time_us as f32
    } else {
        return None;
    };
    (fps.is_finite() && fps > 0.0).then(|| (fps * 10.0).round() / 10.0)
}

/// Finds the entry of `foreground_pid` and returns its FPS. `now_tick` is `GetTickCount()`
/// (milliseconds), used to ignore applications that stopped rendering.
///
/// `Ok(None)` means RTSS is healthy but the foreground application is not hooked or is idle.
pub fn parse(
    buf: &[u8],
    foreground_pid: Option<u32>,
    now_tick: u32,
) -> Result<Option<AppFps>, RtssError> {
    let (entry_size, offset, count) = parse_header(buf)?;
    let end = entry_size
        .checked_mul(count)
        .and_then(|n| n.checked_add(offset))
        .ok_or(RtssError::Malformed)?;
    if buf.len() < end {
        return Err(RtssError::Malformed);
    }
    let Some(pid) = foreground_pid.filter(|&p| p != 0) else {
        return Ok(None);
    };

    for i in 0..count {
        let base = offset + i * entry_size;
        if u32_at(buf, base + ENTRY_PID) != Some(pid) {
            continue;
        }
        let field = |o: usize| u32_at(buf, base + o).ok_or(RtssError::Malformed);
        let time1 = field(ENTRY_TIME1)?;
        if now_tick.wrapping_sub(time1) > STALE_AFTER_MS {
            return Ok(None);
        }
        let fps = entry_fps(
            field(ENTRY_TIME0)?,
            time1,
            field(ENTRY_FRAMES)?,
            field(ENTRY_FRAME_TIME)?,
        );
        let name = buf
            .get(base + ENTRY_NAME..base + ENTRY_NAME + NAME_LEN)
            .ok_or(RtssError::Malformed)?;
        return Ok(fps.map(|fps| AppFps {
            fps,
            app: file_name(name),
        }));
    }
    Ok(None)
}

/// Opens the mapping and returns the FPS of the foreground application.
pub fn read() -> Result<Option<AppFps>, RtssError> {
    let bytes =
        match win::read_shared_memory("RTSSSharedMemoryV2", HEADER_LEN, MAX_LEN, required_len) {
            Ok(bytes) => bytes,
            Err(ShmError::NotFound) => return Err(RtssError::Unavailable),
            Err(ShmError::Invalid) => return Err(RtssError::Malformed),
        };
    parse(&bytes, win::foreground_pid(), win::tick_count())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY_SIZE: usize = 300;

    /// Builds a synthetic mapping; each entry is `(pid, path, time0, time1, frames, frame_time)`.
    fn build(entries: &[(u32, &str, u32, u32, u32, u32)], slots: usize) -> Vec<u8> {
        let mut buf = vec![0u8; HEADER_LEN + slots * ENTRY_SIZE];
        let put = |buf: &mut Vec<u8>, off: usize, v: u32| {
            buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        put(&mut buf, 0, SIGNATURE);
        put(&mut buf, 4, 0x0002_0010);
        put(&mut buf, 8, ENTRY_SIZE as u32);
        put(&mut buf, 12, HEADER_LEN as u32);
        put(&mut buf, 16, slots as u32);
        for (i, (pid, path, t0, t1, frames, ft)) in entries.iter().enumerate() {
            let base = HEADER_LEN + i * ENTRY_SIZE;
            put(&mut buf, base + ENTRY_PID, *pid);
            buf[base + ENTRY_NAME..base + ENTRY_NAME + path.len()].copy_from_slice(path.as_bytes());
            put(&mut buf, base + ENTRY_TIME0, *t0);
            put(&mut buf, base + ENTRY_TIME1, *t1);
            put(&mut buf, base + ENTRY_FRAMES, *frames);
            put(&mut buf, base + ENTRY_FRAME_TIME, *ft);
        }
        buf
    }

    #[test]
    fn fps_of_foreground_app() {
        let buf = build(
            &[
                (100, "C:\\Other\\other.exe", 1000, 2000, 30, 0),
                (200, "C:\\Games\\game.exe", 5000, 6000, 144, 0),
            ],
            4,
        );
        let fps = parse(&buf, Some(200), 6500).unwrap().unwrap();
        assert_eq!(fps.app, "game.exe");
        assert_eq!(fps.fps, 144.0);
    }

    #[test]
    fn falls_back_to_frame_time() {
        let buf = build(&[(200, "g.exe", 0, 6000, 0, 16_667)], 1);
        let fps = parse(&buf, Some(200), 6000).unwrap().unwrap();
        assert_eq!(fps.fps, 60.0);
    }

    #[test]
    fn unhooked_zero_or_stale_foreground_has_no_fps() {
        let buf = build(&[(200, "g.exe", 5000, 6000, 60, 0)], 2);
        assert_eq!(parse(&buf, Some(999), 6000), Ok(None));
        assert_eq!(parse(&buf, None, 6000), Ok(None));
        assert_eq!(parse(&buf, Some(0), 6000), Ok(None));
        // Last sample older than the staleness window.
        assert_eq!(parse(&buf, Some(200), 6000 + STALE_AFTER_MS + 1), Ok(None));
    }

    #[test]
    fn tick_counter_wraparound_is_handled() {
        let buf = build(&[(200, "g.exe", u32::MAX - 500, 500, 60, 0)], 1);
        let fps = parse(&buf, Some(200), 800).unwrap().unwrap();
        assert!((fps.fps - 60.0).abs() < 0.2, "{}", fps.fps);
    }

    #[test]
    fn closing_bad_signature_and_truncation() {
        let mut buf = build(&[(200, "g.exe", 0, 1000, 60, 0)], 2);
        let good = buf.clone();
        buf[0..4].copy_from_slice(&SIGNATURE_CLOSING.to_le_bytes());
        assert_eq!(parse(&buf, Some(200), 1000), Err(RtssError::Closing));
        buf[0..4].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(parse(&buf, Some(200), 1000), Err(RtssError::BadSignature));
        assert_eq!(
            parse(&good[..good.len() - 1], Some(200), 1000),
            Err(RtssError::Malformed)
        );
        assert_eq!(parse(&[], Some(1), 0), Err(RtssError::Malformed));
    }

    #[test]
    fn old_version_is_rejected() {
        let mut buf = build(&[], 1);
        buf[4..8].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        assert_eq!(parse(&buf, Some(1), 0), Err(RtssError::BadSignature));
    }
}
