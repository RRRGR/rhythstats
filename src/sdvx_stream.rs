use crate::model::{japan_time, today, Kind, Play, Source};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    process::Command,
    sync::{mpsc, Arc},
    time::Duration,
};
use tungstenite::{Message, WebSocket};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    overlay: bool,
    mobile_bind: String,
    obs_address: String,
    scenes: BTreeMap<String, Scene>,
    discord: bool,
    discord_rules: Vec<crate::sdvx_discord::Rule>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Scene {
    scene: String,
    sources: BTreeMap<String, bool>,
}

struct Frame {
    light_theme: bool,
    stage: Option<String>,
    title: Option<String>,
    result: Option<(Play, PathBuf)>,
    plays: Arc<[Play]>,
    screenshots: PathBuf,
}

pub struct Stream {
    sender: mpsc::Sender<Frame>,
    previous: Option<(
        Option<String>,
        Option<String>,
        Arc<[Play]>,
        chrono::NaiveDate,
        PathBuf,
        bool,
    )>,
}

impl Default for Stream {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || run(receiver));
        Self {
            sender,
            previous: None,
        }
    }
}

impl Stream {
    pub fn update(
        &mut self,
        stage: Option<&str>,
        title: Option<&str>,
        result: Option<&(Play, PathBuf)>,
        plays: &Arc<[Play]>,
        screenshots: &Path,
        light_theme: bool,
    ) {
        let day = today();
        if result.is_none()
            && self.previous.as_ref().is_some_and(|(s, t, p, d, dir, theme)| {
                s.as_deref() == stage
                    && t.as_deref() == title
                    && Arc::ptr_eq(p, plays)
                    && *d == day
                    && dir == screenshots
                    && *theme == light_theme
            })
        {
            return;
        }
        let stage = stage.map(str::to_owned);
        let title = title.map(str::to_owned);
        self.previous = Some((
            stage.clone(),
            title.clone(),
            plays.clone(),
            day,
            screenshots.to_owned(),
            light_theme,
        ));
        let _ = self.sender.send(Frame {
            light_theme,
            stage,
            title,
            result: result.cloned(),
            plays: plays.clone(),
            screenshots: screenshots.to_owned(),
        });
    }
}

fn run(receiver: mpsc::Receiver<Frame>) {
    let dir = crate::worker::data_dir();
    let path = dir.join("sdvx-stream.json");
    let mut mobile = crate::sdvx_mobile::Mobile::default();
    let mut last_scene = None;
    let mut latest: Option<Frame> = None;
    let mut previous_config = None;
    loop {
        let changed = match receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(frame) => {
                latest = Some(frame);
                true
            }
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let Some(frame) = latest.as_mut() else {
            continue;
        };
        let result = frame.result.take();
        if let Some((play, _)) = &result {
            if let Err(e) = daily_image(&dir, &frame.plays, play, frame.light_theme) {
                log_error(&dir, &e);
            }
        }
        let config = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                previous_config = None;
                last_scene = None;
                let _ = mobile.update("", &frame.plays, None, None);
                continue;
            }
            Err(e) => {
                let _ = mobile.update("", &frame.plays, None, None);
                log_error(&dir, &e.into());
                continue;
            }
        };
        let settings_changed = previous_config.as_ref() != Some(&config);
        if settings_changed {
            last_scene = None;
        }
        let settings: Settings = match serde_json::from_slice(&config) {
            Ok(settings) => settings,
            Err(e) => {
                let _ = mobile.update("", &frame.plays, None, None);
                if settings_changed {
                    log_error(&dir, &e.into());
                }
                previous_config = Some(config);
                continue;
            }
        };
        previous_config = Some(config);
        if let Err(e) = mobile.update(
            &settings.mobile_bind,
            &frame.plays,
            (!frame.screenshots.as_os_str().is_empty()).then_some(frame.screenshots.as_path()),
            Some(&dir),
        ) {
            log_error(&dir, &e);
        }
        if settings.overlay && (changed || settings_changed) {
            if let Err(e) = write_overlay(&dir, frame) {
                log_error(&dir, &e);
            }
        }
        if let Some(stage) = frame.stage.as_ref() {
            if last_scene.as_ref() != Some(stage) && !settings.obs_address.is_empty() {
                if let Some(scene) = settings.scenes.get(stage) {
                    match switch_obs(&settings.obs_address, scene) {
                        Ok(()) => last_scene = Some(stage.clone()),
                        Err(e) => log_error(&dir, &e),
                    }
                }
            }
        } else {
            last_scene = None;
        }
        if settings.discord {
            if let Some((play, path)) = result {
                if let Err(e) =
                    crate::sdvx_discord::send(&settings.discord_rules, &play, &path, &frame.plays)
                {
                    log_error(&dir, &e);
                }
            }
        }
    }
}

