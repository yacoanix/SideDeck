//! Outbound-only pipe server. Each instance has its own thread, so a client that stops reading
//! only loses its own connection. Nothing is ever read from a client.

use crate::protocol::{FRAME_LEN, Frame};
use crate::wide;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_OUTBOUND, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::core::PCWSTR;

/// Room for about six frames; a client further behind than this blocks its writer.
const OUT_BUFFER: u32 = 1024;

#[derive(Debug, Clone)]
pub struct ServerOptions {
    pub name: String,
    /// Security descriptor of the pipe, in SDDL.
    pub sddl: String,
    pub instances: u32,
    /// A client that does not take a frame within this time is disconnected.
    pub write_timeout: Duration,
}

impl ServerOptions {
    /// SYSTEM (the service) has full control. Interactive users may only connect and read:
    /// `0x120089` is `FILE_GENERIC_READ`, without `FILE_CREATE_PIPE_INSTANCE` (`0x4`).
    pub const SERVICE_SDDL: &'static str = "D:P(A;;GA;;;SY)(A;;0x120089;;;IU)";

    pub fn service() -> Self {
        Self {
            name: crate::PIPE_NAME.to_owned(),
            sddl: Self::SERVICE_SDDL.to_owned(),
            instances: 4,
            write_timeout: Duration::from_millis(500),
        }
    }
}

struct Owned(HANDLE);

// SAFETY: kernel handles may be used from any thread.
unsafe impl Send for Owned {}
// SAFETY: see above; the wrapped handles are only used with thread-safe calls.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Hub {
    /// Sequence number and bytes of the latest frame.
    latest: Mutex<(u64, [u8; FRAME_LEN])>,
    changed: Condvar,
    clients: AtomicUsize,
    stopping: AtomicBool,
    /// Manual-reset event, set on stop to interrupt pending I/O waits.
    stop: Owned,
}

impl Hub {
    fn latest(&self) -> MutexGuard<'_, (u64, [u8; FRAME_LEN])> {
        self.latest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Blocks until a frame newer than `seen` is published; `None` when stopping.
    fn next(&self, seen: &mut u64) -> Option<[u8; FRAME_LEN]> {
        let mut latest = self.latest();
        while latest.0 == *seen && !self.stopping() {
            latest = self
                .changed
                .wait(latest)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *seen = latest.0;
        (!self.stopping()).then_some(latest.1)
    }
}

pub struct Server {
    hub: Arc<Hub>,
    threads: Vec<JoinHandle<()>>,
}

fn manual_event() -> io::Result<Owned> {
    // SAFETY: unnamed event without security attributes.
    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }?;
    Ok(Owned(event))
}

fn create_instances(options: &ServerOptions) -> io::Result<Vec<Owned>> {
    let sddl = wide(&options.sddl);
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: NUL-terminated SDDL and a valid out pointer.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let name = wide(&options.name);
    let instances = (0..options.instances)
        .map(|index| {
            let mut mode = PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED;
            if index == 0 {
                // Fails if anything else already serves this name.
                mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
            }
            // SAFETY: valid name and attributes, which outlive the call.
            let handle = unsafe {
                CreateNamedPipeW(
                    PCWSTR(name.as_ptr()),
                    mode,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    options.instances,
                    OUT_BUFFER,
                    0,
                    0,
                    Some(&attributes),
                )
            };
            if handle.is_invalid() {
                Err(io::Error::last_os_error())
            } else {
                Ok(Owned(handle))
            }
        })
        .collect();
    // SAFETY: allocated by the conversion function above.
    unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    instances
}

/// Waits for a pending operation; cancels it on stop or timeout. True when it completed.
fn finish(pipe: HANDLE, overlapped: &OVERLAPPED, stop: HANDLE, timeout_ms: u32) -> bool {
    let handles = [overlapped.hEvent, stop];
    // SAFETY: both handles are valid events.
    let wait = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
    let completed = wait == WAIT_OBJECT_0;
    if !completed {
        // SAFETY: the operation belongs to this pipe and `overlapped`.
        let _ = unsafe { CancelIoEx(pipe, Some(overlapped)) };
    }
    let mut bytes = 0;
    // SAFETY: waits until the kernel no longer uses `overlapped` and its buffer.
    let result = unsafe { GetOverlappedResult(pipe, overlapped, &mut bytes, true) };
    completed && result.is_ok()
}

fn connect(pipe: HANDLE, event: HANDLE, stop: HANDLE) -> bool {
    let mut overlapped = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    // SAFETY: `overlapped` lives until the operation finishes (see `finish`).
    match unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) } {
        Ok(()) => true,
        Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            finish(pipe, &overlapped, stop, u32::MAX)
        }
        Err(_) => false,
    }
}

fn send(pipe: HANDLE, event: HANDLE, stop: HANDLE, frame: &[u8], timeout: Duration) -> bool {
    let mut overlapped = OVERLAPPED {
        hEvent: event,
        ..Default::default()
    };
    // SAFETY: `frame` and `overlapped` live until the operation finishes (see `finish`).
    match unsafe { WriteFile(pipe, Some(frame), None, Some(&mut overlapped)) } {
        Ok(()) => true,
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            finish(pipe, &overlapped, stop, timeout.as_millis() as u32)
        }
        Err(_) => false,
    }
}

fn serve(hub: &Hub, pipe: &Owned, event: &Owned, timeout: Duration) {
    while !hub.stopping() {
        if connect(pipe.0, event.0, hub.stop.0) {
            let mut seen = hub.latest().0;
            hub.clients.fetch_add(1, Ordering::SeqCst);
            while let Some(frame) = hub.next(&mut seen) {
                if !send(pipe.0, event.0, hub.stop.0, &frame, timeout) {
                    break;
                }
            }
            hub.clients.fetch_sub(1, Ordering::SeqCst);
        } else if !hub.stopping() {
            // A client that left before being accepted; never spin on a broken instance.
            std::thread::sleep(Duration::from_millis(100));
        }
        // SAFETY: valid pipe instance; fails harmlessly when not connected.
        let _ = unsafe { DisconnectNamedPipe(pipe.0) };
    }
}

impl Server {
    pub fn start(options: &ServerOptions) -> io::Result<Self> {
        let hub = Arc::new(Hub {
            latest: Mutex::new((0, [0; FRAME_LEN])),
            changed: Condvar::new(),
            clients: AtomicUsize::new(0),
            stopping: AtomicBool::new(false),
            stop: manual_event()?,
        });
        let pipes = create_instances(options)?;
        let mut server = Self {
            hub,
            threads: Vec::new(),
        };
        for pipe in pipes {
            let (hub, event) = (server.hub.clone(), manual_event()?);
            let timeout = options.write_timeout;
            let thread = std::thread::Builder::new()
                .name("sensors-pipe".into())
                .spawn(move || serve(&hub, &pipe, &event, timeout))?;
            server.threads.push(thread);
        }
        Ok(server)
    }

    /// Number of connected clients.
    pub fn clients(&self) -> usize {
        self.hub.clients.load(Ordering::SeqCst)
    }

    /// Hands the frame to every client. Never blocks on a client.
    pub fn publish(&self, frame: &Frame) {
        let mut latest = self.hub.latest();
        *latest = (latest.0.wrapping_add(1), frame.encode());
        drop(latest);
        self.hub.changed.notify_all();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        {
            // Under the lock so that no thread misses the wake-up.
            let _latest = self.hub.latest();
            self.hub.stopping.store(true, Ordering::SeqCst);
        }
        self.hub.changed.notify_all();
        // SAFETY: valid event.
        let _ = unsafe { SetEvent(self.hub.stop.0) };
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}
