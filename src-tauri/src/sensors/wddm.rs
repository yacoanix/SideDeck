//! Vendor-neutral GPU reader for adapters NVML does not cover, using only what Windows offers to
//! an unprivileged program: DXGI for the adapter list and the D3DKMT functions of `gdi32.dll`
//! (the display kernel's own statistics, the source of Task Manager's GPU figures). No vendor
//! library is loaded.
//!
//! Temperature, fan speed and clocks need a WDDM 2.4 driver that fills them in; load and memory
//! come from the kernel itself. Power is left out on purpose: Windows only reports it as a
//! percentage of the card's limit, which is not watts.

#![allow(unsafe_code)]

use super::Gpu;
use super::gpu_generic::{self as logic, AdapterInfo, MemoryUse};
use std::time::{Duration, Instant};
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER,
    D3DKMT_NODE_PERFDATA, D3DKMT_NODEMETADATA, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER, D3DKMT_QUERYSTATISTICS_NODE,
    D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_QUERYSTATISTICS_TYPE, D3DKMTCloseAdapter,
    D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMTQueryStatistics,
    KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERPERFDATA_CAPS, KMTQAITYPE_ADAPTERTYPE,
    KMTQAITYPE_NODEMETADATA, KMTQAITYPE_NODEPERFDATA, KMTQUERYADAPTERINFOTYPE,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_REMOTE, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};

/// Pause after finding no usable adapter or losing the one being read.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// Sanity bounds on the counts a driver reports.
const MAX_ADAPTERS: u32 = 16;
const MAX_NODES: u32 = 64;
const MAX_SEGMENTS: u32 = 32;
/// `DXGK_ENGINE_TYPE_3D`.
const ENGINE_3D: i32 = 1;

// Bits of `D3DKMT_ADAPTERTYPE` (`d3dkmthk.h`).
const TYPE_SOFTWARE: u32 = 1 << 2;
const TYPE_HYBRID_DISCRETE: u32 = 1 << 4;
const TYPE_HYBRID_INTEGRATED: u32 = 1 << 5;
const TYPE_INDIRECT_DISPLAY: u32 = 1 << 6;
const TYPE_PARAVIRTUALIZED: u32 = 1 << 7;

fn luid(value: u64) -> LUID {
    LUID {
        LowPart: value as u32,
        HighPart: (value >> 32) as i32,
    }
}

/// An open kernel adapter handle, closed when dropped.
struct Handle(u32);

impl Handle {
    fn open(adapter: u64) -> Option<Self> {
        let mut open = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: luid(adapter),
            ..Default::default()
        };
        // SAFETY: `open` is a valid in/out structure.
        let status = unsafe { D3DKMTOpenAdapterFromLuid(&mut open) };
        status.is_ok().then_some(Self(open.hAdapter))
    }

    /// Asks for one `KMTQAITYPE_*` structure. `data` carries the inputs of the query.
    ///
    /// # Safety
    /// `T` must be the structure documented for `kind`.
    unsafe fn query<T>(&self, kind: KMTQUERYADAPTERINFOTYPE, data: &mut T) -> Option<()> {
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: std::ptr::from_mut(data).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        // SAFETY: the buffer is `data`, exclusively borrowed, with its exact size.
        let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
        status.is_ok().then_some(())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let close = D3DKMT_CLOSEADAPTER { hAdapter: self.0 };
        // SAFETY: the handle was opened by `open` and is closed only here.
        let _ = unsafe { D3DKMTCloseAdapter(&close) };
    }
}

/// One `D3DKMTQueryStatistics` call; `id` is the node or segment for those query types.
fn statistics(
    adapter: u64,
    kind: D3DKMT_QUERYSTATISTICS_TYPE,
    id: u32,
) -> Option<D3DKMT_QUERYSTATISTICS> {
    // SAFETY: a plain C structure for which all zeroes is a valid value.
    let mut query: D3DKMT_QUERYSTATISTICS = unsafe { std::mem::zeroed() };
    query.Type = kind;
    query.AdapterLuid = luid(adapter);
    // The node and segment queries both take their number as the first field of the input union.
    query.Anonymous.QueryNode.NodeId = id;
    // SAFETY: the kernel writes into `query`, which the pointer borrows mutably.
    let status = unsafe { D3DKMTQueryStatistics(std::ptr::from_mut(&mut query)) };
    status.is_ok().then_some(query)
}

