use crate::model::Source;
use serde_json::Value;
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub scene: String,
    pub title: String,
    pub artist: String,
    pub sha256: String,
    pub md5: String,
    pub option: String,
    pub option_2p: String,
    pub random_placement: String,
    pub random_placement_2p: String,
}

impl Live {
    pub fn from_event(event: &Value) -> Option<Self> {
        let field = |key: &str| event[key].as_str().unwrap_or_default().to_owned();
        let mut scene = field("scene");
        if scene.is_empty() && event["event"] == "song_select" {
            scene = "select".into();
        }
        if !matches!(scene.as_str(), "play" | "result" | "select") {
            return None;
        }
        Some(Self {
            scene,
            title: field("title"),
            artist: field("artist"),
            sha256: field("sha256").to_ascii_lowercase(),
            md5: field("md5").to_ascii_lowercase(),
            option: field("option"),
            option_2p: field("option2P"),
            random_placement: field("randomPlacement"),
            random_placement_2p: field("randomPlacement2P"),
        })
    }
}

fn normalize(value: Value) -> Value {
    match value {
        Value::Object(mut fields)
            if fields.len() == 2
                && fields.contains_key("class")
                && fields.contains_key("value") =>
        {
            normalize(fields.remove("value").unwrap())
        }
        Value::Object(fields) => {
            Value::Object(fields.into_iter().map(|(k, v)| (k, normalize(v))).collect())
        }
        Value::Array(values) => Value::Array(values.into_iter().map(normalize).collect()),
        other => other,
    }
}

fn parse(line: &[u8], source: Source) -> Option<Value> {
    let mut value = normalize(serde_json::from_slice(line).ok()?);
    let fields = value.as_object_mut()?;
    let accepted = match (source, fields.get("source")) {
        (Source::Beatoraja, None | Some(Value::Null)) => true,
        (Source::Beatoraja, Some(v)) => {
            matches!(v.as_str(), Some("beatoraja" | "lr2oraja-endlessdream"))
        }
        (Source::Bmz, Some(v)) => v == "bmz-player",
        _ => false,
    };
    if !accepted {
        return None;
    }
    fields.insert(
        "rhythstats_received_ms".into(),
        chrono::Utc::now().timestamp_millis().into(),
    );
    Some(value)
}