fn log_error(dir: &Path, e: &anyhow::Error) {
    let _ = fs::write(
        dir.join("sdvx-stream-error.txt"),
        format!("{} {e:#}\n", chrono::Local::now()),
    );
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn write_overlay(dir: &Path, frame: &Frame) -> Result<()> {
    use std::fmt::Write as _;
    let day = today();
    let attempts = frame
        .plays
        .iter()
        .filter(|p| p.source == Source::Sdvx && p.kind == Kind::Attempt);
    let recent = attempts
        .clone()
        .filter(|p| {
            p.at.and_then(japan_time)
                .is_some_and(|t| t.date_naive() == day)
        })
        .collect::<Vec<_>>();
    let ranking = crate::sdvx_reports::ranking(&frame.plays);
    let total = crate::sdvx_reports::total_vf(&ranking) as f64 / 1000.0;
    let mut song = String::new();
    let mut history = String::new();
    if let Some(title) = &frame.title {
        write!(song, "<h1>{}</h1>", escape(title))?;
        for p in attempts.filter(|p| p.title == *title).take(8) {
            write!(history, "<li>{}</li>", overlay_row(p))?;
        }
    }
    let mut daily = format!("<p>{day} · {} プレー</p><ul>", recent.len());
    for p in recent.iter().take(10) {
        write!(daily, "<li>{}</li>", overlay_row(p))?;
    }
    daily.push_str("</ul>");
    let history = format!("<ul>{history}</ul>");
    let mut vf = format!("<h2>VOLFORCE {total:.3}</h2><ol>");
    for best in ranking {
        write!(
            vf,
            "<li>{} [{}] {:.3}</li>",
            escape(&best.title),
            escape(&best.difficulty),
            best.vf as f64 / 1000.0
        )?;
    }
    vf.push_str("</ol>");
    let combined = format!("{song}<p>VOLFORCE {total:.3}</p>{daily}");
    for (name, content) in [
        ("overlay", combined),
        ("nowplaying", song),
        ("history", history),
        ("today", daily),
        ("volforce", vf),
    ] {
        let html = format!("<!doctype html><meta charset=utf-8><meta http-equiv=refresh content=2><style>body{{background:transparent;color:white;font:600 24px 'Segoe UI',sans-serif;text-shadow:0 1px 4px #000}}h1{{font-size:1.4em}}li{{margin:.3em 0}}</style>{content}");
        let temp = dir.join(format!("sdvx-{name}.tmp"));
        fs::write(&temp, html)?;
        fs::rename(temp, dir.join(format!("sdvx-{name}.html")))?;
    }
    Ok(())
}

fn overlay_row(play: &Play) -> String {
    format!(
        "{} [{}] {} {}",
        escape(&play.title),
        escape(&play.mode),
        play.score.map_or_else(String::new, |v| v.to_string()),
        play.lamp
            .as_ref()
            .map_or_else(String::new, |l| escape(&l.name))
    )
}
fn auth(password: &str, salt: &str, challenge: &str) -> String {
    let secret = STANDARD.encode(Sha256::digest(format!("{password}{salt}")));
    STANDARD.encode(Sha256::digest(format!("{secret}{challenge}")))
}

fn receive(ws: &mut WebSocket<TcpStream>) -> Result<Value> {
    loop {
        match ws.read()? {
            Message::Text(t) => return Ok(serde_json::from_str(&t)?),
            Message::Ping(_) | Message::Pong(_) => ws.flush()?,
            _ => anyhow::bail!("OBS connection closed or invalid message"),
        }
    }
}

pub(crate) fn obs_request(
    ws: &mut WebSocket<TcpStream>,
    method: &str,
    data: Value,
) -> Result<Value> {
    ws.send(Message::text(
        json!({"op":6,"d":{"requestType":method,"requestId":method,"requestData":data}})
            .to_string(),
    ))?;
    let response = receive(ws)?;
    ensure!(
        response["op"] == 7
            && response["d"]["requestId"] == method
            && response["d"]["requestStatus"]["result"] == true,
        "OBS {method}: {}",
        response["d"]["requestStatus"]
    );
    Ok(response["d"]["responseData"].clone())
}

pub(crate) fn obs_connect(address: &str) -> Result<WebSocket<TcpStream>> {
    let addr = address.to_socket_addrs()?.next().context("OBS address")?;
    let timeout = Duration::from_secs(3);
    let socket = TcpStream::connect_timeout(&addr, timeout).context("connecting to OBS")?;
    socket.set_read_timeout(Some(timeout))?;
    socket.set_write_timeout(Some(timeout))?;
    let (mut ws, _) = tungstenite::client(format!("ws://{address}"), socket)?;
    let hello = receive(&mut ws)?;
    ensure!(hello["op"] == 0, "OBS WebSocket v5 Hello expected");
    let mut identify = json!({"rpcVersion":1,"eventSubscriptions":0});
    if let Some(authentication) = hello["d"].get("authentication") {
        identify["authentication"] = auth(
            &std::env::var("RHYTHSTATS_OBS_PASSWORD").context("RHYTHSTATS_OBS_PASSWORD")?,
            authentication["salt"].as_str().context("OBS salt")?,
            authentication["challenge"]
                .as_str()
                .context("OBS challenge")?,
        )
        .into();
    }
    ws.send(Message::text(json!({"op":1,"d":identify}).to_string()))?;
    ensure!(receive(&mut ws)?["op"] == 2, "OBS identification failed");
    Ok(ws)
}

fn switch_obs(address: &str, scene: &Scene) -> Result<()> {
    let mut ws = obs_connect(address)?;
    let scene_name = if scene.scene.is_empty() {
        obs_request(&mut ws, "GetCurrentProgramScene", json!({}))?["currentProgramSceneName"]
            .as_str()
            .context("OBS current scene")?
            .to_owned()
    } else {
        scene.scene.clone()
    };
    for (source, enabled) in &scene.sources {
        let item = obs_request(
            &mut ws,
            "GetSceneItemId",
            json!({"sceneName":scene_name,"sourceName":source}),
        )?;
        obs_request(
            &mut ws,
            "SetSceneItemEnabled",
            json!({"sceneName":scene_name,"sceneItemId":item["sceneItemId"],"sceneItemEnabled":enabled}),
        )?;
    }
    if !scene.scene.is_empty() {
        obs_request(
            &mut ws,
            "SetCurrentProgramScene",
            json!({"sceneName":scene_name}),
        )?;
    }
    let _ = ws.close(None);
    Ok(())
}

fn daily_image(dir: &Path, plays: &[Play], latest: &Play, light_theme: bool) -> Result<()> {
    use crate::image_export::{self, ImageData, ImageRow};
    let day = latest
        .at
        .and_then(japan_time)
        .context("SDVX result date")?
        .date_naive();
    let rows = plays
        .iter()
        .filter(|p| p.source == Source::Sdvx && p.kind == Kind::Attempt)
        .filter_map(|p| {
            let at = p.at.and_then(japan_time)?;
            (at.date_naive() == day).then(|| ImageRow {
                keys: "-".into(),
                accuracy: None,
                section: String::new(),
                game: "SDVX".into(),
                time: at.format("%H:%M").to_string(),
                level: p.level.clone(),
                title: p.title.clone(),
                metadata: p.mode.clone(),
                options: String::new(),
                score: p.score.map_or_else(String::new, |s| s.to_string()),
                score_change: None,
                lamp: p.lamp.as_ref().map_or_else(String::new, |l| l.name.clone()),
                lamp_change: None,
                misses: p.exscore.map_or_else(String::new, |s| s.to_string()),
                misses_change: None,
            })
        })
        .collect();
    let temp = dir.join("sdvx-daily.tmp.png");
    let ok = image_export::export(ImageData {
        palette: crate::theme::ImagePalette::new(light_theme),
        title: format!("SOUND VOLTEX  {day}"),
        subtitle: "プレーログ".into(),
        input_highlight: None,
        headers: [
            "時刻",
            "ゲーム",
            "レベル",
            "曲名",
            "スコア",
            "クリア",
            "EX",
            "キー数",
        ]
        .map(String::from)
        .to_vec(),
        empty: String::new(),
        font: crate::i18n::Language::Ja.font().into(),
        path: Some(temp.clone()),
        rows,
        stats_rows: None,
        copy: false,
    })?;
    ensure!(ok, "SDVX daily image export failed");
    fs::rename(temp, dir.join(format!("sdvx-{day}.png")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn live_result_exports_daily_png_and_overlay() {
        let play: Play = serde_json::from_value(json!({
            "source":"Sdvx", "id":"test", "chart":"test chart", "title":"A<B",
            "artist":"", "mode":"EXH", "level":"18", "variant":"", "kind":"Attempt",
            "at":chrono::Utc::now().timestamp(), "score":9_900_000, "exscore":1200,
            "lamp":{"rank":5,"name":"UC"}
        }))
        .unwrap();
        let dir =
            std::env::temp_dir().join(format!("rhythstats-overlay-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let frame = Frame {
            light_theme: false,
            title: Some(play.title.clone()),
            stage: Some("result".into()),
            result: None,
            plays: vec![play.clone()].into(),
            screenshots: dir.clone(),
        };
        let day = play.at.and_then(japan_time).unwrap().date_naive();
        let png = dir.join(format!("sdvx-{day}.png"));
        for (light, background, panel) in [
            (false, [16, 20, 30], [26, 34, 50]),
            (true, [245, 247, 250], [255, 255, 255]),
        ] {
            daily_image(&dir, &frame.plays, &play, light).unwrap();
            let image = image::open(&png).unwrap().to_rgb8();
            assert_eq!(image.width(), 1200);
            assert_eq!(image.get_pixel(0, 0).0, background);
            assert_eq!(image.get_pixel(17, 97).0, panel);
        }
        write_overlay(&dir, &frame).unwrap();
        let html = fs::read_to_string(dir.join("sdvx-overlay.html")).unwrap();
        assert!(html.contains("A&lt;B") && html.contains("9900000"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn obs_v5_switches_configured_items_and_scene() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let mock = std::thread::spawn(move || {
            let (socket, _) = server.accept().unwrap();
            let mut ws = tungstenite::accept(socket).unwrap();
            ws.send(Message::text(
                json!({"op":0,"d":{"rpcVersion":1}}).to_string(),
            ))
            .unwrap();
            assert_eq!(receive(&mut ws).unwrap()["op"], 1);
            ws.send(Message::text(
                json!({"op":2,"d":{"negotiatedRpcVersion":1}}).to_string(),
            ))
            .unwrap();
            for method in [
                "GetSceneItemId",
                "SetSceneItemEnabled",
                "SetCurrentProgramScene",
            ] {
                let msg = receive(&mut ws).unwrap();
                let d = &msg["d"];
                assert_eq!(d["requestType"], method);
                assert_eq!(d["requestData"]["sceneName"], "Play");
                if method == "SetSceneItemEnabled" {
                    assert_eq!(d["requestData"]["sceneItemId"], 17);
                    assert_eq!(d["requestData"]["sceneItemEnabled"], true);
                }
                ws.send(Message::text(json!({"op":7,"d":{"requestId":d["requestId"],"requestStatus":{"result":true},"responseData":{"sceneItemId":17}}}).to_string())).unwrap();
            }
        });
        switch_obs(
            &address.to_string(),
            &Scene {
                scene: "Play".into(),
                sources: BTreeMap::from([("Handcam".into(), true)]),
            },
        )
        .unwrap();
        mock.join().unwrap();
    }
}

pub(crate) fn validate_settings(value: &serde_json::Value) -> Result<()> {
    let _: Settings = serde_json::from_value(value.clone())?;
    Ok(())
}

pub fn edit_settings() -> Result<()> {
    let dir = crate::worker::data_dir();
    fs::create_dir_all(&dir)?;
    let path = dir.join("sdvx-stream.json");
    match fs::File::create_new(&path) {
        Ok(mut file) => file.write_all(include_bytes!("../data/sdvx-stream.example.json"))?,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    #[cfg(windows)]
    let mut editor = Command::new("notepad.exe");
    #[cfg(target_os = "linux")]
    let mut editor = Command::new("xdg-open");
    #[cfg(target_os = "macos")]
    let mut editor = {
        let mut command = Command::new("open");
        command.arg("-t");
        command
    };
    editor.arg(path).spawn().context("opening SDVX settings")?;
    Ok(())
}
