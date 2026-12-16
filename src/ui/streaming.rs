//! Edit common streaming preferences without exposing credentials.
//! Preserve advanced JSON rule sets and reject stale edits.
use super::*;
use anyhow::{ensure, Context as _, Result};
use serde_json::{json, Value};
use std::{fs, net::SocketAddr, path::Path};

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn object(bytes: &Option<Vec<u8>>) -> Result<Value> {
    let value: Value = match bytes {
        Some(bytes) => serde_json::from_slice(bytes)?,
        None => json!({}),
    };
    ensure!(value.is_object(), "Expected a JSON object");
    Ok(value)
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn secret_present(name: &str, minimum: usize) -> bool {
    std::env::var(name).is_ok_and(|value| value.len() >= minimum)
}

fn validate_bind(bind: &str, has_token: bool) -> Result<()> {
    if bind.is_empty() { return Ok(()); }
    let address: SocketAddr = bind.parse().context("Mobile bind must be IP:port")?;
    ensure!(address.port() > 0, "Mobile port must be nonzero");
    ensure!(address.ip().is_loopback() || has_token, "Set RHYTHSTATS_MOBILE_TOKEN (16+ bytes) before enabling LAN access");
    Ok(())
}

fn validate_obs(address: &str) -> Result<()> {
    if address.is_empty() { return Ok(()); }
    let (host, port) = address.rsplit_once(':').context("OBS address must be host:port")?;
    ensure!(!host.is_empty() && !host.chars().any(|c| c.is_whitespace() || matches!(c, '/' | '@' | '?' | '#')), "Invalid OBS host");
    ensure!(port.parse::<u16>().is_ok_and(|port| port > 0), "Invalid OBS port");
    Ok(())
}

fn write_checked(path: &Path, original: &Option<Vec<u8>>, value: &Value) -> Result<()> {
    ensure!(&read(path)? == original, "Settings changed externally; reload before saving");
    let parent = path.parent().context("Settings directory")?;
    fs::create_dir_all(parent)?;
    let stage = path.with_extension(format!("{}.new", std::process::id()));
    // Existing advanced settings may contain webhook URLs. Restrict new files
    // on Unix, do not expose credential values in UI errors.
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&stage)?;
    use std::io::Write;
    let result = (|| -> Result<()> {
        file.write_all(&serde_json::to_vec_pretty(value)?)?;
        file.sync_all()?;
        drop(file);
        ensure!(&read(path)? == original, "Settings changed externally; reload before saving");
        fs::rename(&stage, path)?;
        Ok(())
    })();
    if result.is_err() { let _ = fs::remove_file(&stage); }
    result
}

pub(super) struct Draft {
    sdvx_original: Option<Vec<u8>>,
    oraja_original: Option<Vec<u8>>,
    pub obs_address: String,
    pub mobile_bind: String,
    pub oraja_host: String,
    pub oraja_port: String,
    pub monitor_source: String,
    overlay: bool,
    discord: bool,
    share: bool,
    advanced_discord: bool,
}

impl Draft {
    fn load(dir: &Path) -> Result<Self> {
        let sdvx_original = read(&dir.join("sdvx-stream.json"))?;
        let oraja_original = read(&dir.join("oraja-stream.json"))?;
        let sdvx = object(&sdvx_original)?;
        let oraja = object(&oraja_original)?;
        crate::sdvx_stream::validate_settings(&sdvx)?;
        Ok(Self {
            obs_address: string(&sdvx, "obs_address"),
            mobile_bind: string(&sdvx, "mobile_bind"),
            oraja_host: string(&oraja, "websocket_host"),
            oraja_port: oraja["websocket_port"].as_u64().unwrap_or(4455).to_string(),
            monitor_source: string(&oraja, "monitor_source_name"),
            overlay: sdvx["overlay"].as_bool().unwrap_or(false),
            discord: sdvx["discord"].as_bool().unwrap_or(false),
            share: oraja["enable_autotweet"].as_bool().unwrap_or(false),
            advanced_discord: sdvx["discord_rules"].as_array().is_some_and(|rules| !rules.is_empty()),
            sdvx_original, oraja_original,
        })
    }

    fn save_sdvx(&mut self, dir: &Path) -> Result<()> {
        validate_bind(self.mobile_bind.trim(), secret_present("RHYTHSTATS_MOBILE_TOKEN",16))?;
        validate_obs(self.obs_address.trim())?;
        ensure!(!self.discord || self.advanced_discord || secret_present("RHYTHSTATS_DISCORD_WEBHOOK",1), "Set RHYTHSTATS_DISCORD_WEBHOOK before enabling Discord");
        let mut value = object(&self.sdvx_original)?;
        value["overlay"] = json!(self.overlay);
        value["discord"] = json!(self.discord);
        value["obs_address"] = json!(self.obs_address.trim());
        value["mobile_bind"] = json!(self.mobile_bind.trim());
        crate::sdvx_stream::validate_settings(&value)?;
        let path = dir.join("sdvx-stream.json");
        write_checked(&path, &self.sdvx_original, &value)?;
        self.sdvx_original = read(&path)?;
        Ok(())
    }

    fn save_oraja(&mut self, dir: &Path) -> Result<()> {
        let port = self.oraja_port.trim().parse::<u16>().context("Invalid OBS port")?;
        ensure!(port > 0, "Invalid OBS port");
        let host = self.oraja_host.trim();
        let host = if host.is_empty() { "127.0.0.1" } else { host };
        validate_obs(&format!("{host}:{port}"))?;
        let mut value = object(&self.oraja_original)?;
        value["websocket_host"] = json!(host);
        value["websocket_port"] = json!(port);
        value["monitor_source_name"] = json!(self.monitor_source.trim());
        value["enable_autotweet"] = json!(self.share);
        let path = dir.join("oraja-stream.json");
        write_checked(&path, &self.oraja_original, &value)?;
        self.oraja_original = read(&path)?;
        Ok(())
    }
}

