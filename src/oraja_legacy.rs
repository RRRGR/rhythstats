//! Restricted reader for an explicitly selected original oraja_helper playlog.
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::{path::Path, process::Command};

pub fn import(
    dir: &Path,
    helper_dir: &Path,
    source: crate::model::Source,
    root: &Path,
    profile: &str,
) -> Result<usize> {
    let rows = decode(helper_dir)?;
    crate::oraja::import_legacy_data(dir, source, root, profile, &rows)
}

// Interpret a small pickle opcode subset as data; never invoke pickle globals.
const DECODER: &str = include_str!("oraja_playlog.py");

fn decode(helper_dir: &Path) -> Result<Vec<Value>> {
    let file = helper_dir.join("playlog.orh");
    if !file.is_file() {
        bail!("playlog.orh was not found in {}", helper_dir.display());
    }
    #[cfg(unix)]
    let local = helper_dir.join(".venv/bin/python3");
    #[cfg(unix)]
    let candidates = [(local.as_path(), false), (Path::new("python3"), false)];
    #[cfg(windows)]
    let local = helper_dir.join(".venv/Scripts/python.exe");
    #[cfg(windows)]
    let candidates = [
        (local.as_path(), false),
        (Path::new("py.exe"), true),
        (Path::new("python.exe"), false),
    ];
    for (exe, launcher) in candidates {
        let mut cmd = Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if launcher {
            cmd.arg("-3");
        }
        let output = match cmd.args(["-I", "-S", "-c", DECODER]).arg(&file).output() {
            Ok(output) => output,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).context("starting Python for playlog import"),
        };
        if !output.status.success() {
            bail!(
                "playlog.orh: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        return serde_json::from_slice(&output.stdout).context("reading decoded playlog");
    }
    Err(anyhow!("playlog.orh の読み込みには Python 3 が必要です"))
}
