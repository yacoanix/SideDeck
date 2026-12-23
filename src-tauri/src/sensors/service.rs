//! CPU temperature and package power from the SideDeck sensor service (`sidedeck-sensors.exe`),
//! read over its one-way pipe. The app never installs, starts or elevates anything.

use super::{Cpu, Gpu, Partial};
use serde::Serialize;
use sidedeck_sensors_ipc::{Client, Link, Reading, State, unix_ms};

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
    Ok,
}

fn interpret(reading: Reading) -> (ServiceState, Option<Partial>) {
    let frame = match (reading.link, reading.frame) {
        (Link::Connected, Some(frame)) => frame,
        (Link::NotInstalled, _) => return (ServiceState::NotInstalled, None),
        (Link::Stopped, _) => return (ServiceState::Stopped, None),
        (Link::Untrusted, _) => return (ServiceState::Untrusted, None),
        _ => return (ServiceState::Waiting, None),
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
    (state, partial)
}

#[derive(Default)]
pub struct Source {
    client: Client,
}

impl Source {
    pub fn read(&mut self) -> (ServiceState, Option<Partial>) {
        interpret(self.client.poll(unix_ms()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sidedeck_sensors_ipc::Frame;

    fn connected(state: State) -> Reading {
        Reading {
            link: Link::Connected,
            frame: Some(Frame {
                state,
                temp: Some(55.0),
                power: Some(65.0),
                timestamp_ms: 0,
            }),
        }
    }

    #[test]
    fn only_an_ok_frame_provides_values() {
        let (state, partial) = interpret(connected(State::Ok));
        let cpu = partial.unwrap().cpu;
        assert_eq!(state, ServiceState::Ok);
        assert_eq!((cpu.temp, cpu.power), (Some(55.0), Some(65.0)));
        for (wire, expected) in [
            (State::PawnIoMissing, ServiceState::PawnIoMissing),
            (State::UnsupportedCpu, ServiceState::UnsupportedCpu),
            (State::DriverError, ServiceState::DriverError),
        ] {
            assert_eq!(interpret(connected(wire)), (expected, None));
        }
    }

    #[test]
    fn link_states_map_to_service_states() {
        for (link, expected) in [
            (Link::NotInstalled, ServiceState::NotInstalled),
            (Link::Stopped, ServiceState::Stopped),
            (Link::Waiting, ServiceState::Waiting),
            (Link::Untrusted, ServiceState::Untrusted),
        ] {
            let reading = Reading { link, frame: None };
            assert_eq!(interpret(reading), (expected, None));
        }
    }
}
