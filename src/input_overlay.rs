//! Loopback-only browser sources for the live input monitor.
use crate::live_input::LiveInput;
use anyhow::Result;
use serde::Serialize;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const SLOTS: &[(&str, &str)] = &[
    ("iidx_1", "IIDX 1"),
    ("iidx_2", "IIDX 2"),
    ("iidx_3", "IIDX 3"),
    ("iidx_4", "IIDX 4"),
    ("iidx_5", "IIDX 5"),
    ("iidx_6", "IIDX 6"),
    ("iidx_7", "IIDX 7"),
    ("iidx_scratch_left", "IIDX SCRATCH ←"),
    ("iidx_scratch_right", "IIDX SCRATCH →"),
    ("iidx_start", "IIDX START"),
    ("sdvx_bt_a", "SDVX BT-A"),
    ("sdvx_bt_b", "SDVX BT-B"),
    ("sdvx_bt_c", "SDVX BT-C"),
    ("sdvx_bt_d", "SDVX BT-D"),
    ("sdvx_fx_l", "SDVX FX-L"),
    ("sdvx_fx_r", "SDVX FX-R"),
    ("sdvx_vol_l_left", "SDVX VOL-L ←"),
    ("sdvx_vol_l_right", "SDVX VOL-L →"),
    ("sdvx_vol_r_left", "SDVX VOL-R ←"),
    ("sdvx_vol_r_right", "SDVX VOL-R →"),
    ("sdvx_start", "SDVX START"),
];

#[derive(Clone, Copy, Default, Serialize)]
struct Totals {
    raw: bool,
    day: Option<u64>,
    lifetime: Option<u64>,
}

pub struct InputOverlay {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    totals: Arc<RwLock<Totals>>,
}

impl InputOverlay {
    pub fn start(input: LiveInput) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:39587")?;
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let totals = Arc::new(RwLock::new(Totals::default()));
        let (done, shared) = (stop.clone(), totals.clone());
        let thread = thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &input, &shared),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            stop,
            thread: Some(thread),
            totals,
        })
    }

    pub fn url(&self) -> String {
        "http://127.0.0.1:39587".into()
    }

    pub fn set_totals(&self, raw: bool, day: Option<u64>, lifetime: Option<u64>) {
        *self.totals.write().unwrap_or_else(|e| e.into_inner()) = Totals { raw, day, lifetime };
    }
}

impl Drop for InputOverlay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    read_request_with_timeout(stream, Duration::from_millis(200))
}

pub(crate) fn read_request_with_timeout(
    stream: &mut TcpStream,
    timeout: Duration,
) -> Option<Vec<u8>> {
    const LIMIT: usize = 8192;
    let deadline = Instant::now() + timeout;
    let mut request = Vec::new();
    let mut chunk = [0; 1024];
    loop {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        if remaining.is_zero() || request.len() >= LIMIT {
            return None;
        }
        stream.set_read_timeout(Some(remaining)).ok()?;
        let size = chunk.len().min(LIMIT - request.len());
        let n = stream.read(&mut chunk[..size]).ok()?;
        if n == 0 {
            return None;
        }
        request.extend_from_slice(&chunk[..n]);
        if request.windows(4).any(|window| window == b"\r\n\r\n") {
            return Some(request);
        }
    }
}

fn serve(mut stream: TcpStream, input: &LiveInput, totals: &RwLock<Totals>) {
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let request = String::from_utf8_lossy(&request);
    let path = request
        .lines()
        .next()
        .and_then(|line| {
            let mut parts = line.split_whitespace();
            (parts.next() == Some("GET"))
                .then(|| parts.next())
                .flatten()
        })
        .unwrap_or("");
    let (status, mime, body) = match path.split('?').next().unwrap_or("") {
        "/" | "/iidx" | "/sdvx" | "/counts" => (
            "200 OK",
            "text/html; charset=utf-8",
            include_str!("input_overlay.html").to_owned(),
        ),
        "/state" => {
            let totals = *totals.read().unwrap_or_else(|e| e.into_inner());
            let snapshot = input.snapshot();
            let day: u64 = snapshot.counts_today.values().sum();
            let lifetime: u64 = snapshot.counts_total.values().sum();
            // Only expose the diagram controls. Physical bindings stay in RhythStats.
            let buttons: Vec<_> = SLOTS
                .iter()
                .map(|&(id, _)| {
                    (
                        id,
                        snapshot.held.get(id).copied().unwrap_or(false),
                        snapshot.counts_total.get(id).copied().unwrap_or(0),
                    )
                })
                .collect();
            let value = serde_json::json!({
                "enabled": snapshot.enabled, "buttons": buttons, "raw": totals.raw,
                "day": if totals.raw { Some(day) } else { totals.day },
                "lifetime": if totals.raw { Some(lifetime) } else { totals.lifetime },
            });
            ("200 OK", "application/json", value.to_string())
        }
        _ => ("404 Not Found", "text/plain", String::new()),
    };
    let header = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n", body.len());
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fragmented_request_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let client = thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(b"GET /sta").unwrap();
            thread::sleep(Duration::from_millis(20));
            stream
                .write_all(b"te HTTP/1.1\r\nHost: localhost\r\n")
                .unwrap();
            thread::sleep(Duration::from_millis(20));
            stream.write_all(b"\r\n").unwrap();
        });
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream).unwrap();
        assert_eq!(request, b"GET /state HTTP/1.1\r\nHost: localhost\r\n\r\n");
        client.join().unwrap();
    }
}
