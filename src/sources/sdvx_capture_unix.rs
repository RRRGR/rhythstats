use crate::process::CommandTimeout;

#[cfg(target_os = "linux")]
pub(crate) fn capture(exe: &Path, target: &Path) -> Result<bool> {
    use anyhow::Context;
    use std::process::Command;
    let window = Command::new("xdotool")
        .arg("getactivewindow")
        .output_with_timeout(std::time::Duration::from_secs(5))
        .context("starting xdotool (X11 capture requires xdotool)")?;
    if !window.status.success() {
        return Ok(false);
    }
    let id = String::from_utf8_lossy(&window.stdout).trim().to_owned();
    let pid = Command::new("xdotool")
        .args(["getwindowpid", &id])
        .output_with_timeout(std::time::Duration::from_secs(5))
        .context("finding foreground process")?;
    if !pid.status.success() {
        return Ok(false);
    }
    let pid = String::from_utf8_lossy(&pid.stdout)
        .trim()
        .parse::<u32>()
        .context("invalid foreground process id")?;
    let proc = PathBuf::from(format!("/proc/{pid}"));
    let matches = std::fs::read_link(proc.join("exe"))
        .ok()
        .is_some_and(|p| same_executable(&p, exe))
        || std::fs::read(proc.join("cmdline"))
            .ok()
            .is_some_and(|args| {
                args.split(|b| *b == 0)
                    .take(2)
                    .filter_map(|s| std::str::from_utf8(s).ok())
                    .any(|s| same_executable(Path::new(s), exe))
            });
    if !matches {
        return Ok(false);
    }
    let output = Command::new("import")
        .args(["-window", &id])
        .arg(target)
        .output_with_timeout(std::time::Duration::from_secs(5))
        .context("starting ImageMagick import")?;
    if !output.status.success() {
        anyhow::bail!(
            "ImageMagick capture failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(true)
}

#[cfg(target_os = "macos")]
pub(crate) fn capture(exe: &Path, target: &Path) -> Result<bool> {
    use anyhow::Context;
    use std::process::Command;
    // System Events provides the frontmost process and window bounds. This requires
    // Accessibility permission; screencapture also requires Screen Recording.
    let script = "tell application \"System Events\"\nset p to first application process whose frontmost is true\nset pidValue to unix id of p\nset {x, y} to position of front window of p\nset {w, h} to size of front window of p\nreturn (pidValue as text) & \",\" & (x as text) & \",\" & (y as text) & \",\" & (w as text) & \",\" & (h as text)\nend tell";
    let info = Command::new("osascript")
        .args(["-e", script])
        .output_with_timeout(std::time::Duration::from_secs(5))
        .context("querying the foreground window")?;
    if !info.status.success() {
        anyhow::bail!(
            "System Events: {}",
            String::from_utf8_lossy(&info.stderr).trim()
        );
    }
    let info = String::from_utf8_lossy(&info.stdout);
    let fields: Vec<i32> = info
        .trim()
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    if fields.len() != 5 || fields[3] < 360 || fields[4] < 360 {
        return Ok(false);
    }
    let path = Command::new("ps")
        .args(["-p", &fields[0].to_string(), "-o", "comm="])
        .output_with_timeout(std::time::Duration::from_secs(5))
        .context("finding foreground executable")?;
    if !path.status.success()
        || !same_executable(Path::new(String::from_utf8_lossy(&path.stdout).trim()), exe)
    {
        return Ok(false);
    }
    let rect = format!("{},{},{},{}", fields[1], fields[2], fields[3], fields[4]);
    let output = Command::new("screencapture")
        .args(["-x", "-R", &rect])
        .arg(target)
        .output_with_timeout(std::time::Duration::from_secs(5))
        .context("starting screencapture")?;
    if !output.status.success() {
        anyhow::bail!(
            "screencapture failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(true)
}