fn adapter_type_bits(adapter: u64) -> u32 {
    let mut kind = D3DKMT_ADAPTERTYPE::default();
    let read = Handle::open(adapter).and_then(|h| {
        // SAFETY: `D3DKMT_ADAPTERTYPE` is the structure of this query type.
        unsafe { h.query(KMTQAITYPE_ADAPTERTYPE, &mut kind) }
    });
    // SAFETY: the union is a 32-bit mask under either view.
    read.map_or(0, |()| unsafe { kind.Anonymous.Value })
}

/// Every adapter DXGI lists.
fn adapters(factory: &IDXGIFactory1) -> Vec<AdapterInfo> {
    let mut list = Vec::new();
    for index in 0..MAX_ADAPTERS {
        // SAFETY: a COM call on a live factory; it fails past the last adapter.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        // SAFETY: a COM call on the adapter just returned.
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let end = desc.Description.iter().position(|&c| c == 0);
        let name = String::from_utf16_lossy(&desc.Description[..end.unwrap_or(0)]);
        let id =
            (desc.AdapterLuid.HighPart as u32 as u64) << 32 | u64::from(desc.AdapterLuid.LowPart);
        let bits = adapter_type_bits(id);
        let flag = |mask: i32| desc.Flags & mask as u32 != 0;
        list.push(AdapterInfo {
            name: name.trim().to_owned(),
            vendor_id: desc.VendorId,
            luid: id,
            dedicated_memory: desc.DedicatedVideoMemory as u64,
            shared_memory: desc.SharedSystemMemory as u64,
            software: flag(DXGI_ADAPTER_FLAG_SOFTWARE.0) || bits & TYPE_SOFTWARE != 0,
            remote: flag(DXGI_ADAPTER_FLAG_REMOTE.0),
            indirect_display: bits & TYPE_INDIRECT_DISPLAY != 0,
            paravirtualized: bits & TYPE_PARAVIRTUALIZED != 0,
            hybrid_integrated: bits & TYPE_HYBRID_INTEGRATED != 0,
            hybrid_discrete: bits & TYPE_HYBRID_DISCRETE != 0,
        });
    }
    list
}

/// The adapter being read, with what does not change while it is there.
struct Device {
    info: AdapterInfo,
    handle: Handle,
    nodes: u32,
    segments: u32,
    /// The node whose clock is the GPU's core clock.
    render_node: u32,
    /// Zeroed when the driver does not report its limits.
    caps: D3DKMT_ADAPTER_PERFDATACAPS,
    /// Running time of every node and when it was read.
    previous: Option<(Instant, Vec<Option<i64>>)>,
}

impl Device {
    fn open(info: AdapterInfo) -> Option<Self> {
        let handle = Handle::open(info.luid)?;
        let stats = statistics(info.luid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0)?;
        // SAFETY: an adapter query fills this member.
        let counts = unsafe { stats.QueryResult.AdapterInformation };
        let nodes = counts.NodeCount.min(MAX_NODES);
        let segments = counts.NbSegments.min(MAX_SEGMENTS);

        let render_node = (0..nodes)
            .find(|&node| {
                let mut meta = D3DKMT_NODEMETADATA {
                    NodeOrdinalAndAdapterIndex: node,
                    ..Default::default()
                };
                // SAFETY: `D3DKMT_NODEMETADATA` is the structure of this query type.
                let read = unsafe { handle.query(KMTQAITYPE_NODEMETADATA, &mut meta) };
                let engine = meta.NodeData.EngineType;
                read.is_some() && engine.0 == ENGINE_3D
            })
            .unwrap_or(0);

        let mut caps = D3DKMT_ADAPTER_PERFDATACAPS::default();
        // SAFETY: `D3DKMT_ADAPTER_PERFDATACAPS` is the structure of this query type.
        if unsafe { handle.query(KMTQAITYPE_ADAPTERPERFDATA_CAPS, &mut caps) }.is_none() {
            caps = D3DKMT_ADAPTER_PERFDATACAPS::default();
        }

        Some(Self {
            info,
            handle,
            nodes,
            segments,
            render_node,
            caps,
            previous: None,
        })
    }

