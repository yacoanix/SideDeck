//! Optional LibreHardwareMonitor source, read from its remote web server
//! (`http://127.0.0.1:<port>/data.json`, enabled in LHM under Options > Remote Web Server).
//!
//! LHM loads its own signed driver, so it can provide what SideDeck cannot read natively
//! (CPU temperature and package power). Only `127.0.0.1` is contacted, redirects are not
//! followed, the response size and time are capped, and the parser never trusts the shape of
//! the JSON. The web server was preferred over WMI (`root\LibreHardwareMonitor`) because it
//! needs no COM apartment and works with every LHM build that ships the server.

use super::{Cpu, Gpu, Partial};
use serde::Deserialize;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Largest response accepted (a big machine produces a few hundred KB).
const MAX_BODY: usize = 4 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const TOTAL_TIMEOUT: Duration = Duration::from_millis(900);
/// Pause after a failed attempt, so LHM not running costs one cheap connect every few seconds.
const RETRY_AFTER: Duration = Duration::from_secs(5);
const MAX_DEPTH: usize = 12;
/// A reading older than this is not used.
const MAX_AGE: Duration = Duration::from_secs(3);

/// Why LHM could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LhmError {
    /// Not running or the web server is off.
    Unavailable,
    /// Not a plain `200 OK`, too large, or unreadable.
    BadResponse,
}

/// Polls LHM with backoff.
pub struct Client {
    port: u16,
    retry_at: Option<Instant>,
}

impl Client {
    pub fn new(port: u16) -> Self {
        Self {
            port,
            retry_at: None,
        }
    }

    /// One reading, or `None` while LHM is unavailable.
    pub fn read(&mut self) -> Option<Partial> {
        if self.retry_at.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let result = fetch(self.port).and_then(|body| parse(&body).ok_or(LhmError::BadResponse));
        match result {
            Ok(partial) => {
                self.retry_at = None;
                Some(partial)
            }
            Err(_) => {
                self.retry_at = Some(Instant::now() + RETRY_AFTER);
                None
            }
        }
    }
}

type Latest = Mutex<Option<(Partial, Instant)>>;

/// The reading, unless it is missing or older than [`MAX_AGE`] at `now`.
fn fresh(latest: Option<&(Partial, Instant)>, now: Instant) -> Option<Partial> {
    latest
        .filter(|(_, at)| now.saturating_duration_since(*at) <= MAX_AGE)
        .map(|(partial, _)| partial.clone())
}

/// A thread that reads LHM when asked, so a slow or missing server never delays the caller.
/// The thread ends when this is dropped, after at most the request it is already making.
struct Poller {
    request: SyncSender<()>,
    latest: Arc<Latest>,
}

impl Poller {
    fn spawn(mut read: impl FnMut() -> Option<Partial> + Send + 'static) -> Self {
        // One pending request at most: a slow server never builds up a queue.
        let (request, requests) = sync_channel(1);
        let latest = Arc::new(Latest::default());
        let slot = Arc::downgrade(&latest);
        let spawned = std::thread::Builder::new()
            .name("sidedeck-lhm".into())
            .spawn(move || {
                while requests.recv().is_ok() && slot.strong_count() > 0 {
                    let reading = read().map(|partial| (partial, Instant::now()));
                    let Some(latest) = slot.upgrade() else {
                        break;
                    };
                    *latest.lock().unwrap_or_else(PoisonError::into_inner) = reading;
                }
            });
        if let Err(e) = spawned {
            eprintln!("sidedeck: cannot start the LibreHardwareMonitor thread: {e}");
        }
        Self { request, latest }
    }

    /// The latest fresh reading, and a request for the next one. Never waits for the server.
    fn take(&self) -> Option<Partial> {
        let latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        let reading = fresh(latest.as_ref(), Instant::now());
        drop(latest);
        // Full means a request is already waiting.
        let _ = self.request.try_send(());
        reading
    }
}

/// The LHM source as the sampler sees it: follows the settings and never blocks.
#[derive(Default)]
pub struct Source {
    poller: Option<(u16, Poller)>,
}

impl Source {
    /// The latest reading from `port`; `None` when disabled or LHM has not answered recently.
    pub fn read(&mut self, enabled: bool, port: u16) -> Option<Partial> {
        if !enabled || self.poller.as_ref().is_some_and(|(p, _)| *p != port) {
            self.poller = None;
        }
        if !enabled {
            return None;
        }
        let (_, poller) = self.poller.get_or_insert_with(|| {
            let mut client = Client::new(port);
            (port, Poller::spawn(move || client.read()))
        });
        poller.take()
    }
}

