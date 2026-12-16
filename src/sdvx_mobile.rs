//! Read-only SDVX viewer for a phone on the local network.
use crate::{
    model::{japan_time, today, Kind, Play, Source},
    sdvx_reports,
};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Default)]
struct Snapshot {
    page: String,
    images: Vec<PathBuf>,
}
#[derive(Default)]
pub struct Mobile {
    bind: String,
    snapshot: Arc<RwLock<Snapshot>>,
    plays: Option<Arc<[Play]>>,
    screenshot_dir: Option<PathBuf>,
    app_dir: Option<PathBuf>,
    refreshed: Option<Instant>,
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
}
impl Mobile {
    /// Use an empty bind to disable. Paths are directories, not user-supplied HTTP paths.
    pub fn update(
        &mut self,
        bind: &str,
        plays: &Arc<[Play]>,
        screenshots: Option<&Path>,
        app_dir: Option<&Path>,
    ) -> Result<()> {
        let bind = bind.trim();
        if bind.is_empty() {
            self.shutdown();
            self.plays = None;
            return Ok(());
        }
        if self.bind != bind {
            // Never leave the old listener exposed after a configuration change, even on error.
            self.shutdown();
            let listener =
                TcpListener::bind(bind).with_context(|| format!("mobile viewer bind {bind}"))?;
            let loopback = listener.local_addr()?.ip().is_loopback();
            let authorization = mobile_authorization(loopback, std::env::var("RHYTHSTATS_MOBILE_TOKEN").ok().as_deref())?;
            listener.set_nonblocking(true)?;
            let stop = Arc::new(AtomicBool::new(false));
            let (done, snapshot) = (stop.clone(), self.snapshot.clone());
            self.thread = Some(thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => serve(stream, &snapshot, authorization.as_deref()),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(50))
                        }
                        Err(_) => break,
                    }
                }
            }));
            self.stop = Some(stop);
            self.bind = bind.to_owned();
            self.refreshed = None;
        }
        if self
            .plays
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, plays))
            || self.screenshot_dir.as_deref() != screenshots
            || self.app_dir.as_deref() != app_dir
            || self
                .refreshed
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            let images = image_paths(screenshots, app_dir);
            let page = render(plays, &images);
            *self.snapshot.write().unwrap_or_else(|e| e.into_inner()) = Snapshot { page, images };
            self.plays = Some(plays.clone());
            self.screenshot_dir = screenshots.map(Path::to_path_buf);
            self.app_dir = app_dir.map(Path::to_path_buf);
            self.refreshed = Some(Instant::now());
        }
        Ok(())
    }
    fn shutdown(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::Relaxed);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.bind.clear();
    }
}
impl Drop for Mobile {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn safe_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() || meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    true
}
fn image_paths(screenshots: Option<&Path>, app_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = screenshots.filter(|p| !p.as_os_str().is_empty()) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    ["png", "jpg", "jpeg"]
                        .iter()
                        .any(|v| e.eq_ignore_ascii_case(v))
                }) && safe_file(&p)
                {
                    paths.push(p);
                }
            }
        }
    }
    if let Some(dir) = app_dir.filter(|p| !p.as_os_str().is_empty()) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                let name = e.file_name();
                let name = name.to_string_lossy();
                let bytes = name.as_bytes();
                if bytes.len() == 19
                    && name.starts_with("sdvx-")
                    && name.ends_with(".png")
                    && bytes[5..15].iter().enumerate().all(|(i, c)| {
                        if i == 4 || i == 7 {
                            *c == b'-'
                        } else {
                            c.is_ascii_digit()
                        }
                    })
                    && safe_file(&p)
                {
                    paths.push(p);
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths
}
fn read_image(path: &Path) -> Option<(&'static str, Vec<u8>)> {
    if !safe_file(path) {
        return None;
    }
    let content_type = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        _ => return None,
    };
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = options.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > 20_000_000 {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    let mut bytes = Vec::new();
    file.take(20_000_001).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 20_000_000 {
        return None;
    }
    Some((content_type, bytes))
}
fn mobile_authorization(loopback: bool, token: Option<&str>) -> Result<Option<String>> {
    match token.filter(|token| !token.is_empty()) {
        Some(token) => {
            ensure!(token.len() >= 16, "RHYTHSTATS_MOBILE_TOKEN must be at least 16 bytes");
            Ok(Some(format!("Basic {}", STANDARD.encode(format!("rhythstats:{token}")))))
        }
        None if loopback => Ok(None),
        None => anyhow::bail!("LAN mobile viewer requires RHYTHSTATS_MOBILE_TOKEN"),
    }
}