    fn perf_data(&self) -> Option<D3DKMT_ADAPTER_PERFDATA> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        // SAFETY: `D3DKMT_ADAPTER_PERFDATA` is the structure of this query type.
        unsafe { self.handle.query(KMTQAITYPE_ADAPTERPERFDATA, &mut data) }?;
        Some(data)
    }

    fn node_perf_data(&self) -> Option<D3DKMT_NODE_PERFDATA> {
        let mut data = D3DKMT_NODE_PERFDATA {
            NodeOrdinal: self.render_node,
            ..Default::default()
        };
        // SAFETY: `D3DKMT_NODE_PERFDATA` is the structure of this query type.
        unsafe { self.handle.query(KMTQAITYPE_NODEPERFDATA, &mut data) }?;
        Some(data)
    }

    fn running_times(&self) -> Vec<Option<i64>> {
        (0..self.nodes)
            .map(|node| {
                let stats = statistics(self.info.luid, D3DKMT_QUERYSTATISTICS_NODE, node)?;
                // SAFETY: a node query fills this member.
                let node = unsafe { &stats.QueryResult.NodeInformation };
                Some(node.GlobalInformation.RunningTime)
            })
            .collect()
    }

    /// Resident bytes: aperture segments are system memory, the others the GPU's own.
    fn memory_use(&self) -> Option<MemoryUse> {
        let mut used = MemoryUse::default();
        for segment in 0..self.segments {
            let stats = statistics(self.info.luid, D3DKMT_QUERYSTATISTICS_SEGMENT, segment)?;
            // SAFETY: a segment query fills this member.
            let info = unsafe { &stats.QueryResult.SegmentInformation };
            if info.Aperture != 0 {
                used.shared = used.shared.saturating_add(info.BytesResident);
            } else {
                used.dedicated = used.dedicated.saturating_add(info.BytesResident);
            }
        }
        (self.segments > 0).then_some(used)
    }

    /// One reading. `None` when the adapter no longer answers. The first one has no load.
    fn sample(&mut self) -> Option<Gpu> {
        // Fails once the adapter is removed or its driver restarted.
        statistics(self.info.luid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0)?;

        let now = Instant::now();
        let times = self.running_times();
        let load = self.previous.as_ref().and_then(|(at, prev)| {
            let elapsed = now.duration_since(*at).as_nanos() / 100;
            logic::busiest_engine(prev, &times, u64::try_from(elapsed).ok()?)
        });
        self.previous = Some((now, times));

        let (vram_used, vram_total) = logic::vram(&self.info, self.memory_use());
        let answer = self.perf_data();
        let perf = answer.unwrap_or_default();
        let node = self.node_perf_data().unwrap_or_default();
        Some(Gpu {
            name: (!self.info.name.is_empty()).then(|| self.info.name.clone()),
            temp: logic::temperature(perf.Temperature, self.caps.TemperatureMax),
            load,
            core_clock: logic::megahertz(
                node.Frequency,
                node.MaxFrequencyOC.max(node.MaxFrequency),
            ),
            mem_clock: logic::megahertz(
                perf.MemoryFrequency,
                perf.MaxMemoryFrequencyOC.max(perf.MaxMemoryFrequency),
            ),
            vram_used,
            vram_total,
            fan_rpm: logic::fan_rpm(answer.map(|p| p.FanRPM), self.caps.MaxFanRPM),
            ..Gpu::default()
        })
    }
}

/// Lazily chosen adapter, kept until the list of adapters changes so that readings do not jump.
#[derive(Default)]
pub struct Wddm {
    /// Tells when the adapter list is out of date.
    factory: Option<IDXGIFactory1>,
    device: Option<Device>,
    retry_at: Option<Instant>,
}

impl Wddm {
    /// Reads the chosen GPU and its PCI vendor id, or `None` when there is none.
    pub fn read(&mut self) -> Option<(Gpu, u32)> {
        // SAFETY: a COM call on a live factory.
        let stale = self
            .factory
            .as_ref()
            .is_some_and(|f| !unsafe { f.IsCurrent() }.as_bool());
        if stale {
            self.release();
        }
        if self.device.is_none() {
            if self.retry_at.is_some_and(|t| Instant::now() < t) && !stale {
                return None;
            }
            self.open();
        }
        let device = self.device.as_mut()?;
        let vendor = device.info.vendor_id;
        let gpu = device.sample();
        if gpu.is_none() {
            self.release();
            self.retry_at = Some(Instant::now() + RETRY_AFTER);
        }
        gpu.map(|gpu| (gpu, vendor))
    }