fn fetch(port: u16) -> Result<Vec<u8>, LhmError> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let deadline = Instant::now() + TOTAL_TIMEOUT;
    let mut stream =
        TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|_| LhmError::Unavailable)?;
    let request = format!(
        "GET /data.json HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\n\
         Connection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|_| LhmError::BadResponse)?;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(LhmError::BadResponse);
        }
        stream
            .set_read_timeout(Some(left))
            .map_err(|_| LhmError::BadResponse)?;
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&chunk[..n]);
                if raw.len() > MAX_BODY + 8 * 1024 {
                    return Err(LhmError::BadResponse);
                }
            }
            Err(_) => return Err(LhmError::BadResponse),
        }
    }
    http_body(&raw)
}

/// Extracts the body of a complete `HTTP/1.x 200` response (identity or chunked encoding).
/// Any other status, including redirects, is an error.
pub fn http_body(raw: &[u8]) -> Result<Vec<u8>, LhmError> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(LhmError::BadResponse)?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| LhmError::BadResponse)?;
    let body = &raw[split + 4..];
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap_or_default();
    let mut parts = status.split(' ');
    let version_ok = parts.next().is_some_and(|v| v.starts_with("HTTP/1."));
    if !version_ok || parts.next() != Some("200") {
        return Err(LhmError::BadResponse);
    }
    let chunked = lines.any(|l| {
        l.split_once(':').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        })
    });
    let body = if chunked {
        dechunk(body)?
    } else {
        body.to_vec()
    };
    (body.len() <= MAX_BODY)
        .then_some(body)
        .ok_or(LhmError::BadResponse)
}

fn dechunk(mut data: &[u8]) -> Result<Vec<u8>, LhmError> {
    let mut out = Vec::new();
    loop {
        let eol = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or(LhmError::BadResponse)?;
        let size_text = std::str::from_utf8(&data[..eol]).map_err(|_| LhmError::BadResponse)?;
        let size_text = size_text.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_text, 16).map_err(|_| LhmError::BadResponse)?;
        data = &data[eol + 2..];
        if size == 0 {
            return Ok(out);
        }
        if size > MAX_BODY || data.len() < size + 2 || out.len() + size > MAX_BODY {
            return Err(LhmError::BadResponse);
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

#[derive(Deserialize, Default)]
struct Node {
    #[serde(rename = "Text", default)]
    text: String,
    #[serde(rename = "Value", default)]
    value: Option<String>,
    #[serde(rename = "Children", default)]
    children: Vec<Node>,
}

impl Node {
    fn is_sensor(&self) -> bool {
        self.value.is_some() && self.children.is_empty()
    }

    fn is_category(&self) -> bool {
        !self.children.is_empty() && self.children.iter().all(Node::is_sensor)
    }
}

/// A sensor found under `hardware > category`.
struct Sensor<'a> {
    category: &'a str,
    name: &'a str,
    value: f32,
    unit: &'a str,
}

struct Hardware<'a> {
    name: &'a str,
    sensors: Vec<Sensor<'a>>,
}

impl Hardware<'_> {
    fn find(&self, category: &str, name: &str) -> Option<&Sensor<'_>> {
        self.sensors
            .iter()
            .find(|s| s.category == category && s.name == name)
    }

    fn first_of(&self, category: &str, names: &[&str]) -> Option<f32> {
        names
            .iter()
            .find_map(|n| self.find(category, n))
            .map(|s| s.value)
    }

    fn is_gpu(&self) -> bool {
        self.sensors.iter().any(|s| s.name.starts_with("GPU "))
    }

    fn is_cpu(&self) -> bool {
        self.sensors.iter().any(|s| s.name.starts_with("CPU "))
    }

    /// Memory sensor converted to MB from its own unit.
    fn memory_mb(&self, name: &str) -> Option<f32> {
        let s = self
            .sensors
            .iter()
            .find(|s| s.name == name && matches!(s.category, "Data" | "SmallData"))?;
        let factor = match s.unit {
            "B" => 1.0 / (1024.0 * 1024.0),
            "KB" => 1.0 / 1024.0,
            "MB" => 1.0,
            "GB" => 1024.0,
            "TB" => 1024.0 * 1024.0,
            _ => return None,
        };
        Some(s.value * factor)
    }
}

