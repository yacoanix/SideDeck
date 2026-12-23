//! The real pipe under a unique test name, without elevation. The test user takes the place of
//! SYSTEM in the security descriptor.

use sidedeck_sensors_ipc::{
    Client, Frame, Link, Server, ServerOptions, ServiceProcess, State, unix_ms,
};
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU32 = AtomicU32::new(0);

fn options() -> ServerOptions {
    let unique = NEXT.fetch_add(1, Ordering::SeqCst);
    ServerOptions {
        name: format!(
            r"\\.\pipe\SideDeck.Test.{}.{unique}.{}",
            std::process::id(),
            unix_ms()
        ),
        // Everyone (WD) stands in for the service account, which may create instances.
        sddl: "D:P(A;;GA;;;SY)(A;;GA;;;WD)".into(),
        instances: 2,
        write_timeout: Duration::from_millis(300),
    }
}

fn frame(temp: f32) -> Frame {
    Frame {
        state: State::Ok,
        temp: Some(temp),
        power: Some(65.0),
        timestamp_ms: unix_ms(),
    }
}

fn own_process() -> ServiceProcess {
    ServiceProcess::Running(std::process::id())
}

fn until(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn receive(server: &Server, client: &mut Client, temp: f32) {
    until(|| {
        server.publish(&frame(temp));
        client.poll(unix_ms()).frame.and_then(|f| f.temp) == Some(temp)
    });
}

#[test]
fn delivers_frames_and_survives_disconnects() {
    let options = options();
    let server = Server::start(&options).unwrap();
    for round in 0..3 {
        let mut client = Client::new(&options.name, own_process);
        client.poll(unix_ms());
        receive(&server, &mut client, 40.0 + round as f32);
        drop(client);
        until(|| {
            server.publish(&frame(1.0));
            server.clients() == 0
        });
    }
}

#[test]
fn clients_cannot_write() {
    let options = options();
    let _server = Server::start(&options).unwrap();
    assert!(OpenOptions::new().write(true).open(&options.name).is_err());
    assert!(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&options.name)
            .is_err()
    );
    let mut reader = OpenOptions::new().read(true).open(&options.name).unwrap();
    assert!(reader.write_all(&[0xFF; 4096]).is_err());
}

#[test]
fn a_client_that_does_not_read_is_dropped_and_blocks_nobody() {
    let options = options();
    let server = Server::start(&options).unwrap();
    let mut slow = OpenOptions::new().read(true).open(&options.name).unwrap();
    let mut good = Client::new(&options.name, own_process);
    good.poll(unix_ms());
    until(|| server.clients() == 2);

    let started = Instant::now();
    until(|| {
        server.publish(&frame(50.0));
        good.poll(unix_ms());
        server.clients() == 1
    });
    assert!(started.elapsed() < Duration::from_secs(4));
    receive(&server, &mut good, 51.0);
    // What was buffered is still readable, then the pipe is closed.
    let mut rest = Vec::new();
    let _ = slow.read_to_end(&mut rest);
    assert!(rest.len() <= 4096);
}

#[test]
fn instances_are_limited_and_the_name_cannot_be_taken_twice() {
    let options = options();
    let _server = Server::start(&options).unwrap();
    assert!(Server::start(&options).is_err());
    let open = || OpenOptions::new().read(true).open(&options.name);
    let (first, second) = (open().unwrap(), open().unwrap());
    assert!(open().is_err());
    drop((first, second));
}

#[test]
fn interactive_read_access_cannot_create_instances() {
    // Without an ACE for the creator, the service descriptor lets this non-SYSTEM user create the
    // first instance only.
    let mut options = options();
    options.sddl = ServerOptions::SERVICE_SDDL.into();
    assert!(Server::start(&options).is_err());
    options.instances = 1;
    assert!(Server::start(&options).is_ok());
}

#[test]
fn a_pipe_served_by_another_process_is_rejected() {
    let options = options();
    let server = Server::start(&options).unwrap();
    let mut client = Client::new(&options.name, || {
        ServiceProcess::Running(std::process::id().wrapping_add(4))
    });
    server.publish(&frame(40.0));
    let reading = client.poll(unix_ms());
    assert_eq!((reading.link, reading.frame), (Link::Untrusted, None));
}

#[test]
fn service_states_are_reported_without_opening_the_pipe() {
    for (process, link) in [
        (ServiceProcess::NotInstalled, Link::NotInstalled),
        (ServiceProcess::Stopped, Link::Stopped),
    ] {
        let mut client = Client::new(&options().name, move || process);
        assert_eq!(client.poll(unix_ms()).link, link);
    }
}

#[test]
fn stale_frames_are_not_used() {
    let options = options();
    let server = Server::start(&options).unwrap();
    let mut client = Client::new(&options.name, own_process);
    client.poll(unix_ms());
    receive(&server, &mut client, 42.0);
    let later = unix_ms() + 60_000;
    assert_eq!(client.poll(later).link, Link::Waiting);
}

#[test]
fn stopping_the_server_ends_promptly_with_a_stuck_client() {
    let options = options();
    let server = Server::start(&options).unwrap();
    let _stuck = OpenOptions::new().read(true).open(&options.name).unwrap();
    until(|| server.clients() == 1);
    for _ in 0..40 {
        server.publish(&frame(40.0));
        std::thread::sleep(Duration::from_millis(2));
    }
    let started = Instant::now();
    drop(server);
    assert!(started.elapsed() < Duration::from_secs(2));
}