    /// Closes the adapter; the next read chooses again.
    pub fn release(&mut self) {
        self.device = None;
        self.factory = None;
        self.retry_at = None;
    }

    fn open(&mut self) {
        // SAFETY: plain factory creation; DXGI needs no COM apartment.
        self.factory = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok();
        if let Some(factory) = &self.factory {
            let mut list = adapters(factory);
            self.device = logic::pick(&list).and_then(|i| Device::open(list.swap_remove(i)));
        }
        self.retry_at = self.device.is_none().then(|| Instant::now() + RETRY_AFTER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sensors::nvml::Nvml;
    use std::mem::offset_of;

    /// Sizes and offsets from `d3dkmthk.h` of the Windows SDK 10.0.22621 on x64.
    #[test]
    fn structures_match_the_sdk_header() {
        assert_eq!(size_of::<D3DKMT_ADAPTER_PERFDATA>(), 64);
        assert_eq!(offset_of!(D3DKMT_ADAPTER_PERFDATA, MemoryFrequency), 8);
        assert_eq!(offset_of!(D3DKMT_ADAPTER_PERFDATA, FanRPM), 48);
        assert_eq!(offset_of!(D3DKMT_ADAPTER_PERFDATA, Power), 52);
        assert_eq!(offset_of!(D3DKMT_ADAPTER_PERFDATA, Temperature), 56);
        assert_eq!(size_of::<D3DKMT_ADAPTER_PERFDATACAPS>(), 40);
        assert_eq!(offset_of!(D3DKMT_ADAPTER_PERFDATACAPS, MaxFanRPM), 24);
        assert_eq!(offset_of!(D3DKMT_ADAPTER_PERFDATACAPS, TemperatureMax), 28);
        assert_eq!(size_of::<D3DKMT_NODE_PERFDATA>(), 56);
        assert_eq!(offset_of!(D3DKMT_NODE_PERFDATA, Frequency), 8);
        assert_eq!(offset_of!(D3DKMT_NODE_PERFDATA, MaxFrequency), 16);
        assert_eq!(size_of::<D3DKMT_ADAPTERTYPE>(), 4);
    }

    /// Manual check of this path against NVML on an NVIDIA card:
    /// `cargo test live_wddm -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads the real hardware"]
    fn live_wddm() {
        let (mut wddm, mut nvml) = (Wddm::default(), Nvml::default());
        let start = Instant::now();
        let first = wddm.read();
        println!("opening and first read: {:?}", start.elapsed());
        let device = wddm
            .device
            .as_ref()
            .expect("no adapter Windows can report on");
        println!("adapter: {:?}", device.info);
        println!(
            "nodes {}, segments {}, render node {}",
            device.nodes, device.segments, device.render_node
        );
        println!("caps: {:?}", device.caps);
        println!("perf: {:?}", device.perf_data());
        println!("node: {:?}", device.node_perf_data());
        assert!(first.is_some());
        nvml.read();

        for _ in 0..10 {
            std::thread::sleep(Duration::from_secs(1));
            let start = Instant::now();
            let generic = wddm.read().map(|(gpu, _)| gpu).unwrap();
            let cost = start.elapsed();
            let nvidia = nvml.read().unwrap_or_default();
            println!("read in {cost:?}            windows / nvml");
            let rows = [
                ("temp C", generic.temp, nvidia.temp),
                ("load %", generic.load, nvidia.load),
                ("core MHz", generic.core_clock, nvidia.core_clock),
                ("mem MHz", generic.mem_clock, nvidia.mem_clock),
                ("vram used MB", generic.vram_used, nvidia.vram_used),
                ("vram total MB", generic.vram_total, nvidia.vram_total),
                ("fan rpm", generic.fan_rpm, nvidia.fan_rpm),
                ("fan %", generic.fan_pct, nvidia.fan_pct),
                ("power W", generic.power, nvidia.power),
            ];
            for (name, windows, nvidia) in rows {
                println!("  {name:14} {windows:?} / {nvidia:?}");
            }
        }
    }

    #[test]
    fn a_luid_survives_the_round_trip() {
        let l = luid(0xFFFF_FFFF_1234_5678);
        assert_eq!((l.HighPart, l.LowPart), (-1, 0x1234_5678));
    }
}