fn serve(mut stream: TcpStream, snapshot: &RwLock<Snapshot>, authorization: Option<&str>) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let Some(request) =
        crate::input_overlay::read_request_with_timeout(&mut stream, Duration::from_secs(2))
    else {
        return;
    };
    let req = String::from_utf8_lossy(&request);
    if let Some(expected) = authorization {
        let authorized = req
            .lines()
            .skip(1)
            .take_while(|line| !line.is_empty())
            .filter_map(|line| line.split_once(':'))
            .any(|(name, value)| name.eq_ignore_ascii_case("authorization") && value.trim() == expected);
        if !authorized {
            let _ = stream.write_all(b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"RhythStats\"\r\nContent-Length: 0\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n");
            return;
        }
    }
    let mut parts = req.lines().next().unwrap_or("").split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let (status, mime, body) = if method != "GET" {
        (
            "405 Method Not Allowed",
            "text/plain",
            b"Method not allowed".to_vec(),
        )
    } else if path == "/" {
        (
            "200 OK",
            "text/html; charset=utf-8",
            snapshot
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .page
                .as_bytes()
                .to_vec(),
        )
    } else if let Some(id) = path
        .strip_prefix("/image/")
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse::<usize>().ok())
    {
        let image = snapshot
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .images
            .get(id)
            .cloned()
            .and_then(|p| read_image(&p));
        image.map_or_else(
            || ("404 Not Found", "text/plain", b"Not found".to_vec()),
            |(mime, data)| ("200 OK", mime, data),
        )
    } else {
        ("404 Not Found", "text/plain", b"Not found".to_vec())
    };
    let header = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\r\n", body.len());
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&body);
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn render(plays: &[Play], images: &[PathBuf]) -> String {
    use std::fmt::Write as _;
    let bests = sdvx_reports::bests(plays);
    let ranking = sdvx_reports::ranking(plays);
    let vf: i64 = crate::sdvx_reports::total_vf(&ranking);
    let history: Vec<_> = plays.iter().filter(|p| p.source == Source::Sdvx).collect();
    let day = today();
    let todays: Vec<_> = history
        .iter()
        .copied()
        .filter(|p| {
            p.at.and_then(japan_time)
                .is_some_and(|d| d.date_naive() == day)
        })
        .collect();
    let attempts = todays.iter().filter(|p| p.kind == Kind::Attempt).count();
    let mut html = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>SDVX scores</title><style>body{{font:16px system-ui;background:#10141e;color:#eaf0fa;max-width:850px;margin:auto;padding:16px}}input{{box-sizing:border-box;width:100%;font:inherit;padding:12px;background:#1a2232;color:inherit}}article{{background:#1a2232;border-radius:8px;margin:8px 0;padding:12px}}small{{color:#a7b4ca}}.meta{{display:flex;gap:12px;flex-wrap:wrap;margin-top:6px}}button{{font:inherit;margin:4px;padding:8px}}img{{max-width:100%}}</style></head><body><h1>SDVX scores</h1><p>VOLFORCE {:.3} · top 50</p><input id=search type=search placeholder="Search title, difficulty or level"><p><button onclick="show('today')">Today</button><button onclick="show('bests')">Bests</button><button onclick="show('targets')">VF targets</button><button onclick="show('history')">History</button><button onclick="show('images')">Images</button></p><section id=today><h2>Today · {day} JST</h2><p>{attempts} plays · {} selection records</p>"#,
        vf as f64 / 1000.0,
        todays.len() - attempts
    );
    for p in &todays {
        history_row(&mut html, p);
    }
    html.push_str("</section><section id=bests hidden><h2>Best scores</h2>");
    for b in &bests {
        best_row(&mut html, b);
    }
    html.push_str("</section><section id=targets hidden><h2>VOLFORCE top 50</h2>");
    for b in &ranking {
        best_row(&mut html, b);
    }
    html.push_str("</section><section id=history hidden><h2>History</h2>");
    let mut history = history;
    history.sort_by(|a, b| b.at.cmp(&a.at));
    for p in history {
        history_row(&mut html, p);
    }
    html.push_str("</section><section id=images hidden><h2>Saved images</h2>");
    for (i, p) in images.iter().enumerate() {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let _ = write!(html, "<article><a href=\"/image/{i}\">{}</a><br><img loading=lazy src=\"/image/{i}\" alt=\"{}\"></article>", escape(&name), escape(&name));
    }
    html.push_str(r#"</section><script>function show(id){['today','bests','targets','history','images'].forEach(x=>document.getElementById(x).hidden=x!==id)}document.getElementById('search').addEventListener('input',e=>{let q=e.target.value.toLocaleLowerCase();document.querySelectorAll('article').forEach(r=>r.hidden=!r.textContent.toLocaleLowerCase().includes(q))});</script></body></html>"#);
    html
}
fn best_row(html: &mut String, b: &sdvx_reports::Best) {
    use std::fmt::Write as _;
    let _ = write!(html, "<article><strong>{}</strong><div class=meta><small>LV {} · {} · {} · {}</small><span>{}</span><span>EX {}</span><span>VF {:.3}</span></div></article>", escape(&b.title), b.level.map_or_else(|| "—".into(), |v| v.to_string()), escape(&b.difficulty), escape(b.lamp.as_ref().map_or("—", |l| l.name.as_str())), b.grade, b.score.map_or_else(|| "—".into(), |v| v.to_string()), b.exscore.map_or_else(|| "—".into(), |v| v.to_string()), b.vf as f64 / 1000.0);
}
fn history_row(html: &mut String, p: &Play) {
    use std::fmt::Write as _;
    let date = p.at.and_then(japan_time).map_or_else(
        || "—".into(),
        |d| d.format("%Y-%m-%d %H:%M JST").to_string(),
    );
    let kind = match p.kind {
        Kind::Attempt => "Play",
        Kind::Update => "Update",
        Kind::Snapshot => "Selection",
    };
    let _ = write!(html, "<article><strong>{}</strong><div class=meta><small>{kind} · LV {} · {} · {} · {date}</small><span>{}</span><span>EX {}</span></div></article>", escape(&p.title), escape(&p.level), escape(&p.mode), escape(p.lamp.as_ref().map_or("—", |l| l.name.as_str())), p.score.map_or_else(|| "—".into(), |v| v.to_string()), p.exscore.map_or_else(|| "—".into(), |v| v.to_string()));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escapes_untrusted_text() {
        assert_eq!(escape("<script>&\"'"), "&lt;script&gt;&amp;&quot;&#39;");
    }
    #[test]
    fn lan_requires_token_and_rejects_unauthenticated_requests() {
        assert!(mobile_authorization(false, None).is_err());
        assert!(mobile_authorization(false, Some("short")).is_err());
        assert!(mobile_authorization(true, None).unwrap().is_none());
        let authorization = mobile_authorization(false, Some("long-test-token-123")).unwrap().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let expected = authorization.clone();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let (stream, _) = listener.accept().unwrap();
                serve(
                    stream,
                    &RwLock::new(Snapshot { page: "private".into(), images: vec![] }),
                    Some(&expected),
                );
            }
        });
        for (header, status) in [
            (String::new(), "401 Unauthorized"),
            (format!("Authorization: {authorization}\r\n"), "200 OK"),
        ] {
            let mut stream = TcpStream::connect(addr).unwrap();
            write!(stream, "GET / HTTP/1.1\r\n{header}\r\n").unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            assert!(response.contains(status));
            assert_eq!(response.contains("private"), status == "200 OK");
        }
        server.join().unwrap();
    }

    #[test]
    fn http_is_read_only_and_rejects_paths() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for _ in 0..3 {
                let (s, _) = listener.accept().unwrap();
                serve(
                    s,
                    &RwLock::new(Snapshot {
                        page: "ok".into(),
                        images: vec![],
                    }),
                    None,
                );
            }
        });
        for (req, status) in [
            ("GET / HTTP/1.1\r\n\r\n", "200 OK"),
            ("POST / HTTP/1.1\r\n\r\n", "405 Method Not Allowed"),
            ("GET /image/../x HTTP/1.1\r\n\r\n", "404 Not Found"),
        ] {
            let mut s = TcpStream::connect(addr).unwrap();
            let (first, rest) = req.as_bytes().split_at(2);
            s.write_all(first).unwrap();
            thread::sleep(Duration::from_millis(20));
            s.write_all(rest).unwrap();
            let mut r = String::new();
            s.read_to_string(&mut r).unwrap();
            assert!(r.contains(status));
        }
        server.join().unwrap();
    }
    #[test]
    fn image_allowlist_only_includes_expected_files() {
        let base = std::env::temp_dir().join(format!("rhythstats-mobile-{}", std::process::id()));
        let screenshots = base.join("screens");
        let app = base.join("app");
        std::fs::create_dir_all(&screenshots).unwrap();
        std::fs::create_dir_all(&app).unwrap();
        for path in [
            screenshots.join("result.jpg"),
            screenshots.join("notes.txt"),
            app.join("sdvx-2026-11-22.png"),
            app.join("private.png"),
        ] {
            std::fs::write(path, b"test").unwrap();
        }
        let files = image_paths(Some(&screenshots), Some(&app));
        assert_eq!(files.len(), 2);
        assert!(files.contains(&screenshots.join("result.jpg")));
        assert!(files.contains(&app.join("sdvx-2026-11-22.png")));
        for path in [
            screenshots.join("result.jpg"),
            screenshots.join("notes.txt"),
            app.join("sdvx-2026-11-22.png"),
            app.join("private.png"),
        ] {
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(screenshots).unwrap();
        std::fs::remove_dir(app).unwrap();
        std::fs::remove_dir(base).unwrap();
    }
    #[test]
    fn disabling_skips_render_and_failed_rebind_stops_old_listener() {
        let p: Arc<[Play]> = Arc::from([]);
        let mut m = Mobile::default();
        m.update("", &p, None, None).unwrap();
        assert!(m.plays.is_none());
        let previous = TcpListener::bind("127.0.0.1:0").unwrap();
        let previous_addr = previous.local_addr().unwrap();
        drop(previous);
        m.update(&previous_addr.to_string(), &p, None, None)
            .unwrap();
        let holder = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = holder.local_addr().unwrap();
        assert!(m.update(&addr.to_string(), &p, None, None).is_err());
        assert!(m.bind.is_empty());
        assert!(TcpStream::connect(previous_addr).is_err());
    }
}