fn collect<'a>(node: &'a Node, depth: usize, out: &mut Vec<Hardware<'a>>) {
    if depth > MAX_DEPTH || out.len() > 256 {
        return;
    }
    let categories: Vec<&Node> = node.children.iter().filter(|c| c.is_category()).collect();
    if !categories.is_empty() {
        let mut sensors = Vec::new();
        for category in categories {
            for leaf in &category.children {
                let (value, unit) = leaf
                    .value
                    .as_deref()
                    .and_then(parse_value)
                    .unwrap_or((f32::NAN, ""));
                if value.is_finite() {
                    sensors.push(Sensor {
                        category: &category.text,
                        name: &leaf.text,
                        value,
                        unit,
                    });
                }
            }
        }
        out.push(Hardware {
            name: &node.text,
            sensors,
        });
    }
    for child in &node.children {
        if !child.is_category() {
            collect(child, depth + 1, out);
        }
    }
}

/// Parses `"45.5 °C"`, `"1,5 GB"`, `"1 234,5 MHz"` into a number and its unit. Returns `None`
/// for `"No Value"`, NaN and anything else that is not a finite number.
pub fn parse_value(text: &str) -> Option<(f32, &str)> {
    let text = text.trim();
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | ' ')))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let number: String = number.chars().filter(|c| *c != ' ').collect();
    // Locale: the last separator is the decimal one, the other kind groups thousands.
    let normalized = match (number.rfind('.'), number.rfind(',')) {
        (Some(dot), Some(comma)) if comma > dot => number.replace('.', "").replace(',', "."),
        (Some(_), Some(_)) => number.replace(',', ""),
        (None, Some(_)) => number.replace(',', "."),
        _ => number,
    };
    let value: f32 = normalized.parse().ok()?;
    value.is_finite().then_some((value, unit.trim()))
}

fn gpu_from(hw: &Hardware) -> Gpu {
    let fan_pct = hw.first_of("Controls", &["GPU Fan", "GPU Fan 1"]);
    Gpu {
        name: Some(hw.name.trim().to_owned()).filter(|n| !n.is_empty()),
        temp: hw.first_of("Temperatures", &["GPU Core"]),
        load: hw.first_of("Load", &["GPU Core"]),
        core_clock: hw.first_of("Clocks", &["GPU Core"]),
        mem_clock: hw.first_of("Clocks", &["GPU Memory"]),
        power: hw.first_of("Powers", &["GPU Package", "GPU Power", "GPU Core"]),
        vram_used: hw.memory_mb("GPU Memory Used"),
        vram_total: hw.memory_mb("GPU Memory Total"),
        fan_pct,
        fan_rpm: hw.first_of("Fans", &["GPU Fan", "GPU Fan 1"]),
        ..Gpu::default()
    }
}

fn cpu_from(hw: &Hardware) -> Cpu {
    Cpu {
        temp: hw.first_of(
            "Temperatures",
            &[
                "CPU Package",
                "Core (Tctl/Tdie)",
                "CPU Tctl/Tdie",
                "Core Max",
            ],
        ),
        load: hw.first_of("Load", &["CPU Total"]),
        power: hw.first_of("Powers", &["CPU Package"]),
        ..Cpu::default()
    }
}

