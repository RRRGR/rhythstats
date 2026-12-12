use anyhow::Result;
#[cfg(windows)]
use anyhow::{bail, Context};
use serde::Serialize;
#[cfg(windows)]
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[cfg(not(windows))]
#[path = "image_export_unix.rs"]
mod platform;

#[derive(Serialize)]
pub struct ImageRow {
    pub section: String,
    pub game: String,
    pub time: String,
    pub level: String,
    pub title: String,
    pub metadata: String,
    pub keys: String,
    pub accuracy: Option<String>,
    pub options: String,
    pub score: String,
    pub score_change: Option<String>,
    pub lamp: String,
    pub lamp_change: Option<String>,
    pub misses: String,
    pub misses_change: Option<String>,
}

#[derive(Serialize)]
pub struct StatsLamp {
    pub label: String,
    pub count: usize,
    pub color: u32,
}

#[derive(Serialize)]
pub struct StatsImageRow {
    pub cells: Vec<String>,
    pub detail: bool,
    pub lamps: Vec<StatsLamp>,
}

#[derive(Serialize)]
pub struct ImageHighlight {
    pub label: String,
    pub value: String,
}

#[derive(Serialize)]
pub struct ImageData {
    pub palette: crate::theme::ImagePalette,
    pub title: String,
    pub subtitle: String,
    pub input_highlight: Option<ImageHighlight>,
    pub headers: Vec<String>,
    pub empty: String,
    pub font: String,
    pub path: Option<std::path::PathBuf>,
    pub rows: Vec<ImageRow>,
    pub stats_rows: Option<Vec<StatsImageRow>>,
    pub copy: bool,
}

#[cfg(windows)]
pub fn export(data: ImageData) -> Result<bool> {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("powershell.exe");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-Command",
        include_str!("image_export.ps1"),
    ]);
    command.creation_flags(0x08000000);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("PowerShell")?;
    let bytes = serde_json::to_vec(&data)?;
    child.stdin.take().context("stdin")?.write_all(&bytes)?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim() == "ok")
}

#[cfg(not(windows))]
pub fn export(data: ImageData) -> Result<bool> {
    platform::export(data)
}
