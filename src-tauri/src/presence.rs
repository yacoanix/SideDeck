//! Which paired devices have a live, authenticated connection right now, and over which
//! listener. Only the editor reads it: nothing here reaches a device.

use crate::state::{AppState, lock, unix_now};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// The listener a connection came in on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// The loopback listener (cable, through `adb reverse`).
    Usb,
    Wifi,
}

/// What a connected device is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Activity {
    /// The panel is running.
    Connected,
    /// Only a `"only":"power"` connection: asleep, waiting for the PC to be unlocked.
    Resting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Connection {
    pub activity: Activity,
    pub transport: Transport,
}

#[derive(Debug)]
struct Open {
    serial: u64,
    device_id: String,
    connection: Connection,
}

#[derive(Debug, Default)]
struct Inner {
    next: u64,
    open: Vec<Open>,
}

/// The open connections, one entry each.
#[derive(Debug, Default)]
pub struct Presence(Mutex<Inner>);

impl Presence {
    fn enter(&self, device_id: &str, connection: Connection) -> u64 {
        let mut inner = lock(&self.0);
        inner.next += 1;
        let serial = inner.next;
        inner.open.push(Open {
            serial,
            device_id: device_id.to_owned(),
            connection,
        });
        serial
    }

    fn leave(&self, serial: u64) {
        lock(&self.0).open.retain(|o| o.serial != serial);
    }

    /// How a device is connected: a running panel wins over a waiting connection, then the
    /// newest one (an old socket may outlive the cable for a while).
    pub fn of(&self, device_id: &str) -> Option<Connection> {
        lock(&self.0)
            .open
            .iter()
            .filter(|o| o.device_id == device_id)
            .max_by_key(|o| (o.connection.activity == Activity::Connected, o.serial))
            .map(|o| o.connection)
    }
}

/// Keeps a connection listed while it lives; dropping it also records when the device was last
/// seen.
pub struct Guard<'a> {
    state: &'a AppState,
    device_id: &'a str,
    transport: Transport,
    serial: u64,
}

impl<'a> Guard<'a> {
    pub fn new(
        state: &'a AppState,
        device_id: &'a str,
        transport: Transport,
        resting: bool,
    ) -> Self {
        let activity = if resting {
            Activity::Resting
        } else {
            Activity::Connected
        };
        let serial = state.presence.enter(
            device_id,
            Connection {
                activity,
                transport,
            },
        );
        lock(&state.devices).seen(device_id, transport, unix_now());
        Self {
            state,
            device_id,
            transport,
            serial,
        }
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.state.presence.leave(self.serial);
        lock(&self.state.devices).seen(self.device_id, self.transport, unix_now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(activity: Activity, transport: Transport) -> Connection {
        Connection {
            activity,
            transport,
        }
    }

    #[test]
    fn a_device_is_present_while_any_connection_is_open() {
        let presence = Presence::default();
        assert_eq!(presence.of("a"), None);
        let resting = connection(Activity::Resting, Transport::Wifi);
        let panel = connection(Activity::Connected, Transport::Usb);
        let first = presence.enter("a", panel);
        let second = presence.enter("a", resting);
        // The running panel wins over a newer waiting connection.
        assert_eq!(presence.of("a"), Some(panel));
        assert_eq!(presence.of("b"), None);
        presence.leave(first);
        assert_eq!(presence.of("a"), Some(resting));
        presence.leave(second);
        assert_eq!(presence.of("a"), None);
    }

    #[test]
    fn the_newest_of_equal_connections_wins() {
        let presence = Presence::default();
        presence.enter("a", connection(Activity::Connected, Transport::Usb));
        presence.enter("a", connection(Activity::Connected, Transport::Wifi));
        assert_eq!(presence.of("a").unwrap().transport, Transport::Wifi);
    }
}
