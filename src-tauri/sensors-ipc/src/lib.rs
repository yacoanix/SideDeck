//! Link between the privileged sensor service (CPU and FPS) and the unprivileged app: a named pipe that
//! only carries data from the service to the client. See `docs/architecture.md`.

#![cfg(windows)]

mod client;
mod protocol;
mod server;

pub use client::{Client, Link, Reading, ServiceProcess, query_service};
pub use protocol::{
    FRAME_LEN, FpsList, FpsReport, FpsState, Frame, MAX_FPS, MAX_PROCESSES, ProcessFps, State,
    V1_LEN,
};
pub use server::{Server, ServerOptions};

/// Name of the Windows service.
pub const SERVICE_NAME: &str = "SideDeckSensors";
/// Name of the pipe the service serves.
pub const PIPE_NAME: &str = r"\\.\pipe\SideDeck.Sensors.v1";

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Milliseconds since the Unix epoch.
pub fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
