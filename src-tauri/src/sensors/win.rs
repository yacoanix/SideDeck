//! Thin, read-only Win32 helpers used by the sensor readers. All `unsafe` of the sensor code
//! lives here.

#![allow(unsafe_code)]

use super::gate::{Rect, Window};
use std::collections::HashSet;
use windows::Win32::Foundation::{CloseHandle, HANDLE, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{
    FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
    VirtualQuery,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_QWORD, RRF_RT_REG_SZ,
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::{
    GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    IsZoomed, WS_CAPTION, WS_THICKFRAME,
};
use windows::core::{PCWSTR, PWSTR};

/// Failure to obtain a copy of a shared-memory mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShmError {
    /// The mapping does not exist or cannot be opened for reading.
    NotFound,
    /// The mapping is smaller than the minimum header.
    Invalid,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Mapping {
    handle: HANDLE,
    view: *const u8,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: `view` and `handle` were obtained from MapViewOfFile/OpenFileMappingW and are
        // released exactly once here.
        unsafe {
            let _ = UnmapViewOfFile(windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.view as *mut _,
            });
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Opens the named mapping read-only, copies `size_of(header)` bytes (bounded by `max_len` and by
/// the mapped region) and closes it again. `size_of` receives the first `header_len` bytes and
/// may return `None` when the header is not valid; the header itself is then returned so the
/// caller's parser can report the precise reason.
pub fn read_shared_memory(
    name: &str,
    header_len: usize,
    max_len: usize,
    size_of: fn(&[u8]) -> Option<usize>,
) -> Result<Vec<u8>, ShmError> {
    let wname = wide(name);
    // SAFETY: `wname` is NUL-terminated and outlives the call.
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(wname.as_ptr())) }
        .map_err(|_| ShmError::NotFound)?;
    // SAFETY: `handle` is a valid mapping handle opened with read access.
    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    if view.Value.is_null() {
        // SAFETY: handle is valid and not used afterwards.
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err(ShmError::NotFound);
    }
    let mapping = Mapping {
        handle,
        view: view.Value as *const u8,
    };

    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: `info` is a valid out buffer of the size passed.
    let queried = unsafe {
        VirtualQuery(
            Some(mapping.view.cast()),
            &mut info,
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if queried == 0 || info.RegionSize < header_len {
        return Err(ShmError::Invalid);
    }
    let region = info.RegionSize;

    let copy = |len: usize| {
        let mut out = vec![0u8; len];
        // SAFETY: the view is readable for `region >= len` bytes. A raw copy is used because
        // another process may write concurrently; no reference into the mapping is created.
        unsafe { std::ptr::copy_nonoverlapping(mapping.view, out.as_mut_ptr(), len) };
        out
    };

    let header = copy(header_len);
    let wanted = size_of(&header)
        .unwrap_or(header_len)
        .clamp(header_len, max_len)
        .min(region);
    Ok(if wanted == header_len {
        header
    } else {
        copy(wanted)
    })
}

/// Process id owning the foreground window.
pub fn foreground_pid() -> Option<u32> {
    // SAFETY: plain Win32 queries without pointer ownership.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// Executable file name of a process, from a process list snapshot: the process itself is not
/// opened, so anti-cheat protected games are never touched.
pub fn process_name(pid: u32) -> Option<String> {
    // SAFETY: the snapshot handle is closed below; `entry` carries its own size.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = None;
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more && found.is_none() {
            if entry.th32ProcessID == pid {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                found = Some(String::from_utf16_lossy(&entry.szExeFile[..len]));
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}

/// Size and frame of the foreground window and of its monitor.
pub fn foreground_window() -> Option<Window> {
    let rect = |r: RECT| Rect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    };
    // SAFETY: plain window queries with valid out pointers; a window that closed meanwhile
    // makes them fail.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return None;
        }
        let mut window = RECT::default();
        GetWindowRect(hwnd, &mut window).ok()?;
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .ok()
        .ok()?;
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        Some(Window {
            rect: rect(window),
            monitor: rect(monitor.rcMonitor),
            maximized: IsZoomed(hwnd).as_bool(),
            // A title bar is two style bits; one of them alone is just a border.
            framed: style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0,
        })
    }
}

/// Lower case executable names of the games Windows (Game Bar) has seen for this user: the file
/// name of `MatchedExeFullPath` under `GameConfigStore\Children`. Read only.
pub fn registered_games() -> HashSet<String> {
    const CHILDREN: &str = r"System\GameConfigStore\Children";
    let mut games = HashSet::new();
    let (path, value) = (wide(CHILDREN), wide("MatchedExeFullPath"));
    let mut key = HKEY::default();
    // SAFETY: NUL-terminated path and a valid out pointer.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            None,
            KEY_READ,
            &mut key,
        )
    };
    if opened.is_err() {
        return games;
    }
    for index in 0..4096 {
        // Key names are at most 255 characters.
        let mut name = [0u16; 256];
        let mut len = name.len() as u32;
        // SAFETY: `name` holds `len` characters.
        let listed = unsafe {
            RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if listed.is_err() {
            break;
        }
        let mut data = [0u16; 1024];
        let mut size = std::mem::size_of_val(&data) as u32;
        // SAFETY: `name` is NUL-terminated by the call above and `data` holds `size` bytes.
        let read = unsafe {
            RegGetValueW(
                key,
                PCWSTR(name.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(data.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        if read.is_ok() {
            let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
            let full = String::from_utf16_lossy(&data[..end]);
            if let Some(file) = full.rsplit('\\').next().filter(|f| !f.is_empty()) {
                games.insert(file.to_lowercase());
            }
        }
    }
    // SAFETY: opened above, closed once.
    let _ = unsafe { RegCloseKey(key) };
    games
}

/// Milliseconds since boot (wraps every ~49 days), the clock RTSS timestamps use.
pub fn tick_count() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetTickCount() }
}

/// `(total, available)` physical memory in bytes.
pub fn memory_status() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is initialized with its size as the API requires.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some((status.ullTotalPhys, status.ullAvailPhys))
}

fn registry_string(subkey: &str, value: &str) -> Option<String> {
    registry_get(subkey, value, RRF_RT_REG_SZ.0).and_then(|bytes| {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|&u| u != 0)
            .collect();
        let s = String::from_utf16_lossy(&units).trim().to_owned();
        (!s.is_empty()).then_some(s)
    })
}

fn registry_qword(subkey: &str, value: &str) -> Option<u64> {
    let bytes = registry_get(subkey, value, RRF_RT_REG_QWORD.0)?;
    Some(u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?))
}

fn registry_get(subkey: &str, value: &str, flags: u32) -> Option<Vec<u8>> {
    let (wsub, wval) = (wide(subkey), wide(value));
    let mut size = 0u32;
    let root: HKEY = HKEY_LOCAL_MACHINE;
    let flags = windows::Win32::System::Registry::REG_ROUTINE_FLAGS(flags);
    // SAFETY: first call only queries the required size; strings are NUL-terminated.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(wsub.as_ptr()),
            PCWSTR(wval.as_ptr()),
            flags,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.is_err() || size == 0 || size > 4096 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    // SAFETY: `buf` is `size` bytes long as reported by the previous call.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(wsub.as_ptr()),
            PCWSTR(wval.as_ptr()),
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then(|| {
        buf.truncate(size as usize);
        buf
    })
}

/// Marketing name of the CPU from the registry.
pub fn cpu_name() -> Option<String> {
    registry_string(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
}

/// Name of the display adapter with the most dedicated memory (the discrete GPU on hybrid
/// systems), from the display class registry key.
pub fn gpu_name() -> Option<String> {
    const CLASS: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut best: Option<(u64, String)> = None;
    for index in 0..16 {
        let key = format!(r"{CLASS}\{index:04}");
        let Some(name) = registry_string(&key, "DriverDesc") else {
            continue;
        };
        let memory = registry_qword(&key, "HardwareInformation.qwMemorySize").unwrap_or(0);
        if best.as_ref().is_none_or(|(m, _)| memory > *m) {
            best = Some((memory, name));
        }
    }
    best.map(|(_, name)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_process_without_opening_it() {
        let name = process_name(std::process::id()).unwrap();
        assert!(name.to_lowercase().ends_with(".exe"), "{name}");
        assert_eq!(process_name(u32::MAX), None);
    }

    #[test]
    fn registered_games_are_bare_lower_case_names() {
        for name in registered_games() {
            assert!(
                !name.contains('\\') && name == name.to_lowercase(),
                "{name}"
            );
        }
    }
}
