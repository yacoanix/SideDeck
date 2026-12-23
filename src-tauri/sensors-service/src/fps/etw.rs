//! The real trace session. All of its `unsafe` lives here.

use super::events::{self, Provider, Raw, SUBSCRIPTIONS, Subscription};
use super::tracker::Event;
use super::{Fault, Trace, Tracer};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_NO_SYSTEM_RESOURCES,
    ERROR_SUCCESS, GetLastError, WIN32_ERROR,
};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, ENABLE_TRACE_PARAMETERS,
    ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_ENABLE_PROPERTY_IGNORE_KEYWORD_0, EVENT_FILTER_DESCRIPTOR, EVENT_FILTER_TYPE_EVENT_ID,
    EVENT_HEADER_FLAG_32_BIT_HEADER, EVENT_RECORD, EVENT_TRACE_CONTROL_QUERY,
    EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, EnableTraceEx2, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_RAW_TIMESTAMP, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
    ProcessTrace, StartTraceW, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::core::{GUID, PCWSTR, PWSTR};

/// Fixed names: a session outlives a crashed process and is found again by them.
pub const SERVICE_SESSION: &str = "SideDeck.Sensors.Fps";
/// Used by `probe-fps`, so that it never disturbs the service.
pub const PROBE_SESSION: &str = "SideDeck.Sensors.FpsProbe";

const NAME_UNITS: usize = 64;
/// Events waiting for the next tick; past this they count as lost.
const MAX_QUEUE: usize = 65_536;

/// `EVENT_TRACE_PROPERTIES` followed by the room Windows writes the session name into.
#[repr(C)]
struct Properties {
    trace: EVENT_TRACE_PROPERTIES,
    name: [u16; NAME_UNITS],
}

fn properties() -> Properties {
    // SAFETY: plain data, for which zero is valid.
    let mut p: Properties = unsafe { std::mem::zeroed() };
    p.trace.Wnode.BufferSize = size_of::<Properties>() as u32;
    p.trace.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    // Timestamps from the performance counter.
    p.trace.Wnode.ClientContext = 1;
    p.trace.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p.trace.LoggerNameOffset = std::mem::offset_of!(Properties, name) as u32;
    // Real time only, no file; at most 64 buffers of 64 KB (4 MB).
    p.trace.BufferSize = 64;
    p.trace.MinimumBuffers = 8;
    p.trace.MaximumBuffers = 64;
    p.trace.FlushTimer = 1;
    p
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn fault(error: WIN32_ERROR) -> Fault {
    match error {
        ERROR_ACCESS_DENIED => Fault::AccessDenied,
        ERROR_NO_SYSTEM_RESOURCES => Fault::SessionLimit,
        _ => Fault::Failed,
    }
}

/// Stops the session of that exact name, if it exists.
pub fn stop_session(name: &str) {
    let name = wide(name);
    let mut p = properties();
    // SAFETY: NUL-terminated name and a properties block of the declared size.
    let _ = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            &mut p.trace,
            EVENT_TRACE_CONTROL_STOP,
        )
    };
}

/// Written by the consumer thread.
#[derive(Default)]
struct Shared {
    queue: Mutex<Vec<Event>>,
    dropped: AtomicU64,
}

fn provider_of(guid: GUID) -> Option<Provider> {
    let value = guid.to_u128();
    SUBSCRIPTIONS
        .iter()
        .find(|s| s.guid == value)
        .map(|s| s.provider)
}

