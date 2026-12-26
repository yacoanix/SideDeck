//! App side of the pipe. Never blocks: each poll drains what is already in the pipe.

use crate::protocol::{FRAME_LEN, Frame, Header, header};
use crate::{SERVICE_NAME, wide};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, ERROR_SERVICE_DOES_NOT_EXIST, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_NONE, OPEN_EXISTING, ReadFile, SECURITY_ANONYMOUS,
    SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, PeekNamedPipe};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_STATUS_PROCESS,
};
use windows::core::PCWSTR;

const RETRY_AFTER: Duration = Duration::from_secs(5);
/// A version mismatch does not fix itself: ask again rarely.
const RETRY_NEWER: Duration = Duration::from_secs(30);
/// A frame older (or newer) than this, by the machine clock, is not used.
const FRESH_MS: u64 = 5_000;
/// Most bytes drained per poll, so a flooding server cannot hold the caller.
const MAX_DRAIN: usize = 64 * FRAME_LEN;

/// What the service control manager says about the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceProcess {
    NotInstalled,
    Stopped,
    Running(u32),
}

/// State of the connection to the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    NotInstalled,
    Stopped,
    /// Running, but no current data: connecting, pipe busy or broken.
    Waiting,
    /// The pipe is served by a process that is not the service.
    Untrusted,
    /// The service speaks a newer protocol: the app needs updating.
    Newer,
    Connected,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub link: Link,
    /// The latest fresh frame; only with [`Link::Connected`].
    pub frame: Option<Frame>,
}

/// Why the stream was abandoned.
enum Broken {
    Stream,
    Newer,
}

struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        // SAFETY: owned handle closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

/// Asks the service control manager (no elevation needed).
pub fn query_service() -> ServiceProcess {
    query_service_named(SERVICE_NAME)
}

fn query_service_named(service: &str) -> ServiceProcess {
    let name = wide(service);
    // SAFETY: local machine, connect access only.
    let Ok(manager) =
        (unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) })
    else {
        return ServiceProcess::Stopped;
    };
    let manager = ScHandle(manager);
    // SAFETY: valid manager handle and NUL-terminated name.
    let service =
        match unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), SERVICE_QUERY_STATUS) } {
            Ok(handle) => ScHandle(handle),
            Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => {
                return ServiceProcess::NotInstalled;
            }
            Err(_) => return ServiceProcess::Stopped,
        };
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: the slice covers exactly the status structure, which is plain data.
    let queried = unsafe {
        let buffer = std::slice::from_raw_parts_mut(
            (&raw mut status).cast::<u8>(),
            size_of::<SERVICE_STATUS_PROCESS>(),
        );
        QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(buffer), &mut needed)
    };
    if queried.is_ok() && status.dwCurrentState == SERVICE_RUNNING && status.dwProcessId != 0 {
        ServiceProcess::Running(status.dwProcessId)
    } else {
        ServiceProcess::Stopped
    }
}

struct Pipe(HANDLE);

// SAFETY: kernel handles may be used from any thread.
unsafe impl Send for Pipe {}

impl Drop for Pipe {
    fn drop(&mut self) {
        // SAFETY: owned handle closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Pipe {
    /// Opens for reading only; the server may not impersonate this process.
    fn open(name: &str) -> Option<Self> {
        let name = wide(name);
        // SAFETY: NUL-terminated name; no template or security attributes.
        unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                None,
            )
        }
        .ok()
        .map(Self)
    }

    fn server_pid(&self) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: valid pipe handle and out pointer.
        unsafe { GetNamedPipeServerProcessId(self.0, &mut pid) }.ok()?;
        Some(pid)
    }

    /// Reads what is already buffered, without blocking.
    fn drain(&self, into: &mut Vec<u8>) -> Option<()> {
        let mut drained = 0;
        while drained < MAX_DRAIN {
            let mut available = 0;
            // SAFETY: only the available byte count is requested.
            unsafe { PeekNamedPipe(self.0, None, 0, None, Some(&mut available), None) }.ok()?;
            if available == 0 {
                break;
            }
            let mut chunk = [0u8; 256];
            let len = chunk.len().min(available as usize);
            let mut read = 0;
            // SAFETY: at most `available` bytes are asked for, so this does not block.
            unsafe { ReadFile(self.0, Some(&mut chunk[..len]), Some(&mut read), None) }.ok()?;
            if read == 0 {
                return None;
            }
            into.extend_from_slice(&chunk[..read as usize]);
            drained += read as usize;
        }
        Some(())
    }
}

