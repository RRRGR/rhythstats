//! Non-consuming F6 listener. Capture on the key edge, independently of the import loop.
use std::{
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

#[derive(Default)]
pub struct Hotkey {
    configuration: Option<(PathBuf, PathBuf)>,
    listener: Option<(Arc<Mutex<bool>>, Receiver<String>)>,
}

impl Hotkey {
    pub fn configure(&mut self, exe: &Path, dir: &Path) {
        let next = (!exe.as_os_str().is_empty() && !dir.as_os_str().is_empty())
            .then(|| (exe.to_owned(), dir.to_owned()));
        if self.configuration == next {
            return;
        }
        self.stop();
        self.configuration = next.clone();
        let Some((exe, dir)) = next else {
            return;
        };
        let running = Arc::new(Mutex::new(true));
        let active = running.clone();
        let (sender, errors) = mpsc::channel();
        thread::spawn(move || {
            let mut previous = key_down();
            while *active.lock().unwrap() {
                let down = key_down();
                if down && !previous {
                    if let Err(e) = save(&exe, &dir) {
                        let _ = sender.send(format!("F6: {e:#}"));
                    }
                }
                previous = down;
                thread::sleep(Duration::from_millis(30));
            }
        });
        self.listener = Some((running, errors));
    }

    pub fn error(&self) -> Option<String> {
        self.listener.as_ref()?.1.try_iter().last()
    }

    fn stop(&mut self) {
        if let Some((running, _)) = self.listener.take() {
            *running.lock().unwrap() = false;
        }
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        self.stop();
    }
}
#[cfg(windows)]
fn key_down() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(key: i32) -> i16;
    }
    const VK_F6: i32 = 0x75;
    unsafe { GetAsyncKeyState(VK_F6) < 0 }
}
#[cfg(target_os = "linux")]
mod x11 {
    use std::ffi::{c_char, c_int, c_ulong, c_void};
    #[link(name = "X11")]
    unsafe extern "C" {
        fn XOpenDisplay(name: *const c_char) -> *mut c_void;
        fn XCloseDisplay(display: *mut c_void) -> c_int;
        fn XKeysymToKeycode(display: *mut c_void, keysym: c_ulong) -> u8;
        fn XQueryKeymap(display: *mut c_void, keys: *mut c_char) -> c_int;
    }

    // Keep the connection local to the listener thread across polls.
    struct Display(*mut c_void);
    impl Drop for Display {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { XCloseDisplay(self.0) };
            }
        }
    }

    pub(super) fn key_down() -> bool {
        thread_local! {
            static DISPLAY: Display = Display(unsafe { XOpenDisplay(std::ptr::null()) });
        }
        DISPLAY.with(|display| {
            if display.0.is_null() {
                return false;
            }
            let code = unsafe { XKeysymToKeycode(display.0, 0xffc3) }; // XK_F6
            let mut keys = [0 as c_char; 32];
            unsafe { XQueryKeymap(display.0, keys.as_mut_ptr()) };
            code != 0 && (keys[code as usize / 8] as u8 & (1 << (code % 8))) != 0
        })
    }
}
#[cfg(target_os = "linux")]
use x11::key_down;
#[cfg(target_os = "macos")]
fn key_down() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: u32, key: u16) -> bool;
    }
    unsafe { CGEventSourceKeyState(0, 97) } // combined session, F6
}
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn key_down() -> bool {
    false
}

/// Capture the configured foreground game to a unique PNG in the screenshots folder.
pub fn save(
    exe: &std::path::Path,
    screenshots: &std::path::Path,
) -> anyhow::Result<std::path::PathBuf> {
    use anyhow::{bail, Context};
    if exe.as_os_str().is_empty() || screenshots.as_os_str().is_empty() {
        bail!("SDVX screenshot capture is not configured");
    }
    std::fs::create_dir_all(screenshots).context("creating SDVX screenshot folder")?;
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let target = screenshots.join(format!("sdvx-manual-{time}.png"));
    if !super::sdvx_capture::capture(exe, &target)? {
        bail!("The configured SDVX game must be in the foreground to capture a screenshot");
    }
    if let Some(orientation) = super::sdvx_frame::recognize(&target)?.orientation {
        super::sdvx_frame::normalized_frame(&target, orientation)?.save(&target)?;
    }
    Ok(target)
}
