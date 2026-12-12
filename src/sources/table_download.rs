use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use std::{fs, path::PathBuf, process::Command};
use url::Url;

pub fn get(url: &str) -> Result<(Url, Vec<u8>)> {
    let url = Url::parse(url)?;
    ensure!(
        matches!(url.scheme(), "https" | "http"),
        "HTTP(S) URL required"
    );
    #[cfg(unix)]
    let curl = "curl";
    #[cfg(windows)]
    let curl = std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join("System32/curl.exe"))
        .unwrap_or_else(|| PathBuf::from("curl.exe"));
    let mut command = Command::new(curl);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = command
        .args([
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https,http",
            "--proto-redir",
            if url.scheme() == "https" {
                "=https"
            } else {
                "=https,http"
            },
            "--connect-timeout",
            "4",
            "--max-time",
            "10",
            "--max-filesize",
            "16777216",
            "--write-out",
            "\n%{url_effective}",
            "--url",
            url.as_str(),
        ])
        .output()
        .context("curl")?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let mut body = output.stdout;
    let trailer = body
        .iter()
        .rposition(|&byte| byte == b'\n')
        .context("Missing download URL")?;
    let effective = Url::parse(std::str::from_utf8(&body[trailer + 1..])?)?;
    body.truncate(trailer);
    Ok((effective, body))
}

fn cache(key: &str) -> PathBuf {
    crate::worker::data_dir()
        .join("difficulty-tables")
        .join(format!("{key}.json"))
}

pub fn read_cache<T: DeserializeOwned>(key: &str) -> Option<T> {
    serde_json::from_slice(&fs::read(cache(key)).ok()?).ok()
}

pub fn write_cache<T: Serialize>(key: &str, value: &T) -> Result<()> {
    let path = cache(key);
    fs::create_dir_all(path.parent().context("Missing cache directory")?)?;
    let pending = path.with_extension(format!("{}.new", std::process::id()));
    let result = (|| -> Result<()> {
        fs::write(&pending, serde_json::to_vec(value)?)?;
        fs::rename(&pending, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&pending);
    }
    result
}