/// Runs on the consumer thread. Must not panic.
unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: ETW passes a valid record, and `UserContext` is the `Shared` given to
    // `OpenTraceW`, which outlives the consumer thread.
    let (record, shared) = unsafe {
        let Some(record) = record.as_ref() else {
            return;
        };
        let Some(shared) = record.UserContext.cast::<Shared>().as_ref() else {
            return;
        };
        (record, shared)
    };
    let header = &record.EventHeader;
    let Some(provider) = provider_of(header.ProviderId) else {
        return;
    };
    let data: &[u8] = if record.UserData.is_null() {
        &[]
    } else {
        // SAFETY: ETW describes a buffer of this length, valid during the callback.
        unsafe {
            std::slice::from_raw_parts(
                record.UserData.cast::<u8>(),
                usize::from(record.UserDataLength),
            )
        }
    };
    let pointer = if u32::from(header.Flags) & EVENT_HEADER_FLAG_32_BIT_HEADER != 0 {
        4
    } else {
        8
    };
    let Some(event) = events::decode(&Raw {
        provider,
        id: header.EventDescriptor.Id,
        pointer,
        pid: header.ProcessId,
        tid: header.ThreadId,
        ticks: header.TimeStamp,
        data,
    }) else {
        return;
    };
    let mut queue = shared.queue.lock().unwrap_or_else(PoisonError::into_inner);
    if queue.len() < MAX_QUEUE {
        queue.push(event);
    } else {
        shared.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

fn enable(session: CONTROLTRACE_HANDLE, subscription: &Subscription) -> WIN32_ERROR {
    /// `EVENT_FILTER_EVENT_ID` with room for the longest list used.
    #[repr(C)]
    struct IdFilter {
        filter_in: u8,
        reserved: u8,
        count: u16,
        ids: [u16; 4],
    }
    let count = subscription.ids.len().min(4);
    let mut filter = IdFilter {
        filter_in: 1,
        reserved: 0,
        count: count as u16,
        ids: [0; 4],
    };
    filter.ids[..count].copy_from_slice(&subscription.ids[..count]);
    let mut descriptor = EVENT_FILTER_DESCRIPTOR {
        Ptr: (&raw const filter) as u64,
        Size: (4 + 2 * count) as u32,
        Type: EVENT_FILTER_TYPE_EVENT_ID,
    };
    let parameters = ENABLE_TRACE_PARAMETERS {
        Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
        EnableProperty: EVENT_ENABLE_PROPERTY_IGNORE_KEYWORD_0,
        EnableFilterDesc: &mut descriptor,
        FilterDescCount: 1,
        ..Default::default()
    };
    let guid = GUID::from_u128(subscription.guid);
    // SAFETY: the filter, its descriptor and the parameters live until the call returns.
    unsafe {
        EnableTraceEx2(
            session,
            &guid,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            subscription.level,
            subscription.keyword,
            subscription.keyword,
            0,
            Some(&parameters),
        )
    }
}

pub struct EtwTracer {
    session: &'static str,
}

impl EtwTracer {
    pub fn new(session: &'static str) -> Self {
        Self { session }
    }
}

/// A started session and its consumer thread.
pub struct EtwTrace {
    name: &'static str,
    session: CONTROLTRACE_HANDLE,
    consumer: Option<PROCESSTRACE_HANDLE>,
    thread: Option<JoinHandle<()>>,
    /// Kept until the thread is joined: the callback holds a pointer to it.
    shared: Arc<Shared>,
    /// Providers that could not be enabled.
    missing: Vec<Provider>,
    frequency: i64,
}

impl Tracer for EtwTracer {
    type Trace = EtwTrace;

    fn start(&mut self) -> Result<EtwTrace, Fault> {
        let name = wide(self.session);
        let start = || {
            let mut handle = CONTROLTRACE_HANDLE::default();
            let mut p = properties();
            // SAFETY: NUL-terminated name shorter than the reserved room, valid out pointers.
            let error = unsafe { StartTraceW(&mut handle, PCWSTR(name.as_ptr()), &mut p.trace) };
            (error, handle)
        };
        stop_session(self.session);
        let (mut error, mut session) = start();
        if error == ERROR_ALREADY_EXISTS {
            stop_session(self.session);
            (error, session) = start();
        }
        if error != ERROR_SUCCESS {
            return Err(fault(error));
        }
        let mut frequency = 0;
        // SAFETY: valid out pointer.
        let _ = unsafe { QueryPerformanceFrequency(&mut frequency) };
        // From here on, dropping `trace` stops the session.
        let mut trace = EtwTrace {
            name: self.session,
            session,
            consumer: None,
            thread: None,
            shared: Arc::default(),
            missing: Vec::new(),
            frequency,
        };
        for subscription in &SUBSCRIPTIONS {
            let error = enable(trace.session, subscription);
            if error != ERROR_SUCCESS {
                if subscription.required {
                    return Err(fault(error));
                }
                trace.missing.push(subscription.provider);
            }
        }

        let mut logger = name.clone();
        // SAFETY: plain data, for which zero is valid.
        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
        logfile.LoggerName = PWSTR(logger.as_mut_ptr());
        logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
            | PROCESS_TRACE_MODE_EVENT_RECORD
            | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
        logfile.Anonymous2.EventRecordCallback = Some(on_event);
        logfile.Context = Arc::as_ptr(&trace.shared).cast::<c_void>().cast_mut();
        // SAFETY: the structure and the name are valid for the call.
        let consumer = unsafe { OpenTraceW(&mut logfile) };
        if consumer.Value == u64::MAX {
            // SAFETY: reads this thread's last error.
            return Err(fault(unsafe { GetLastError() }));
        }
        trace.consumer = Some(consumer);
        let thread = std::thread::Builder::new()
            .name("sensors-etw".into())
            .spawn(move || {
                // SAFETY: open consumer handle; returns once the session stops.
                let _ = unsafe { ProcessTrace(&[consumer], None, None) };
            })
            .map_err(|_| Fault::Failed)?;
        trace.thread = Some(thread);
        Ok(trace)
    }
}

impl EtwTrace {
    /// Optional providers Windows refused.
    pub fn missing(&self) -> &[Provider] {
        &self.missing
    }
}

impl Trace for EtwTrace {
    fn ticks_per_second(&self) -> i64 {
        self.frequency
    }

    fn now(&self) -> i64 {
        let mut now = 0;
        // SAFETY: valid out pointer.
        let _ = unsafe { QueryPerformanceCounter(&mut now) };
        now
    }

    fn drain(&mut self, into: &mut Vec<Event>) -> Result<u64, Fault> {
        // Somebody else stopped the session, or the consumer failed.
        if self.thread.as_ref().is_none_or(JoinHandle::is_finished) {
            return Err(Fault::Failed);
        }
        std::mem::swap(
            into,
            &mut *self
                .shared
                .queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let mut p = properties();
        // SAFETY: our session handle and a properties block of the declared size.
        let error = unsafe {
            ControlTraceW(
                self.session,
                PCWSTR::null(),
                &mut p.trace,
                EVENT_TRACE_CONTROL_QUERY,
            )
        };
        if error != ERROR_SUCCESS {
            return Err(fault(error));
        }
        Ok(self.shared.dropped.load(Ordering::Relaxed)
            + u64::from(p.trace.EventsLost)
            + u64::from(p.trace.RealTimeBuffersLost))
    }

    fn compositors(&mut self) -> Vec<u32> {
        compositors()
    }
}

impl Drop for EtwTrace {
    fn drop(&mut self) {
        stop_session(self.name);
        if let Some(consumer) = self.consumer.take() {
            // SAFETY: open consumer handle, closed once.
            let _ = unsafe { CloseTrace(consumer) };
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Pids named `dwm.exe`, from a process list snapshot: no process is opened.
fn compositors() -> Vec<u32> {
    let mut found = Vec::new();
    // SAFETY: the snapshot handle is closed below; `entry` carries its own size.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case("dwm.exe") {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_settings_are_bounded() {
        let p = properties();
        assert_eq!(p.trace.BufferSize * p.trace.MaximumBuffers, 4096);
        assert!(SERVICE_SESSION.len() < NAME_UNITS && PROBE_SESSION.len() < NAME_UNITS);
        assert_ne!(SERVICE_SESSION, PROBE_SESSION);
    }

    #[test]
    fn errors_are_told_apart() {
        assert_eq!(fault(ERROR_ACCESS_DENIED), Fault::AccessDenied);
        assert_eq!(fault(ERROR_NO_SYSTEM_RESOURCES), Fault::SessionLimit);
        assert_eq!(fault(ERROR_ALREADY_EXISTS), Fault::Failed);
    }
}
