//! Reader for the MSI Afterburner hardware monitoring shared memory (`MAHMSharedMemory`).
//!
//! The mapping is opened read-only and re-opened on every read, because Afterburner may be
//! restarted at any time and a stale mapping would silently freeze. The byte layout is
//! documented in `docs/architecture.md`; parsing is pure and works on a byte slice.

use super::win::{self, ShmError};

const SIGNATURE: u32 = 0x4D41_484D; // 'MAHM'
const SIGNATURE_CLOSING: u32 = 0xDEAD;
const HEADER_LEN: usize = 32;
const ENTRY_MIN_SIZE: usize = 1324;
const NAME_LEN: usize = 260;
const GPU_ENTRY_MIN_SIZE: usize = 5 * NAME_LEN;
/// Upper bound for the mapping size we are willing to copy (the real one is ~120 KB).
const MAX_LEN: usize = 4 * 1024 * 1024;
/// Marker Afterburner stores in `data` when a source has no value.
const NO_DATA: f32 = f32::MAX;

/// Index value used by `gpu` for aggregate CPU entries.
pub const GPU_INDEX_AGGREGATE: u32 = u32::MAX;

/// Why a buffer could not be interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MahmError {
    /// The mapping does not exist (Afterburner is not running).
    Unavailable,
    /// Afterburner is shutting down (`0xDEAD` signature).
    Closing,
    /// The signature is not `MAHM`.
    BadSignature,
    /// The header or entries do not fit in the buffer or have impossible sizes.
    Malformed,
}

/// One monitored source.
#[derive(Debug, Clone, PartialEq)]
pub struct MahmEntry {
    /// Source name such as `GPU temperature`.
    pub name: String,
    /// Unit string such as `MHz`.
    pub units: String,
    /// Current value; `None` when Afterburner reports no data (`FLT_MAX`) or a non-finite value.
    pub data: Option<f32>,
    /// Lower limit of the source range.
    pub min_limit: f32,
    /// Upper limit of the source range (for `Memory usage` this is the total VRAM in MB).
    pub max_limit: f32,
    /// GPU index, or the thread index for `CPUn` entries; `0xFFFFFFFF` for aggregate CPU entries.
    pub gpu: u32,
}

/// Everything read from one mapping.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MahmData {
    /// All monitoring sources.
    pub entries: Vec<MahmEntry>,
    /// Device name of the first GPU (`device` field of the GPU entry), when present.
    pub gpu_name: Option<String>,
}

impl MahmData {
    /// Value of the first entry called `name` that belongs to `gpu`.
    pub fn value(&self, name: &str, gpu: u32) -> Option<f32> {
        self.entry(name, gpu).and_then(|e| e.data)
    }

    /// First entry called `name` that belongs to `gpu`.
    pub fn entry(&self, name: &str, gpu: u32) -> Option<&MahmEntry> {
        self.entries.iter().find(|e| e.name == name && e.gpu == gpu)
    }
}