pub struct Client {
    name: String,
    service: Box<dyn Fn() -> ServiceProcess + Send>,
    pipe: Option<Pipe>,
    pending: Vec<u8>,
    last: Option<Frame>,
    /// Outcome of the last failed attempt and when to try again.
    failed: Option<(Link, Instant)>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(crate::PIPE_NAME, query_service)
    }
}

impl Client {
    /// `service` tells which process is allowed to serve the pipe.
    pub fn new(name: &str, service: impl Fn() -> ServiceProcess + Send + 'static) -> Self {
        Self {
            name: name.to_owned(),
            service: Box::new(service),
            pipe: None,
            pending: Vec::new(),
            last: None,
            failed: None,
        }
    }

    fn connect(&mut self) -> Result<(), Link> {
        let pid = match (self.service)() {
            ServiceProcess::NotInstalled => return Err(Link::NotInstalled),
            ServiceProcess::Stopped => return Err(Link::Stopped),
            ServiceProcess::Running(pid) => pid,
        };
        let pipe = Pipe::open(&self.name).ok_or(Link::Waiting)?;
        if pipe.server_pid() != Some(pid) {
            return Err(Link::Untrusted);
        }
        self.pipe = Some(pipe);
        Ok(())
    }

    fn disconnect(&mut self) {
        self.pipe = None;
        self.pending.clear();
        self.last = None;
    }

    /// Consumes complete frames.
    fn receive(&mut self) -> Result<(), Broken> {
        let pipe = self.pipe.as_ref().ok_or(Broken::Stream)?;
        pipe.drain(&mut self.pending).ok_or(Broken::Stream)?;
        let mut used = 0;
        loop {
            let rest = &self.pending[used..];
            let len = match header(rest) {
                Header::Incomplete => break,
                Header::Frame(len) => len,
                Header::Newer => return Err(Broken::Newer),
                Header::Invalid => return Err(Broken::Stream),
            };
            let Some(bytes) = rest.get(..len) else {
                break;
            };
            self.last = Some(Frame::decode(bytes).ok_or(Broken::Stream)?);
            used += len;
        }
        self.pending.drain(..used);
        Ok(())
    }

    /// Call about once per second. `now_ms` is [`crate::unix_ms`].
    pub fn poll(&mut self, now_ms: u64) -> Reading {
        let down = |link| Reading { link, frame: None };
        if self.pipe.is_none() {
            if let Some((link, retry_at)) = self.failed
                && Instant::now() < retry_at
            {
                return down(link);
            }
            if let Err(link) = self.connect() {
                self.failed = Some((link, Instant::now() + RETRY_AFTER));
                return down(link);
            }
            self.failed = None;
        }
        if let Err(broken) = self.receive() {
            let (link, wait) = match broken {
                Broken::Stream => (Link::Waiting, RETRY_AFTER),
                Broken::Newer => (Link::Newer, RETRY_NEWER),
            };
            self.disconnect();
            self.failed = Some((link, Instant::now() + wait));
            return down(link);
        }
        match self.last {
            Some(frame) if frame.timestamp_ms.abs_diff(now_ms) <= FRESH_MS => Reading {
                link: Link::Connected,
                frame: Some(frame),
            },
            _ => down(Link::Waiting),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_service_is_not_installed() {
        assert_eq!(
            query_service_named("SideDeckNoSuchServiceForTests"),
            ServiceProcess::NotInstalled
        );
    }
}