pub struct Pipe {
    pub selection: crate::oraja_selection::Listener,
    pub events: Receiver<Value>,
    stop: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Pipe {
    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
    #[cfg(windows)]
    pub fn open(source: Source) -> std::io::Result<Self> {
        Self::open_named(source, r"\\.\pipe\oraja_helper")
    }
    #[cfg(windows)]
    fn open_named(source: Source, name: &str) -> std::io::Result<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows::{
            core::HSTRING,
            Win32::{
                Foundation::{
                    ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, WAIT_TIMEOUT,
                },
                Storage::FileSystem::{
                    ReadFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
                    PIPE_ACCESS_INBOUND,
                },
                System::{Pipes::*, IO::*},
            },
        };
        // One outstanding operation at a time, so the pipe handle itself signals completion.
        fn finish(
            handle: HANDLE,
            op: &OVERLAPPED,
            result: windows::core::Result<()>,
            stop: &Receiver<()>,
        ) -> windows::core::Result<u32> {
            if let Err(e) = result {
                if e.code() != ERROR_IO_PENDING.to_hresult() {
                    return Err(e);
                }
            }
            let mut count = 0;
            loop {
                let result = unsafe { GetOverlappedResultEx(handle, op, &mut count, 50, false) };
                match result {
                    Ok(()) => return Ok(count),
                    Err(e) if e.code() == windows::core::HRESULT::from_win32(WAIT_TIMEOUT.0) => {
                        if matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                            continue;
                        }
                        // Buffers and OVERLAPPED must outlive cancellation.
                        unsafe {
                            let _ = CancelIoEx(handle, Some(op));
                            let _ = GetOverlappedResult(handle, op, &mut count, true);
                        }
                        return Err(e);
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        let handle = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(name),
                PIPE_ACCESS_INBOUND | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                65536,
                0,
                None,
            )
        };
        if handle.is_invalid() {
            return Err(std::io::Error::last_os_error());
        }
        let file = unsafe { std::fs::File::from_raw_handle(handle.0) };
        let (output, events) = mpsc::sync_channel(256);
        let (stop, shutdown) = mpsc::channel();
        let selection = crate::oraja_selection::Listener::default();
        let listener = selection.clone();
        let thread = std::thread::spawn(move || {
            let handle = HANDLE(file.as_raw_handle());
            let mut chunk = [0; 8192];
            let stopping = || !matches!(shutdown.try_recv(), Err(mpsc::TryRecvError::Empty));
            while !stopping() {
                let mut op = OVERLAPPED::default();
                let result = unsafe { ConnectNamedPipe(handle, Some(&mut op)) };
                if !result.as_ref().is_err_and(|e| {
                    e.code() == ERROR_PIPE_CONNECTED.to_hresult()
                        || e.code() == ERROR_NO_DATA.to_hresult()
                }) && finish(handle, &op, result, &shutdown).is_err()
                {
                    break;
                }
                let mut buffer = Vec::new();
                while !stopping() {
                    let mut op = OVERLAPPED::default();
                    let result = unsafe { ReadFile(handle, Some(&mut chunk), None, Some(&mut op)) };
                    let n = finish(handle, &op, result, &shutdown).unwrap_or(0) as usize;
                    if n == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                    if buffer.len() > 1024 * 1024 {
                        buffer.clear();
                        break;
                    }
                    while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                        let line: Vec<_> = buffer.drain(..=end).collect();
                        if let Some(event) = parse(&line, source) {
                            listener.event(&event);
                            if output.send(event).is_err() {
                                return;
                            }
                        }
                    }
                }
                if let Some(event) = parse(&buffer, source) {
                    listener.event(&event);
                    if output.send(event).is_err() {
                        return;
                    }
                }
                let _ = unsafe { DisconnectNamedPipe(handle) };
            }
        });
        Ok(Self {
            selection,
            events,
            stop,
            thread: Some(thread),
        })
    }
    #[cfg(unix)]
    pub fn open(source: Source) -> std::io::Result<Self> {
        let path = std::env::var_os("RHYTHSTATS_ORAJA_SOCKET")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("oraja_helper.sock"));
        Self::open_unix(source, &path)
    }

    #[cfg(unix)]
    fn open_unix(source: Source, path: &std::path::Path) -> std::io::Result<Self> {
        use std::{
            io::Read,
            os::unix::{
                fs::{MetadataExt, PermissionsExt},
                net::UnixListener,
            },
            time::Duration,
        };
        // Never remove a pre-existing endpoint: it may belong to another instance.
        let socket = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        let metadata = std::fs::symlink_metadata(path)?;
        let identity = (metadata.dev(), metadata.ino());
        let path = path.to_owned();
        socket.set_nonblocking(true)?;
        let (output, events) = mpsc::sync_channel(256);
        let (stop, shutdown) = mpsc::channel();
        let selection = crate::oraja_selection::Listener::default();
        let listener = selection.clone();
        let thread = std::thread::spawn(move || {
            let stopping = || !matches!(shutdown.try_recv(), Err(mpsc::TryRecvError::Empty));
            'server: while !stopping() {
                let (mut stream, _) = match socket.accept() {
                    Ok(connection) => connection,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    Err(_) => break,
                };
                // Accepted sockets inherit the listener's nonblocking mode on
                // macOS but not Linux. Use the same read loop on both.
                if stream.set_nonblocking(true).is_err() {
                    continue;
                }
                let mut buffer = Vec::new();
                let mut chunk = [0; 8192];
                while !stopping() {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(10));
                            continue;
                        }
                        Err(_) => break,
                    }
                    if buffer.len() > 1024 * 1024 {
                        buffer.clear();
                        break;
                    }
                    while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
                        let line: Vec<_> = buffer.drain(..=end).collect();
                        if let Some(event) = parse(&line, source) {
                            listener.event(&event);
                            if output.send(event).is_err() {
                                break 'server;
                            }
                        }
                    }
                }
                if let Some(event) = parse(&buffer, source) {
                    listener.event(&event);
                    if output.send(event).is_err() {
                        break;
                    }
                }
            }
            if std::fs::symlink_metadata(&path).is_ok_and(|m| (m.dev(), m.ino()) == identity) {
                let _ = std::fs::remove_file(path);
            }
        });
        Ok(Self {
            selection,
            events,
            stop,
            thread: Some(thread),
        })
    }

    #[cfg(not(any(windows, unix)))]
    pub fn open(_: Source) -> std::io::Result<Self> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        drop(std::mem::replace(&mut self.stop, mpsc::channel().0));
        // Release a sender blocked on a full queue before joining.
        drop(std::mem::replace(&mut self.events, mpsc::channel().1));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn unix_socket_receives_clients_and_releases_endpoint() {
        use std::{io::Write, os::unix::net::UnixStream, time::Duration};
        let path =
            std::env::temp_dir().join(format!("rhythstats-oraja-test-{}.sock", std::process::id()));
        let server = Pipe::open_unix(Source::Bmz, &path).unwrap();
        for sequence in 0..4 {
            let mut writer = UnixStream::connect(&path).unwrap();
            writeln!(writer, "{}", serde_json::json!({"source":"bmz-player","scene":"play","title":sequence.to_string()})).unwrap();
            // Exercise both a short-lived Linux sender and a connected
            // player. On macOS keep the peer until the receiver has read
            // the message instead of racing close against accept.
            #[cfg(target_os = "linux")]
            if sequence % 2 == 0 {
                drop(writer);
            }
            assert_eq!(
                server.events.recv_timeout(Duration::from_secs(3)).unwrap()["title"],
                sequence.to_string()
            );
        }
        drop(server);
        assert!(!path.exists());
        let _again = Pipe::open_unix(Source::Bmz, &path).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn receives_short_lived_clients_and_releases_endpoint() {
        use std::{
            fs::OpenOptions,
            io::Write,
            thread,
            time::{Duration, Instant},
        };
        let name = format!(r"\\.\pipe\rhythstats-oraja-test-{}", std::process::id());
        let server = Pipe::open_named(Source::Bmz, &name).unwrap();
        for sequence in 0..32 {
            let title = format!("song {sequence}");
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut writer = loop {
                match OpenOptions::new().write(true).open(&name) {
                    Ok(file) => break file,
                    Err(e) if Instant::now() >= deadline => panic!("{e}"),
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            };
            writeln!(
                writer,
                "{}",
                serde_json::json!({"source":"bmz-player","scene":"play","title":title})
            )
            .unwrap();
            drop(writer);
            let event = server.events.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(event["title"], title);
        }
        drop(server);
        let _again = Pipe::open_named(Source::Beatoraja, &name).unwrap();
    }
    #[test]
    fn routes_typed_events_to_selected_player() {
        let event = br#"{"scene":{"class":"string","value":"play"},"title":"ABC","randomPlacement":"7654321"}"#;
        let data = parse(event, Source::Beatoraja).unwrap();
        let live = Live::from_event(&data).unwrap();
        assert_eq!(live.title, "ABC");
        assert_eq!(live.random_placement, "7654321");
        assert!(parse(event, Source::Bmz).is_none());
        let event = br#"{"source":"bmz-player","scene":"result"}"#;
        assert!(parse(event, Source::Bmz).is_some());
        assert!(parse(event, Source::Beatoraja).is_none());
    }
}
