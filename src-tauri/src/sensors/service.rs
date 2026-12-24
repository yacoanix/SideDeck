//! CPU temperature, package power and frame rates from the SideDeck sensor service
//! (`sidedeck-sensors.exe`), read over its one-way pipe. The app never installs, starts or elevates
//! anything from here (see `setup`), and never sends the service anything.

use super::{Cpu, Gpu, Partial};
use serde::Serialize;
use sidedeck_sensors_ipc::{Client, FpsList, FpsState, Link, Reading, State, unix_ms};

/// State of the service as shown in the editor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceState {
    #[default]
    NotInstalled,
    Stopped,
    /// Running, but no current reading yet.
    Waiting,
    /// Something else serves the pipe; its data is ignored.
    Untrusted,
    PawnIoMissing,
    UnsupportedCpu,
    DriverError,
    /// The service speaks a newer protocol than this app.
    AppOutdated,
    Ok,
}

/// State of the service's frame measurements as shown in the editor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FpsService {
    #[default]
    NotInstalled,
    Stopped,
    Waiting,
    Untrusted,
    /// The installed service is older and does not measure frames.
    ServiceOutdated,
    AppOutdated,
    AccessDenied,
    SessionLimit,
    Error,
    Ok,
}

/// Everything one poll of the service says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sample {
    pub cpu_state: ServiceState,
    pub fps_state: FpsService,
    pub cpu: Option<Partial>,
    pub processes: FpsList,
}

/// The service's Intel support is experimental and the editor says so. Asked of this machine's
/// CPU, so the pipe protocol does not have to carry it.
pub fn intel_cpu() -> bool {
    let leaf = std::arch::x86_64::__cpuid(0);
    [leaf.ebx, leaf.edx, leaf.ecx].map(u32::to_le_bytes) == [*b"Genu", *b"ineI", *b"ntel"]
}

fn interpret(reading: Reading) -> Sample {
    let down = |cpu_state, fps_state| Sample {
        cpu_state,
        fps_state,
        ..Sample::default()
    };
    let frame = match (reading.link, reading.frame) {
        (Link::Connected, Some(frame)) => frame,
        (Link::NotInstalled, _) => {
            return down(ServiceState::NotInstalled, FpsService::NotInstalled);
        }
        (Link::Stopped, _) => return down(ServiceState::Stopped, FpsService::Stopped),
        (Link::Untrusted, _) => return down(ServiceState::Untrusted, FpsService::Untrusted),
        (Link::Newer, _) => return down(ServiceState::AppOutdated, FpsService::AppOutdated),
        _ => return down(ServiceState::Waiting, FpsService::Waiting),
    };
    let state = match frame.state {
        State::Ok => ServiceState::Ok,
        State::UnsupportedCpu => ServiceState::UnsupportedCpu,
        State::PawnIoMissing => ServiceState::PawnIoMissing,
        State::DriverError => ServiceState::DriverError,
    };
    let partial = (state == ServiceState::Ok).then(|| Partial {
        gpu: Gpu::default(),
        cpu: Cpu {
            temp: frame.temp,
            power: frame.power,
            ..Cpu::default()
        },
    });
    let (fps_state, processes) = match frame.fps {
        None => (FpsService::ServiceOutdated, FpsList::default()),
        Some(report) => {
            let fps_state = match report.state {
                FpsState::Ok => FpsService::Ok,
                FpsState::AccessDenied => FpsService::AccessDenied,
                FpsState::SessionLimit => FpsService::SessionLimit,
                FpsState::Failed => FpsService::Error,
            };
            (fps_state, report.processes)
        }
    };
    Sample {
        cpu_state: state,
        fps_state,
        cpu: partial,
        processes,
    }
}

#[derive(Default)]
pub struct Source {
    client: Client,
}

impl Source {
    pub fn read(&mut self) -> Sample {
        interpret(self.client.poll(unix_ms()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sidedeck_sensors_ipc::{FpsReport, Frame, ProcessFps};

    fn connected(state: State) -> Reading {
        Reading {
            link: Link::Connected,
            frame: Some(Frame {
                state,
                temp: Some(55.0),
                power: Some(65.0),
                timestamp_ms: 0,
                fps: None,
            }),
        }
    }

    #[test]
    fn only_an_ok_frame_provides_values() {
        let sample = interpret(connected(State::Ok));
        let cpu = sample.cpu.unwrap().cpu;
        assert_eq!(sample.cpu_state, ServiceState::Ok);
        assert_eq!((cpu.temp, cpu.power), (Some(55.0), Some(65.0)));
        for (wire, expected) in [
            (State::PawnIoMissing, ServiceState::PawnIoMissing),
            (State::UnsupportedCpu, ServiceState::UnsupportedCpu),
            (State::DriverError, ServiceState::DriverError),
        ] {
            let sample = interpret(connected(wire));
            assert_eq!((sample.cpu_state, sample.cpu), (expected, None));
        }
    }

    #[test]
    fn link_states_map_to_service_states() {
        for (link, expected) in [
            (Link::NotInstalled, ServiceState::NotInstalled),
            (Link::Stopped, ServiceState::Stopped),
            (Link::Waiting, ServiceState::Waiting),
            (Link::Untrusted, ServiceState::Untrusted),
            (Link::Newer, ServiceState::AppOutdated),
        ] {
            let sample = interpret(Reading { link, frame: None });
            assert_eq!((sample.cpu_state, sample.cpu), (expected, None));
        }
    }

    #[test]
    fn an_old_service_keeps_the_cpu_and_asks_for_an_update() {
        let sample = interpret(connected(State::Ok));
        assert_eq!(sample.cpu_state, ServiceState::Ok);
        assert_eq!(sample.fps_state, FpsService::ServiceOutdated);
        assert!(sample.cpu.is_some() && sample.processes.as_slice().is_empty());
    }

    #[test]
    fn fps_does_not_depend_on_the_cpu_state() {
        let mut processes = FpsList::default();
        processes.push(ProcessFps {
            pid: 10,
            fps: 60.0,
            avg: None,
            low1: None,
        });
        for (wire, expected) in [
            (FpsState::Ok, FpsService::Ok),
            (FpsState::AccessDenied, FpsService::AccessDenied),
            (FpsState::SessionLimit, FpsService::SessionLimit),
            (FpsState::Failed, FpsService::Error),
        ] {
            let mut reading = connected(State::UnsupportedCpu);
            if let Some(frame) = &mut reading.frame {
                frame.fps = Some(FpsReport {
                    state: wire,
                    processes,
                });
            }
            let sample = interpret(reading);
            assert_eq!(sample.fps_state, expected);
            assert_eq!(sample.cpu_state, ServiceState::UnsupportedCpu);
            assert_eq!(sample.processes.as_slice().len(), 1);
        }
    }
}