impl Dashboard {
    pub(super) fn open_streaming(&mut self) {
        self.tab = Tab::Settings;
        self.section = explore::Section::Streaming;
        self.editing = None;
        self.text_marked = None;
        // Preserve unsaved work when navigating back to the page.
        if self.stream_settings.is_none() {
            self.reload_streaming();
        }
    }

    fn reload_streaming(&mut self) {
        self.editing = None;
        self.text_marked = None;
        match Draft::load(&worker::data_dir()) {
            Ok(draft) => { self.stream_settings = Some(draft); self.ui_error = None; }
            Err(_) => {
                self.stream_settings = None;
                self.ui_error = Some(self.t("配信設定を読み込めません。JSON ファイルを確認してください。").into());
            }
        }
    }

    fn save_streaming(&mut self, sdvx: bool) {
        self.editing = None;
        self.text_marked = None;
        let Some(draft) = self.stream_settings.as_mut() else { return };
        let dir = worker::data_dir();
        let result = if sdvx { draft.save_sdvx(&dir) } else { draft.save_oraja(&dir) };
        match result {
            Ok(()) => {
                self.ui_error = None;
                self.feedback = Some(self.t("設定を保存しました。").into());
            }
            Err(error) => self.ui_error = Some(format!("{error}")),
        }
    }

    pub(super) fn streaming_settings(&self, cx: &mut Context<Self>) -> Div {
        use explore::Field;
        let body = column().gap_3()
            .child(row().flex_wrap().gap_2()
                .child(button("stream-reload", 0, self.t("配信設定を再読み込み（未保存の変更を破棄）"), false).on_click(cx.listener(|state, _, _, cx| { state.reload_streaming(); cx.notify(); })))
                .child(button("stream-folder", 0, self.t("設定フォルダーを開く"), false).on_click(cx.listener(|_, _, _, cx| cx.reveal_path(&worker::data_dir())))));
        let Some(draft) = &self.stream_settings else { return body };
        body.child(panel().p_4().gap_2()
            .child(div().child("SDVX"))
            .child(self.field(Field::ObsAddress, "OBS アドレス (host:port)", cx))
            .child(self.field(Field::MobileBind, "スマホ表示 (IP:port、空欄で無効)", cx))
            .child(button("stream-overlay", 0, self.t("OBS オーバーレイ"), draft.overlay).on_click(cx.listener(|state, _, _, cx| { if let Some(draft) = &mut state.stream_settings { draft.overlay = !draft.overlay; } cx.notify(); })))
            .child(button("stream-discord", 0, self.t("Discord 投稿"), draft.discord).on_click(cx.listener(|state, _, _, cx| { if let Some(draft) = &mut state.stream_settings { draft.discord = !draft.discord; } cx.notify(); })))
            .child(muted(self.t("LAN は信頼できるネットワーク内のみ。認証情報は環境変数で設定します。")))
            .child(button("stream-save", 0, self.t("SDVX 配信設定を保存"), false).on_click(cx.listener(|state, _, _, cx| { state.save_streaming(true); cx.notify(); })))
            .child(button("stream-advanced", 0, self.t("詳細 JSON 設定"), false).on_click(cx.listener(|state, _, _, cx| {
                if let Err(error) = crate::sdvx_stream::edit_settings() { state.ui_error = Some(format!("{error:#}")); }
                cx.notify();
            }))))
            .child(panel().p_4().gap_2()
                .child(div().child("beatoraja / LR2oraja"))
                .child(self.field(Field::OrajaHost, "OBS ホスト", cx))
                .child(self.field(Field::OrajaPort, "OBS ポート", cx))
                .child(self.field(Field::MonitorSource, "OBS 監視ソース", cx))
                .child(button("stream-share", 0, self.t("終了時に共有文を開く"), draft.share).on_click(cx.listener(|state, _, _, cx| { if let Some(draft) = &mut state.stream_settings { draft.share = !draft.share; } cx.notify(); })))
                .child(button("stream-save", 1, self.t("oraja 配信設定を保存"), false).on_click(cx.listener(|state, _, _, cx| { state.save_streaming(false); cx.notify(); }))))
            .child(panel().p_4().gap_2().child(div().child(self.t("認証情報の設定状態")))
                .children([("RHYTHSTATS_OBS_PASSWORD",1),("RHYTHSTATS_DISCORD_WEBHOOK",1),("RHYTHSTATS_MOBILE_TOKEN",16)].into_iter().map(|(name,min)| {
                    row().flex_wrap().gap_2().child(muted(name)).child(div().child(self.t(if secret_present(name,min) { "設定済み" } else { "未設定" })))
                })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bind_requires_token_outside_loopback() {
        assert!(validate_bind("",false).is_ok());
        assert!(validate_bind("127.0.0.1:8765",false).is_ok());
        assert!(validate_bind("0.0.0.0:8765",false).is_err());
        assert!(validate_bind("0.0.0.0:8765",true).is_ok());
        assert!(validate_bind("127.0.0.1:0",true).is_err());
    }
    #[test]
    fn obs_address_requires_host_and_port() {
        assert!(validate_obs("localhost:4455").is_ok());
        assert!(validate_obs("ws://localhost:4455").is_err());
        assert!(validate_obs("localhost:0").is_err());
    }
}
