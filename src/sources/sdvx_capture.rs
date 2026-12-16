//! Foreground window capture and local SDVX screenshot import.
use super::sdvx_frame::{self, Recognition};
use crate::model::{Import, Kind, Play, Source};
use anyhow::Result;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub struct Tracker {
    pub stage: Option<String>,
    pub now_playing: Option<String>,
    pub last_result: Option<(Play, PathBuf)>,
    seen: HashMap<PathBuf, (u64, SystemTime)>,
    last_select: Option<String>,
    pending: Option<PathBuf>,
    in_result: bool,
    absent: u8,
    cursor: usize,
    pending_records: Vec<Play>,
    warned: bool,
}
impl Tracker {
    pub(crate) fn acknowledge(&mut self) {
        self.pending_records.clear();
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending_records.is_empty()
    }

    pub fn scan(&mut self, exe: &Path, screenshots: &Path, running: bool) -> Result<Import> {
        if self.has_pending() {
            return Ok(Import {
                plays: self.pending_records.clone(),
                ..Import::default()
            });
        }
        let mut out = Import::default();
        self.last_result = None;
        if running {
            let frame = std::env::temp_dir().join(format!(
                "rhythstats-sdvx-{}-{}.png",
                std::process::id(),
                nanos()
            ));
            match capture(exe, &frame) {
                Ok(true) => {
                    let result = sdvx_frame::recognize(&frame);
                    match result {
                        Ok(data) => {
                            self.stage = data.scene.clone();
                            if self.stage.as_deref() == Some("select") {
                                if let Some(mut play) = make_play(&data, &frame) {
                                    let key = format!(
                                        "{}|{:?}|{:?}|{:?}",
                                        play.chart,
                                        play.score,
                                        play.exscore,
                                        play.lamp.as_ref().map(|l| l.rank)
                                    );
                                    if self.last_select.as_ref() != Some(&key) {
                                        play.id = format!("select-best-{:016x}", hash(&key));
                                        play.at = Some((nanos() / 1_000_000_000) as i64);
                                        out.plays.push(play);
                                        self.last_select = Some(key);
                                    }
                                }
                            } else {
                                self.last_select = None;
                            }
                            if data.scene.as_deref() != Some("play") {
                                self.now_playing = data.title.clone();
                            }
                            if self.stage.as_deref() == Some("result") {
                                self.absent = 0;
                                if !self.in_result {
                                    if self.pending.is_none() {
                                        if let Err(e) = std::fs::create_dir_all(screenshots) {
                                            self.notice(&mut out, &e.into());
                                        } else {
                                            self.pending = Some(
                                                screenshots.join(format!("sdvx-{}.png", nanos())),
                                            );
                                        }
                                    }
                                    if let Some(path) = self.pending.clone() {
                                        match save_normalized(&frame, &path, data.orientation) {
                                            Ok(()) => {
                                                if let Some(mut play) = make_play(&data, &path) {
                                                    let name = format!(
                                                        "{}-{}-{}.png",
                                                        safe_name(&play.title),
                                                        play.score.unwrap_or(0),
                                                        nanos()
                                                    );
                                                    let final_path = screenshots.join(name);
                                                    if std::fs::rename(&path, &final_path).is_ok() {
                                                        play.id = screenshot_id(&final_path);
                                                        if let Some(sig) = signature(&final_path) {
                                                            self.seen
                                                                .insert(final_path.clone(), sig);
                                                        }
                                                        self.last_result =
                                                            Some((play.clone(), final_path));
                                                        out.plays.push(play);
                                                        self.in_result = true;
                                                        self.pending = None;
                                                    }
                                                }
                                            }
                                            Err(e) => self.notice(&mut out, &e.into()),
                                        }
                                    }
                                }
                            } else {
                                self.absent = self.absent.saturating_add(1);
                                if self.absent >= 2 {
                                    self.in_result = false;
                                    self.pending = None;
                                }
                            }
                        }
                        Err(e) => self.notice(&mut out, &e),
                    }
                    let _ = std::fs::remove_file(&frame);
                }
                Ok(false) => {}
                Err(e) => self.notice(&mut out, &e),
            }
        } else {
            self.stage = None;
            self.now_playing = None;
            self.in_result = false;
            self.pending = None;
            self.absent = 0;
        }
        if let Ok(entries) = std::fs::read_dir(screenshots) {
            let mut files: Vec<_> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().and_then(|s| s.to_str()).is_some_and(|s| {
                        matches!(s.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg")
                    }) && !p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("sdvx-manual-"))
                        && self.seen.get(p) != signature(p).as_ref()
                        && self.pending.as_ref() != Some(p)
                })
                .collect();
            files.sort();
            if !files.is_empty() {
                let path = files[self.cursor % files.len()].clone();
                self.cursor = self.cursor.wrapping_add(1);
                // Invalid/partially written images remain eligible for later retry.
                if let Ok(data) = sdvx_frame::recognize(&path) {
                    if let Some(play) = make_play(&data, &path) {
                        if let Some(sig) = signature(&path) {
                            self.seen.insert(path, sig);
                        }
                        out.plays.push(play);
                    } else if let Some(sig) = signature(&path) {
                        self.seen.insert(path, sig);
                    }
                }
            }
        }
        self.pending_records.clone_from(&out.plays);
        Ok(out)
    }
    fn notice(&mut self, out: &mut Import, e: &anyhow::Error) {
        if !self.warned {
            out.notices.push(format!("SDVX capture unavailable: {e:#}"));
            self.warned = true;
        }
    }
}
fn nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}
fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}
fn signature(path: &Path) -> Option<(u64, SystemTime)> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()?))
}
fn screenshot_id(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    format!(
        "screenshot-{:016x}",
        hash(&canonical.to_string_lossy().to_lowercase())
    )
}
fn safe_name(title: &str) -> String {
    let s: String = title
        .chars()
        .take(80)
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_end_matches('.');
    if s.is_empty() {
        "Unknown".into()
    } else {
        s.into()
    }
}
fn save_normalized(src: &Path, dst: &Path, orientation: Option<u16>) -> Result<()> {
    sdvx_frame::normalized_frame(src, orientation.unwrap_or(0))?.save(dst)?;
    Ok(())
}
fn make_play(data: &Recognition, path: &Path) -> Option<Play> {
    let kind = match data.scene.as_deref() {
        Some("result") => Kind::Attempt,
        Some("select") => Kind::Snapshot,
        _ => return None,
    };
    let title = data
        .title
        .as_ref()
        .filter(|s| !s.trim().is_empty())?
        .clone();
    let difficulty = data.difficulty.as_ref()?.to_ascii_uppercase();
    let (diff, mode) = match difficulty.as_str() {
        "NOV" | "NOVICE" => (0, "NOV"),
        "ADV" | "ADVANCED" => (1, "ADV"),
        "EXH" | "EXHAUST" => (2, "EXH"),
        "APPEND" | "MXM" | "MAXIMUM" | "INFINITE" | "GRAVITY" | "HEAVENLY" | "VIVID" | "EXCEED" => {
            (3, "APPEND")
        }
        _ => return None,
    };
    let score = data.score.filter(|n| (0..=10_000_000).contains(n))?;
    let at = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    Some(Play {
        previous_best: None,
        source: Source::Sdvx,
        id: screenshot_id(path),
        chart: format!("{}:{title}:{diff}", title.len()),
        title,
        artist: data.artist.clone().unwrap_or_default(),
        mode: mode.into(),
        level: data.level.map(|n| n.to_string()).unwrap_or_default(),
        variant: String::new(),
        at,
        score: Some(score),
        exscore: data.exscore,
        max_score: Some(10_000_000),
        chart_score: None,
        accuracy: None,
        lamp: data.lamp.clone(),
        kind,
        misses: None,
        estimated_presses: None,
        estimated_seconds: None,
        total_notes: None,
        options: String::new(),
        bmz_rule: None,
        bmz_input: None,
    })
}
#[cfg(unix)]
pub(crate) fn same_executable(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    // Wine normally maps Z: to the Unix root. Never match just a basename
    // when deciding whether the foreground window may be captured.
    let value = left.to_string_lossy();
    let mapped = value
        .strip_prefix("Z:")
        .or_else(|| value.strip_prefix("z:"))
        .map(|s| PathBuf::from(s.replace('\\', "/")));
    let mapped = mapped.or_else(|| {
        let relative = value
            .strip_prefix(r"C:\")
            .or_else(|| value.strip_prefix(r"c:\"))?;
        let drive = right.ancestors().find(|dir| dir.ends_with("drive_c"))?;
        Some(drive.join(relative.replace('\\', "/")))
    });
    let left = mapped.as_deref().unwrap_or(left);
    left == right
        || (left.file_name() == right.file_name()
            && left.is_absolute()
            && right.is_absolute()
            && left
                .canonicalize()
                .is_ok_and(|path| right.canonicalize().is_ok_and(|r| path == r)))
}
#[cfg(windows)]
pub(crate) fn same_executable(left: &Path, right: &Path) -> bool {
    let left = left.to_string_lossy();
    let right = right.to_string_lossy();
    left.trim_start_matches(r"\\?\")
        .eq_ignore_ascii_case(right.trim_start_matches(r"\\?\"))
}
#[cfg(windows)]
pub(crate) fn capture(exe: &Path, target: &Path) -> Result<bool> {
    use anyhow::Context;
    use std::{ffi::c_void, os::windows::ffi::OsStringExt};
    type Handle = *mut c_void;
    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct Header {
        size: u32,
        width: i32,
        height: i32,
        planes: u16,
        bits: u16,
        compression: u32,
        image_size: u32,
        xppm: i32,
        yppm: i32,
        used: u32,
        important: u32,
    }
    #[repr(C)]
    struct Info {
        header: Header,
        colors: [u32; 3],
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> Handle;
        fn GetWindowThreadProcessId(w: Handle, p: *mut u32) -> u32;
        fn GetClientRect(w: Handle, r: *mut Rect) -> i32;
        fn ClientToScreen(w: Handle, p: *mut Point) -> i32;
        fn GetDC(w: Handle) -> Handle;
        fn ReleaseDC(w: Handle, dc: Handle) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn QueryFullProcessImageNameW(p: Handle, flags: u32, out: *mut u16, size: *mut u32) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(dc: Handle) -> Handle;
        fn CreateCompatibleBitmap(dc: Handle, w: i32, h: i32) -> Handle;
        fn SelectObject(dc: Handle, obj: Handle) -> Handle;
        fn BitBlt(
            dst: Handle,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            src: Handle,
            sx: i32,
            sy: i32,
            op: u32,
        ) -> i32;
        fn GetDIBits(
            dc: Handle,
            bmp: Handle,
            start: u32,
            lines: u32,
            bits: *mut c_void,
            info: *mut Info,
            usage: u32,
        ) -> i32;
        fn DeleteObject(h: Handle) -> i32;
        fn DeleteDC(h: Handle) -> i32;
    }
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return Ok(false);
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(0x1000, 0, pid);
        if process.is_null() {
            return Ok(false);
        }
        let mut buf = [0u16; 32768];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0
            || !same_executable(
                &PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])),
                exe,
            )
        {
            return Ok(false);
        }
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut pt = Point { x: 0, y: 0 };
        if GetClientRect(window, &mut rect) == 0 || ClientToScreen(window, &mut pt) == 0 {
            return Ok(false);
        }
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        if w < 360 || h < 360 || w > 8192 || h > 8192 {
            return Ok(false);
        }
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            anyhow::bail!("GetDC failed");
        }
        let mem = CreateCompatibleDC(dc);
        if mem.is_null() {
            ReleaseDC(std::ptr::null_mut(), dc);
            anyhow::bail!("CreateCompatibleDC failed");
        }
        let bmp = CreateCompatibleBitmap(dc, w, h);
        if bmp.is_null() {
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), dc);
            anyhow::bail!("CreateCompatibleBitmap failed");
        }
        let old = SelectObject(mem, bmp);
        let copied = BitBlt(mem, 0, 0, w, h, dc, pt.x, pt.y, 0x00cc0020);
        SelectObject(mem, old);
        let mut info = Info {
            header: Header {
                size: 40,
                width: w,
                height: -h,
                planes: 1,
                bits: 32,
                compression: 0,
                image_size: 0,
                xppm: 0,
                yppm: 0,
                used: 0,
                important: 0,
            },
            colors: [0; 3],
        };
        let mut pixels = vec![0u8; w as usize * h as usize * 4];
        let rows = if copied != 0 {
            GetDIBits(
                mem,
                bmp,
                0,
                h as u32,
                pixels.as_mut_ptr().cast(),
                &mut info,
                0,
            )
        } else {
            0
        };
        DeleteObject(bmp);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), dc);
        if rows != h {
            anyhow::bail!("capturing SDVX window failed");
        }
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        image::save_buffer(target, &pixels, w as u32, h as u32, image::ColorType::Rgba8)
            .context("saving SDVX frame")?;
        Ok(true)
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
include!("sdvx_capture_unix.rs");
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub(crate) fn capture(_: &Path, _: &Path) -> Result<bool> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(unix)]
    fn wine_paths_require_the_configured_game_directory() {
        let game = Path::new("/profile/drive_c/Games/game.exe");
        assert!(same_executable(Path::new(r"C:\Games\game.exe"), game));
        assert!(same_executable(
            Path::new(r"Z:\profile\drive_c\Games\game.exe"),
            game
        ));
        assert!(!same_executable(Path::new(r"C:\Other\game.exe"), game));
        assert!(!same_executable(Path::new("game.exe"), game));
    }

    #[test]
    fn screenshot_identity_is_stable_and_requires_valid_result() {
        let path = std::env::temp_dir().join(format!("rhythstats-sdvx-test-{}", nanos()));
        std::fs::write(&path, b"test").unwrap();
        let mut data = Recognition {
            scene: Some("result".into()),
            title: Some("Song".into()),
            difficulty: Some("EXH".into()),
            score: Some(9_876_543),
            exscore: Some(1234),
            ..Default::default()
        };
        let first = make_play(&data, &path).unwrap();
        let second = make_play(&data, &path).unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.chart, "4:Song:2");
        assert_eq!(first.exscore, Some(1234));
        data.score = Some(10_000_001);
        assert!(make_play(&data, &path).is_none());
        data.scene = Some("select".into());
        data.score = Some(1);
        assert_eq!(make_play(&data, &path).unwrap().kind, Kind::Snapshot);
        std::fs::remove_file(path).unwrap();
    }
}