/// Reads GPU and CPU values out of the `data.json` body. `None` when the JSON is not a sensor
/// tree at all. Of several GPUs the one with the most memory wins (the discrete card).
pub fn parse(body: &[u8]) -> Option<Partial> {
    let root: Node = serde_json::from_slice(body).ok()?;
    let mut hardware = Vec::new();
    collect(&root, 0, &mut hardware);
    let gpu = hardware
        .iter()
        .filter(|h| h.is_gpu())
        .max_by(|a, b| {
            let mem = |h: &Hardware| h.memory_mb("GPU Memory Total").unwrap_or(0.0);
            mem(a).total_cmp(&mem(b))
        })
        .map(gpu_from)
        .unwrap_or_default();
    let cpu = hardware
        .iter()
        .find(|h| h.is_cpu() && !h.is_gpu())
        .map(cpu_from)
        .unwrap_or_default();
    Some(Partial { gpu, cpu })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"{
      "id": 0, "Text": "Sensor", "Min": "Min", "Value": "Value", "Max": "Max", "ImageURL": "",
      "Children": [{
        "id": 1, "Text": "DESKTOP", "Value": "", "ImageURL": "images_icon/computer.png",
        "Children": [
          {"id": 2, "Text": "AMD Ryzen 7 5800X", "ImageURL": "images_icon/cpu.png", "Children": [
            {"id": 3, "Text": "Load", "Children": [
              {"id": 4, "Text": "CPU Total", "Value": "6,5 %", "Min": "1 %", "Max": "90 %", "Children": []},
              {"id": 5, "Text": "CPU Core #1", "Value": "10,0 %", "Children": []}]},
            {"id": 6, "Text": "Temperatures", "Children": [
              {"id": 7, "Text": "Core (Tctl/Tdie)", "Value": "58.5 \u00b0C", "Children": []},
              {"id": 8, "Text": "CPU Package", "Value": "61.0 \u00b0C", "Children": []}]},
            {"id": 9, "Text": "Powers", "Children": [
              {"id": 10, "Text": "CPU Package", "Value": "47.2 W", "Children": []}]}]},
          {"id": 11, "Text": "NVIDIA GeForce RTX 3080", "ImageURL": "images_icon/nvidia.png", "Children": [
            {"id": 12, "Text": "Temperatures", "Children": [
              {"id": 13, "Text": "GPU Core", "Value": "45.0 \u00b0C", "Children": []}]},
            {"id": 14, "Text": "Fans", "Children": [
              {"id": 15, "Text": "GPU Fan", "Value": "1001 RPM", "Children": []}]},
            {"id": 16, "Text": "Controls", "Children": [
              {"id": 17, "Text": "GPU Fan", "Value": "53.0 %", "Children": []}]},
            {"id": 18, "Text": "Clocks", "Children": [
              {"id": 19, "Text": "GPU Core", "Value": "210.0 MHz", "Children": []},
              {"id": 20, "Text": "GPU Memory", "Value": "405.0 MHz", "Children": []}]},
            {"id": 21, "Text": "Powers", "Children": [
              {"id": 22, "Text": "GPU Package", "Value": "38.5 W", "Children": []}]},
            {"id": 23, "Text": "Load", "Children": [
              {"id": 24, "Text": "GPU Core", "Value": "12.0 %", "Children": []}]},
            {"id": 25, "Text": "SmallData", "Children": [
              {"id": 26, "Text": "GPU Memory Used", "Value": "2579.0 MB", "Children": []},
              {"id": 27, "Text": "GPU Memory Total", "Value": "10240.0 MB", "Children": []}]}]},
          {"id": 30, "Text": "Intel UHD Graphics", "ImageURL": "images_icon/intel.png", "Children": [
            {"id": 31, "Text": "Temperatures", "Children": [
              {"id": 32, "Text": "GPU Core", "Value": "40.0 \u00b0C", "Children": []}]}]}
        ]}]}"#;

    fn reading(temp: f32) -> Partial {
        Partial {
            cpu: Cpu {
                temp: Some(temp),
                ..Cpu::default()
            },
            ..Partial::default()
        }
    }

    /// Answers every request with a CPU temperature of `temp`.
    fn serve(temp: u8) -> u16 {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let _ = stream.read(&mut [0u8; 1024]);
                let body = format!(
                    r#"{{"Children":[{{"Text":"cpu","Children":[{{"Text":"Temperatures",
                    "Children":[{{"Text":"CPU Package","Value":"{temp} C","Children":[]}}]}}]}}]}}"#
                );
                let _ = write!(stream, "HTTP/1.1 200 OK\r\n\r\n{body}");
            }
        });
        port
    }

    fn wait_for(mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_server_that_never_answers_does_not_delay_the_caller() {
        // Connections are accepted by the backlog and never answered.
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut source = Source::default();
        let started = Instant::now();
        for _ in 0..20 {
            assert_eq!(source.read(true, port), None);
        }
        assert!(
            started.elapsed() < CONNECT_TIMEOUT,
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_port_change_and_disable_and_enable_follow_the_settings() {
        let (first, second) = (serve(41), serve(52));
        let mut source = Source::default();
        let temp = |p: Option<Partial>| p.and_then(|p| p.cpu.temp);
        wait_for(|| temp(source.read(true, first)) == Some(41.0));
        // The old port's value is not carried over.
        assert_eq!(source.read(true, second), None);
        wait_for(|| temp(source.read(true, second)) == Some(52.0));
        assert_eq!(source.read(false, second), None);
        assert!(source.poller.is_none());
        assert_eq!(source.read(true, second), None);
        wait_for(|| temp(source.read(true, second)) == Some(52.0));
    }

    #[test]
    fn requests_do_not_pile_up_and_the_thread_ends_with_the_poller() {
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let alive = Arc::new(());
        let calls = Arc::new(Mutex::new(0));
        let (held, count) = (alive.clone(), calls.clone());
        let poller = Poller::spawn(move || {
            let _held = &held;
            *count.lock().unwrap() += 1;
            let _ = gate.recv();
            Some(reading(50.0))
        });
        poller.take();
        wait_for(|| *calls.lock().unwrap() == 1);
        for _ in 0..10 {
            assert_eq!(poller.take(), None);
        }
        drop(poller);
        release.send(()).unwrap();
        wait_for(|| Arc::strong_count(&alive) == 1);
        assert_eq!(*calls.lock().unwrap(), 1);
    }

    #[test]
    fn readings_expire() {
        let at = Instant::now();
        let latest = (reading(50.0), at);
        assert_eq!(fresh(Some(&latest), at + MAX_AGE), Some(reading(50.0)));
        let late = at + MAX_AGE + Duration::from_millis(1);
        assert_eq!(fresh(Some(&latest), late), None);
        assert_eq!(fresh(None, at), None);
    }

    #[test]
    fn parses_cpu_package_values() {
        let p = parse(FIXTURE.as_bytes()).unwrap();
        assert_eq!(p.cpu.temp, Some(61.0));
        assert_eq!(p.cpu.power, Some(47.2));
        assert_eq!(p.cpu.load, Some(6.5));
        assert_eq!(p.cpu.clock, None);
    }

    #[test]
    fn picks_the_gpu_with_most_memory_and_reads_every_field() {
        let g = parse(FIXTURE.as_bytes()).unwrap().gpu;
        assert_eq!(g.name.as_deref(), Some("NVIDIA GeForce RTX 3080"));
        assert_eq!(g.temp, Some(45.0));
        assert_eq!(g.load, Some(12.0));
        assert_eq!(g.core_clock, Some(210.0));
        assert_eq!(g.mem_clock, Some(405.0));
        assert_eq!(g.power, Some(38.5));
        assert_eq!(g.fan_rpm, Some(1001.0));
        assert_eq!(g.fan_pct, Some(53.0));
        assert_eq!(g.vram_used, Some(2579.0));
        assert_eq!(g.vram_total, Some(10240.0));
    }

    #[test]
    fn tolerates_garbage_and_empty_trees() {
        assert!(parse(b"not json").is_none());
        assert!(parse(br#"{"Text":"Sensor","Children":[]}"#).is_some());
        let p = parse(br#"{"Children":[{"Text":"x","Children":[{"Text":"Load","Children":[{"Text":"CPU Total","Value":"No Value","Children":[]}]}]}]}"#).unwrap();
        assert_eq!(p.cpu, Cpu::default());
    }

    #[test]
    fn values_follow_any_locale() {
        assert_eq!(parse_value("45.5 \u{b0}C"), Some((45.5, "\u{b0}C")));
        assert_eq!(parse_value("6,5 %"), Some((6.5, "%")));
        assert_eq!(parse_value("1.234,5 MHz"), Some((1234.5, "MHz")));
        assert_eq!(parse_value("1,234.5 MHz"), Some((1234.5, "MHz")));
        assert_eq!(parse_value("8 GB"), Some((8.0, "GB")));
        assert_eq!(parse_value("No Value"), None);
        assert_eq!(parse_value("NaN"), None);
        assert_eq!(parse_value(""), None);
    }

    #[test]
    fn memory_in_gb_is_converted_to_mb() {
        let json = br#"{"Children":[{"Text":"GPU","Children":[{"Text":"Data","Children":[
            {"Text":"GPU Memory Total","Value":"8.0 GB","Children":[]}]}]}]}"#;
        assert_eq!(parse(json).unwrap().gpu.vram_total, Some(8192.0));
    }

    #[test]
    fn http_accepts_only_plain_200() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(http_body(ok).unwrap(), b"{}");
        let redirect = b"HTTP/1.1 302 Found\r\nLocation: http://evil/\r\n\r\n";
        assert_eq!(http_body(redirect), Err(LhmError::BadResponse));
        assert_eq!(http_body(b"garbage"), Err(LhmError::BadResponse));
        assert_eq!(
            http_body(b"HTTP/1.1 404 Not Found\r\n\r\n"),
            Err(LhmError::BadResponse)
        );
    }

    #[test]
    fn http_decodes_chunked_bodies() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n3;ext=1\r\n\":1\r\n1\r\n}\r\n0\r\n\r\n";
        assert_eq!(http_body(raw).unwrap(), br#"{"a":1}"#);
        let truncated = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10\r\nshort";
        assert_eq!(http_body(truncated), Err(LhmError::BadResponse));
    }
}