fn u32_at(buf: &[u8], offset: usize) -> Option<u32> {
    let bytes = buf.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn f32_at(buf: &[u8], offset: usize) -> Option<f32> {
    u32_at(buf, offset).map(f32::from_bits)
}

/// Decodes a NUL-terminated ANSI string. Windows-1252 differs from Latin-1 only in
/// 0x80..0x9F, which Afterburner does not use; the degree sign (0xB0) maps directly.
fn ansi_at(buf: &[u8], offset: usize, max: usize) -> String {
    let Some(raw) = buf.get(offset..offset.saturating_add(max).min(buf.len())) else {
        return String::new();
    };
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    raw[..end].iter().map(|&b| char::from(b)).collect()
}

/// Reads `(header_size, num_entries, entry_size)` after validating the signature.
fn parse_header(buf: &[u8]) -> Result<(usize, usize, usize), MahmError> {
    let signature = u32_at(buf, 0).ok_or(MahmError::Malformed)?;
    match signature {
        SIGNATURE => {}
        SIGNATURE_CLOSING => return Err(MahmError::Closing),
        _ => return Err(MahmError::BadSignature),
    }
    let header_size = u32_at(buf, 8).ok_or(MahmError::Malformed)? as usize;
    let num_entries = u32_at(buf, 12).ok_or(MahmError::Malformed)? as usize;
    let entry_size = u32_at(buf, 16).ok_or(MahmError::Malformed)? as usize;
    if header_size < HEADER_LEN || entry_size < ENTRY_MIN_SIZE || num_entries > 4096 {
        return Err(MahmError::Malformed);
    }
    Ok((header_size, num_entries, entry_size))
}

/// Number of bytes needed to cover the header, all entries and the GPU entries.
fn required_len(buf: &[u8]) -> Option<usize> {
    let (header_size, num_entries, entry_size) = parse_header(buf).ok()?;
    let entries_end = header_size.checked_add(num_entries.checked_mul(entry_size)?)?;
    let num_gpu = u32_at(buf, 24).unwrap_or(0) as usize;
    let gpu_size = u32_at(buf, 28).unwrap_or(0) as usize;
    let gpu_end = entries_end.checked_add(num_gpu.min(16).checked_mul(gpu_size)?)?;
    Some(gpu_end.max(entries_end))
}

/// Parses a copy of the shared memory. Pure: no I/O.
pub fn parse(buf: &[u8]) -> Result<MahmData, MahmError> {
    let (header_size, num_entries, entry_size) = parse_header(buf)?;
    let entries_end = num_entries
        .checked_mul(entry_size)
        .and_then(|n| n.checked_add(header_size))
        .ok_or(MahmError::Malformed)?;
    if buf.len() < entries_end {
        return Err(MahmError::Malformed);
    }

    let mut entries = Vec::with_capacity(num_entries);
    for i in 0..num_entries {
        let base = header_size + i * entry_size;
        let raw = f32_at(buf, base + 1300).ok_or(MahmError::Malformed)?;
        entries.push(MahmEntry {
            name: ansi_at(buf, base, NAME_LEN),
            units: ansi_at(buf, base + NAME_LEN, NAME_LEN),
            data: (raw.is_finite() && raw < NO_DATA).then_some(raw),
            min_limit: f32_at(buf, base + 1304).unwrap_or(0.0),
            max_limit: f32_at(buf, base + 1308).unwrap_or(0.0),
            gpu: u32_at(buf, base + 1316).ok_or(MahmError::Malformed)?,
        });
    }

    // Optional GPU entries follow the monitoring entries. `device` (offset 520) holds the
    // marketing name. Their absence is not an error.
    let num_gpu = u32_at(buf, 24).unwrap_or(0);
    let gpu_size = u32_at(buf, 28).unwrap_or(0) as usize;
    let gpu_name = (num_gpu > 0 && gpu_size >= GPU_ENTRY_MIN_SIZE)
        .then(|| ansi_at(buf, entries_end + 2 * NAME_LEN, NAME_LEN))
        .filter(|name| !name.is_empty());

    Ok(MahmData { entries, gpu_name })
}

/// Opens the mapping, copies it and parses it. Fails with [`MahmError::Unavailable`] when
/// Afterburner is not running.
pub fn read() -> Result<MahmData, MahmError> {
    match win::read_shared_memory("MAHMSharedMemory", HEADER_LEN, MAX_LEN, required_len) {
        Ok(bytes) => parse(&bytes),
        Err(ShmError::NotFound) => Err(MahmError::Unavailable),
        Err(ShmError::Invalid) => Err(MahmError::Malformed),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a synthetic mapping with the given `(name, units, data, gpu)` entries.
    pub(crate) fn build(entries: &[(&str, &str, f32, u32)], gpu_name: Option<&str>) -> Vec<u8> {
        let mut buf = vec![0u8; HEADER_LEN + entries.len() * ENTRY_MIN_SIZE];
        let put = |buf: &mut Vec<u8>, off: usize, v: u32| {
            buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        put(&mut buf, 0, SIGNATURE);
        put(&mut buf, 4, 0x0002_0000);
        put(&mut buf, 8, HEADER_LEN as u32);
        put(&mut buf, 12, entries.len() as u32);
        put(&mut buf, 16, ENTRY_MIN_SIZE as u32);
        for (i, (name, units, data, gpu)) in entries.iter().enumerate() {
            let base = HEADER_LEN + i * ENTRY_MIN_SIZE;
            let latin1 = |text: &str| text.chars().map(|c| c as u8).collect::<Vec<u8>>();
            let (name, units) = (latin1(name), latin1(units));
            buf[base..base + name.len()].copy_from_slice(&name);
            let u = base + NAME_LEN;
            buf[u..u + units.len()].copy_from_slice(&units);
            buf[base + 1300..base + 1304].copy_from_slice(&data.to_le_bytes());
            buf[base + 1308..base + 1312].copy_from_slice(&8192.0f32.to_le_bytes());
            put(&mut buf, base + 1316, *gpu);
        }
        if let Some(name) = gpu_name {
            put(&mut buf, 24, 1);
            put(&mut buf, 28, GPU_ENTRY_MIN_SIZE as u32 + 4);
            let start = buf.len();
            buf.resize(start + GPU_ENTRY_MIN_SIZE + 4, 0);
            let at = start + 2 * NAME_LEN;
            buf[at..at + name.len()].copy_from_slice(name.as_bytes());
        }
        buf
    }

    #[test]
    fn parses_entries_and_gpu_name() {
        let buf = build(
            &[
                ("GPU temperature", "\u{b0}C", 45.0, 0),
                ("CPU usage", "%", 5.5, GPU_INDEX_AGGREGATE),
            ],
            Some("NVIDIA GeForce RTX 3080"),
        );
        let data = parse(&buf).unwrap();
        assert_eq!(data.entries.len(), 2);
        assert_eq!(data.entries[0].name, "GPU temperature");
        assert_eq!(data.entries[0].units, "\u{b0}C");
        assert_eq!(data.value("GPU temperature", 0), Some(45.0));
        assert_eq!(data.value("CPU usage", GPU_INDEX_AGGREGATE), Some(5.5));
        assert_eq!(data.value("CPU usage", 0), None);
        assert_eq!(data.entries[0].max_limit, 8192.0);
        assert_eq!(data.gpu_name.as_deref(), Some("NVIDIA GeForce RTX 3080"));
    }

    #[test]
    fn flt_max_means_no_data() {
        let buf = build(
            &[
                ("Power", "W", f32::MAX, 0),
                ("Core clock", "MHz", f32::NAN, 0),
            ],
            None,
        );
        let data = parse(&buf).unwrap();
        assert_eq!(data.value("Power", 0), None);
        assert_eq!(data.value("Core clock", 0), None);
        assert_eq!(data.gpu_name, None);
    }

    #[test]
    fn closing_signature_is_reported() {
        let mut buf = build(&[("Power", "W", 1.0, 0)], None);
        buf[0..4].copy_from_slice(&SIGNATURE_CLOSING.to_le_bytes());
        assert_eq!(parse(&buf), Err(MahmError::Closing));
    }

    #[test]
    fn wrong_or_missing_signature_is_rejected() {
        let mut buf = build(&[("Power", "W", 1.0, 0)], None);
        buf[0..4].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        assert_eq!(parse(&buf), Err(MahmError::BadSignature));
        assert_eq!(parse(&[]), Err(MahmError::Malformed));
        assert_eq!(parse(&[0u8; 8]), Err(MahmError::BadSignature));
        assert_eq!(parse(&SIGNATURE.to_le_bytes()), Err(MahmError::Malformed));
    }

    #[test]
    fn truncated_or_absurd_buffers_are_malformed() {
        let buf = build(&[("Power", "W", 1.0, 0), ("Fan speed", "%", 2.0, 0)], None);
        assert_eq!(parse(&buf[..buf.len() - 10]), Err(MahmError::Malformed));

        let mut huge = buf.clone();
        huge[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(parse(&huge), Err(MahmError::Malformed));

        let mut small_entry = buf;
        small_entry[16..20].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(parse(&small_entry), Err(MahmError::Malformed));
    }

    #[test]
    fn required_len_covers_gpu_entries() {
        let buf = build(&[("Power", "W", 1.0, 0)], Some("GPU"));
        assert_eq!(required_len(&buf), Some(buf.len()));
    }
}
