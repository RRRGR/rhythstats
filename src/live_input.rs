//! Opt-in live input counters. Only selected bindings and aggregate counts are stored.
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Binding {
    Keyboard {
        scan: u16,
        extended: bool,
    },
    Controller {
        device: u32,
        button: u8,
    },
    ControllerAxis {
        device: u32,
        axis: u8,
        positive: bool,
    },
}

impl Binding {
    pub fn label(&self) -> String {
        match self {
            Binding::Keyboard { scan, extended } => keyboard_label(*scan, *extended),
            Binding::Controller { device, button } => format!(
                "Controller {} / Button {}",
                device + 1,
                u32::from(*button) + 1
            ),
            Binding::ControllerAxis {
                device,
                axis,
                positive,
            } => format!(
                "Controller {} / {} {}",
                device + 1,
                ["X", "Y", "Z", "R", "U", "V"]
                    .get(*axis as usize)
                    .unwrap_or(&"Axis"),
                if *positive { "+" } else { "−" }
            ),
        }
    }
}
#[cfg(windows)]
fn keyboard_label(scan: u16, extended: bool) -> String {
    #[link(name = "user32")]
    extern "system" {
        fn GetKeyNameTextW(lparam: i32, text: *mut u16, size: i32) -> i32;
    }
    let mut text = [0u16; 128];
    let lparam = (i32::from(scan) << 16) | if extended { 1 << 24 } else { 0 };
    let len = unsafe { GetKeyNameTextW(lparam, text.as_mut_ptr(), text.len() as i32) };
    if len > 0 {
        String::from_utf16_lossy(&text[..len as usize])
    } else {
        format!("Scan {scan:02X}{}", if extended { " E" } else { "" })
    }
}
#[cfg(not(windows))]
fn keyboard_label(scan: u16, extended: bool) -> String {
    format!("Scan {scan:02X}{}", if extended { " E" } else { "" })
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    pub enabled: bool,
    pub learning: Option<String>,
    pub bindings: BTreeMap<String, Binding>,
    pub counts_today: BTreeMap<String, u64>,
    pub counts_total: BTreeMap<String, u64>,
    pub held: BTreeMap<String, bool>,
    pub error: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    enabled: bool,
    bindings: BTreeMap<String, Binding>,
    daily: BTreeMap<NaiveDate, BTreeMap<String, u64>>,
    totals: BTreeMap<String, u64>,
}
pub(crate) fn acquire_storage(path: &std::path::Path) -> std::io::Result<fs::File> {
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(windows)]
    options.share_mode(0);
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        if unsafe { flock(file.as_raw_fd(), 2 | 4) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(file)
}

struct State {
    saved: Saved,
    learning: Option<String>,
    down: HashSet<Binding>,
    error: Option<String>,
    dirty: bool,
    stopped: bool,
    storage_available: bool,
    _storage_lease: Option<fs::File>,
}
#[derive(Clone)]
pub struct LiveInput(Arc<Mutex<State>>, Arc<Mutex<()>>);
impl LiveInput {
    pub fn start() -> Self {
        let path = crate::worker::data_dir().join("live-input.json");
        let (storage_lease, lease_error) = match acquire_storage(&path.with_extension("lock")) {
            Ok(lease) => (Some(lease), None),
            Err(e) => (
                None,
                Some(format!(
                    "Input storage is unavailable or in use by another instance: {e}"
                )),
            ),
        };
        let (mut saved, read_error) = match fs::read(&path) {
            Ok(data) => match serde_json::from_slice(&data) {
                Ok(saved) => (saved, None),
                Err(e) => (
                    Saved::default(),
                    Some(format!("Cannot read input data: {e}")),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Saved::default(), None),
            Err(e) => (
                Saved::default(),
                Some(format!("Cannot read input data: {e}")),
            ),
        };
        let storage_error = lease_error.or(read_error);
        let storage_available = storage_error.is_none();
        if !storage_available {
            saved.enabled = false;
        }
        let service = Self(
            Arc::new(Mutex::new(State {
                saved,
                learning: None,
                down: HashSet::new(),
                error: storage_error,
                dirty: false,
                stopped: false,
                storage_available,
                _storage_lease: storage_lease,
            })),
            Arc::new(Mutex::new(())),
        );
        let inner = service.clone();
        thread::spawn(move || capture(inner, path));
        service
    }
    pub fn set_enabled(&self, enabled: bool) {
        let mut s = self.0.lock().unwrap();
        s.saved.enabled = enabled && s.storage_available;
        if !enabled {
            s.down.clear();
            s.learning = None;
        }
        s.dirty = true;
    }
    pub fn learn(&self, slot: String) {
        self.0.lock().unwrap().learning = Some(slot);
    }
    pub fn cancel_learn(&self) {
        self.0.lock().unwrap().learning = None;
    }
    pub fn stop(&self) {
        self.0.lock().unwrap().stopped = true;
        save(self, &crate::worker::data_dir().join("live-input.json"));
    }
    pub fn clear_binding(&self, slot: &str) {
        let mut s = self.0.lock().unwrap();
        s.saved.bindings.remove(slot);
        if s.learning.as_deref() == Some(slot) {
            s.learning = None;
        }
        s.dirty = true;
    }
    pub fn count_on(&self, date: NaiveDate) -> u64 {
        self.0
            .lock()
            .unwrap()
            .saved
            .daily
            .get(&date)
            .map(|m| m.values().copied().sum())
            .unwrap_or(0)
    }
    pub fn snapshot(&self) -> Snapshot {
        let s = self.0.lock().unwrap();
        Snapshot {
            enabled: s.saved.enabled,
            learning: s.learning.clone(),
            bindings: s.saved.bindings.clone(),
            counts_today: s
                .saved
                .daily
                .get(&crate::model::today())
                .cloned()
                .unwrap_or_default(),
            counts_total: s.saved.totals.clone(),
            held: s
                .saved
                .bindings
                .iter()
                .map(|(slot, binding)| (slot.clone(), s.down.contains(binding)))
                .collect(),
            error: s.error.clone(),
        }
    }
    #[cfg(target_os = "linux")]
    fn release_controller(&self, id: u32) {
        self.0.lock().unwrap().down.retain(|binding| {
            !matches!(
                binding,
                Binding::Controller { device, .. } | Binding::ControllerAxis { device, .. }
                    if *device == id
            )
        });
    }

    fn transition(&self, binding: Binding, pressed: bool) {
        let mut s = self.0.lock().unwrap();
        if !s.saved.enabled || s.stopped {
            return;
        }
        if !pressed {
            s.down.remove(&binding);
            return;
        }
        if s.learning.is_none() && !s.saved.bindings.values().any(|value| value == &binding) {
            return;
        }
        if !s.down.insert(binding.clone()) {
            return;
        }
        if let Some(slot) = s.learning.take() {
            s.saved
                .bindings
                .retain(|key, value| key == &slot || value != &binding);
            s.saved.bindings.insert(slot, binding);
            s.dirty = true;
            return;
        }
        if let Some(slot) = s
            .saved
            .bindings
            .iter()
            .find_map(|(slot, value)| (value == &binding).then(|| slot.clone()))
        {
            *s.saved
                .daily
                .entry(crate::model::today())
                .or_default()
                .entry(slot.clone())
                .or_default() += 1;
            *s.saved.totals.entry(slot).or_default() += 1;
            s.dirty = true;
        }
    }
}

fn axis_direction(previous: u32, current: u32) -> Option<bool> {
    let mut delta = current as i64 - previous as i64;
    if previous < 4096 && current > 61439 {
        delta -= 65536;
    }
    if previous > 61439 && current < 4096 {
        delta += 65536;
    }
    (delta.abs() >= 512).then_some(delta > 0)
}

fn save(service: &LiveInput, path: &std::path::Path) {
    let _save_guard = service.1.lock().unwrap();
    let saved = {
        let mut s = service.0.lock().unwrap();
        if !s.dirty || !s.storage_available {
            return;
        }
        s.dirty = false;
        s.saved.clone()
    };
    let result = (|| -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_vec(&saved).map_err(std::io::Error::other)?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, data)?;
        replace_file(&temporary, path)
    })();
    if let Err(e) = result {
        let mut s = service.0.lock().unwrap();
        s.dirty = true;
        s.error = Some(format!("Input data: {e}"));
    }
}
#[cfg(windows)]
fn replace_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 1 | 8) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(not(windows))]
fn replace_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    fs::rename(from, to)
}

#[cfg(target_os = "linux")]
fn capture(service: LiveInput, path: std::path::PathBuf) {
    use std::{
        io::Read,
        os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    };

    extern "C" {
        fn ioctl(fd: i32, request: usize, ...) -> i32;
    }
    #[repr(C)]
    #[derive(Default)]
    struct AbsInfo {
        value: i32,
        minimum: i32,
        maximum: i32,
        fuzz: i32,
        flat: i32,
        resolution: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Event {
        seconds: std::ffi::c_long,
        microseconds: std::ffi::c_long,
        kind: u16,
        code: u16,
        value: i32,
    }
    struct Device {
        id: u32,
        file: fs::File,
        axes: [Option<i32>; 6],
        thresholds: [i64; 6],
    }
    let mut devices: Vec<Device> = Vec::new();
    let mut last_probe = Instant::now() - Duration::from_secs(3);
    let mut last_save = Instant::now();
    let mut held_axes: Vec<(Binding, Instant)> = Vec::new();
    loop {
        let (stopped, enabled) = {
            let state = service.0.lock().unwrap();
            (state.stopped, state.saved.enabled)
        };
        if stopped {
            save(&service, &path);
            break;
        }
        if enabled && last_probe.elapsed() >= Duration::from_secs(2) {
            last_probe = Instant::now();
            if let Ok(entries) = fs::read_dir("/dev/input") {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    let Some(id) = name
                        .strip_prefix("event")
                        .and_then(|s| s.parse::<u32>().ok())
                    else {
                        continue;
                    };
                    if devices.iter().any(|d| d.id == id) {
                        continue;
                    }
                    // Linux O_NONBLOCK, so stopping capture never waits on an idle device.
                    if let Ok(file) = fs::OpenOptions::new()
                        .read(true)
                        .custom_flags(0x800)
                        .open(entry.path())
                    {
                        devices.push(Device {
                            id,
                            file,
                            axes: [None; 6],
                            thresholds: [0; 6],
                        });
                    }
                }
            }
            if devices.is_empty() {
                service.0.lock().unwrap().error = Some(
                    "No readable input devices in /dev/input; check device permissions".into(),
                );
            } else {
                let mut state = service.0.lock().unwrap();
                if state.error.as_deref()
                    == Some("No readable input devices in /dev/input; check device permissions")
                {
                    state.error = None;
                }
            }
        }
        if enabled {
            devices.retain_mut(|device| loop {
                let mut event = Event::default();
                let bytes = unsafe {
                    std::slice::from_raw_parts_mut(
                        (&mut event as *mut Event).cast::<u8>(),
                        std::mem::size_of::<Event>(),
                    )
                };
                match device.file.read(bytes) {
                    Ok(n) if n == bytes.len() => {}
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    _ => {
                        service.release_controller(device.id);
                        held_axes.retain(|(binding, _)| {
                            !matches!(binding, Binding::ControllerAxis { device: id, .. } if *id == device.id)
                        });
                        return false;
                    }
                }
                if event.kind == 1 && event.value != 2 {
                    let binding = if event.code < 0x100 {
                        Binding::Keyboard {
                            scan: event.code,
                            extended: false,
                        }
                    } else if event.code < 0x200 {
                        Binding::Controller {
                            device: device.id,
                            button: (event.code - 0x100) as u8,
                        }
                    } else {
                        continue;
                    };
                    service.transition(binding, event.value != 0);
                } else if event.kind == 3 && event.code < 6 {
                    let axis = event.code as usize;
                    if device.thresholds[axis] == 0 {
                        let mut info = AbsInfo::default();
                        let request = 0x80184540usize + axis;
                        device.thresholds[axis] =
                            if unsafe { ioctl(device.file.as_raw_fd(), request, &mut info) } == 0 {
                                ((i64::from(info.maximum) - i64::from(info.minimum)) / 128).max(1)
                            } else {
                                512
                            };
                    }
                    if let Some(previous) = device.axes[axis] {
                        let delta = i64::from(event.value) - i64::from(previous);
                        if delta.abs() >= device.thresholds[axis] {
                            let binding = Binding::ControllerAxis {
                                device: device.id,
                                axis: axis as u8,
                                positive: delta > 0,
                            };
                            service.transition(binding.clone(), true);
                            held_axes.retain(|(held, _)| held != &binding);
                            held_axes.push((binding, Instant::now()));
                            device.axes[axis] = Some(event.value);
                        }
                    } else {
                        device.axes[axis] = Some(event.value);
                    }
                }
            });
            held_axes.retain(|(binding, time)| {
                if time.elapsed() >= Duration::from_millis(100) {
                    service.transition(binding.clone(), false);
                    false
                } else {
                    true
                }
            });
        } else {
            devices.clear();
            held_axes.clear();
        }
        if last_save.elapsed() >= Duration::from_secs(1) {
            save(&service, &path);
            last_save = Instant::now();
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(target_os = "macos")]
fn capture(service: LiveInput, path: std::path::PathBuf) {
    use std::{collections::HashMap, ffi::c_void, ptr};
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventSourceKeyState(state: u32, key: u16) -> bool;
        fn CGPreflightListenEventAccess() -> bool;
        fn CGRequestListenEventAccess() -> bool;
    }
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOHIDManagerCreate(allocator: *const c_void, options: u32) -> *mut c_void;
        fn IOHIDManagerSetDeviceMatching(manager: *mut c_void, matching: *const c_void);
        fn IOHIDManagerRegisterInputValueCallback(
            manager: *mut c_void,
            callback: extern "C" fn(*mut c_void, i32, *mut c_void, *mut c_void),
            context: *mut c_void,
        );
        fn IOHIDManagerScheduleWithRunLoop(
            manager: *mut c_void,
            run_loop: *mut c_void,
            mode: *const c_void,
        );
        fn IOHIDManagerOpen(manager: *mut c_void, options: u32) -> i32;
        fn IOHIDManagerClose(manager: *mut c_void, options: u32) -> i32;
        fn IOHIDValueGetElement(value: *mut c_void) -> *mut c_void;
        fn IOHIDValueGetIntegerValue(value: *mut c_void) -> isize;
        fn IOHIDElementGetDevice(element: *mut c_void) -> *mut c_void;
        fn IOHIDElementGetUsagePage(element: *mut c_void) -> u32;
        fn IOHIDElementGetUsage(element: *mut c_void) -> u32;
        fn IOHIDElementGetLogicalMin(element: *mut c_void) -> isize;
        fn IOHIDElementGetLogicalMax(element: *mut c_void) -> isize;
        fn IOHIDDeviceGetProperty(device: *mut c_void, key: *const c_void) -> *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: bool) -> i32;
        fn CFRelease(object: *const c_void);
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            text: *const i8,
            encoding: u32,
        ) -> *const c_void;
        fn CFNumberGetValue(number: *const c_void, kind: i32, value: *mut c_void) -> bool;
    }
    struct HidState {
        service: LiveInput,
        devices: HashMap<usize, u32>,
        axes: HashMap<(u32, u8), isize>,
        held_axes: Vec<(Binding, Instant)>,
    }
    extern "C" fn input(context: *mut c_void, result: i32, _: *mut c_void, value: *mut c_void) {
        if result != 0 || context.is_null() || value.is_null() {
            return;
        }
        let state = unsafe { &mut *(context as *mut HidState) };
        if !state.service.0.lock().unwrap().saved.enabled {
            return;
        }
        let element = unsafe { IOHIDValueGetElement(value) };
        if element.is_null() {
            return;
        }
        let page = unsafe { IOHIDElementGetUsagePage(element) };
        let usage = unsafe { IOHIDElementGetUsage(element) };
        if !(page == 9 && (1..=256).contains(&usage) || page == 1 && (0x30..=0x35).contains(&usage))
        {
            return;
        }
        let device = unsafe { IOHIDElementGetDevice(element) };
        if device.is_null() {
            return;
        }
        let property = |name: &[u8]| -> Option<i32> {
            let key =
                unsafe { CFStringCreateWithCString(ptr::null(), name.as_ptr().cast(), 0x08000100) };
            if key.is_null() {
                return None;
            }
            let number = unsafe { IOHIDDeviceGetProperty(device, key) };
            let mut value = 0i32;
            let ok = !number.is_null()
                && unsafe { CFNumberGetValue(number, 3, (&mut value as *mut i32).cast()) };
            unsafe {
                CFRelease(key);
            }
            ok.then_some(value)
        };
        if property(b"PrimaryUsagePage\0") != Some(1)
            || !matches!(property(b"PrimaryUsage\0"), Some(4 | 5 | 8))
        {
            return;
        }
        let device = device as usize;
        let next = state.devices.len() as u32;
        let id = *state.devices.entry(device).or_insert(next);
        let current = unsafe { IOHIDValueGetIntegerValue(value) };
        if page == 9 {
            state.service.transition(
                Binding::Controller {
                    device: id,
                    button: (usage - 1) as u8,
                },
                current != 0,
            );
        } else {
            let axis = (usage - 0x30) as u8;
            let range = unsafe { IOHIDElementGetLogicalMax(element) }
                .saturating_sub(unsafe { IOHIDElementGetLogicalMin(element) });
            if let Some(previous) = state.axes.get(&(id, axis)).copied() {
                let delta = (current as i64) - (previous as i64);
                if delta.unsigned_abs() >= (range.max(1) as u64 / 128).max(1) {
                    let binding = Binding::ControllerAxis {
                        device: id,
                        axis,
                        positive: delta > 0,
                    };
                    state.service.transition(binding.clone(), true);
                    state.held_axes.retain(|(held, _)| held != &binding);
                    state.held_axes.push((binding, Instant::now()));
                    state.axes.insert((id, axis), current);
                }
            } else {
                state.axes.insert((id, axis), current);
            }
        }
    }
    let mut hid = HidState {
        service: service.clone(),
        devices: HashMap::new(),
        axes: HashMap::new(),
        held_axes: Vec::new(),
    };
    let manager = unsafe { IOHIDManagerCreate(ptr::null(), 0) };
    if !manager.is_null() {
        unsafe {
            IOHIDManagerSetDeviceMatching(manager, ptr::null());
            IOHIDManagerRegisterInputValueCallback(
                manager,
                input,
                (&mut hid as *mut HidState).cast(),
            );
            IOHIDManagerScheduleWithRunLoop(manager, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
        }
    }
    let mut previous = [false; 128];
    let mut last_save = Instant::now();
    let mut last_check = Instant::now() - Duration::from_secs(2);
    let mut authorized = false;
    let mut was_enabled = false;
    loop {
        let (stopped, enabled) = {
            let state = service.0.lock().unwrap();
            (state.stopped, state.saved.enabled)
        };
        if stopped {
            save(&service, &path);
            break;
        }
        if !manager.is_null() && enabled != was_enabled {
            if enabled {
                if unsafe { IOHIDManagerOpen(manager, 0) } != 0 {
                    service.0.lock().unwrap().error =
                        Some("Could not open controller input devices".into());
                }
            } else {
                unsafe { IOHIDManagerClose(manager, 0) };
                hid.axes.clear();
                hid.held_axes.clear();
            }
        }
        if enabled && !manager.is_null() {
            unsafe {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.0, false);
            }
            hid.held_axes.retain(|(binding, time)| {
                if time.elapsed() >= Duration::from_millis(100) {
                    service.transition(binding.clone(), false);
                    false
                } else {
                    true
                }
            });
        }
        if enabled && !was_enabled && !unsafe { CGPreflightListenEventAccess() } {
            unsafe { CGRequestListenEventAccess() };
        }
        was_enabled = enabled;
        if enabled && last_check.elapsed() >= Duration::from_secs(1) {
            last_check = Instant::now();
            authorized = unsafe { CGPreflightListenEventAccess() };
            let mut state = service.0.lock().unwrap();
            const ERROR: &str =
                "Input Monitoring permission is required for global keyboard capture";
            if !authorized {
                state.error = Some(ERROR.into());
            } else if state.error.as_deref() == Some(ERROR) {
                state.error = None;
            }
        }
        if enabled && authorized {
            for (key, was_down) in previous.iter_mut().enumerate() {
                let down = unsafe { CGEventSourceKeyState(0, key as u16) };
                if down != *was_down {
                    service.transition(
                        Binding::Keyboard {
                            scan: key as u16,
                            extended: false,
                        },
                        down,
                    );
                    *was_down = down;
                }
            }
        } else {
            previous.fill(false);
        }
        if last_save.elapsed() >= Duration::from_secs(1) {
            save(&service, &path);
            last_save = Instant::now();
        }
        thread::sleep(Duration::from_millis(10));
    }
    if !manager.is_null() {
        unsafe {
            if was_enabled {
                IOHIDManagerClose(manager, 0);
            }
            CFRelease(manager);
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn capture(service: LiveInput, path: std::path::PathBuf) {
    service.0.lock().unwrap().error =
        Some("Global input capture is unavailable on this platform".into());
    loop {
        if service.0.lock().unwrap().stopped {
            save(&service, &path);
            break;
        }
        save(&service, &path);
        thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(windows)]
fn capture(service: LiveInput, path: std::path::PathBuf) {
    use std::{
        ffi::c_void,
        mem::{size_of, zeroed},
        ptr::null_mut,
    };
    type Handle = *mut c_void;
    #[repr(C)]
    struct RawDevice {
        usage_page: u16,
        usage: u16,
        flags: u32,
        target: Handle,
    }
    #[repr(C)]
    struct RawHeader {
        kind: u32,
        size: u32,
        device: Handle,
        wparam: usize,
    }
    #[repr(C)]
    struct RawKeyboard {
        make: u16,
        flags: u16,
        reserved: u16,
        vkey: u16,
        message: u32,
        extra: u32,
    }
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct Msg {
        hwnd: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        point: Point,
        private: u32,
    }
    #[repr(C)]
    struct JoyInfo {
        size: u32,
        flags: u32,
        x: u32,
        y: u32,
        z: u32,
        r: u32,
        u: u32,
        v: u32,
        buttons: u32,
        button_number: u32,
        pov: u32,
        reserved1: u32,
        reserved2: u32,
    }
    #[repr(C)]
    struct JoyCaps {
        mid: u16,
        pid: u16,
        name: [u16; 32],
        xmin: u32,
        xmax: u32,
        ymin: u32,
        ymax: u32,
        zmin: u32,
        zmax: u32,
        buttons: u32,
        period_min: u32,
        period_max: u32,
        rmin: u32,
        rmax: u32,
        umin: u32,
        umax: u32,
        vmin: u32,
        vmax: u32,
        caps: u32,
        max_axes: u32,
        axes: u32,
        max_buttons: u32,
        regkey: [u16; 32],
        oem: [u16; 260],
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterRawInputDevices(devices: *const RawDevice, count: u32, size: u32) -> i32;
        fn GetRegisteredRawInputDevices(devices: *mut RawDevice, count: *mut u32, size: u32)
            -> u32;
        fn GetRawInputData(
            raw: Handle,
            command: u32,
            data: *mut c_void,
            size: *mut u32,
            header_size: u32,
        ) -> u32;
        fn PeekMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32, remove: u32) -> i32;
        fn DefWindowProcW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize;
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Handle,
            menu: Handle,
            instance: Handle,
            param: Handle,
        ) -> Handle;
    }
    #[link(name = "winmm")]
    extern "system" {
        fn joyGetPosEx(id: u32, info: *mut JoyInfo) -> u32;
        fn joyGetDevCapsW(id: usize, caps: *mut JoyCaps, size: u32) -> u32;
    }
    unsafe fn keyboard_owner() -> Result<Option<Handle>, ()> {
        let mut count = 0;
        let size = size_of::<RawDevice>() as u32;
        if GetRegisteredRawInputDevices(null_mut(), &mut count, size) == u32::MAX {
            return Err(());
        }
        if count == 0 {
            return Ok(None);
        }
        let mut devices: Vec<RawDevice> = Vec::with_capacity(count as usize);
        let read = GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, size);
        if read == u32::MAX {
            return Err(());
        }
        devices.set_len(read as usize);
        Ok(devices
            .iter()
            .find(|d| d.usage_page == 1 && d.usage == 6)
            .map(|d| d.target))
    }
    unsafe {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            -3isize as Handle,
            null_mut(),
            null_mut(),
            null_mut(),
        );
        if hwnd.is_null() {
            service.0.lock().unwrap().error = Some("Could not create input window".into());
            return;
        }
        let mut registered = false;
        let mut previous = [0u32; 16];
        let mut next_probe = [Instant::now(); 16];
        let mut previous_axes: [Option<[u32; 6]>; 16] = [None; 16];
        let mut ranges: [Option<([(u32, u32); 6], u8)>; 16] = [None; 16];
        let mut axis_held: Vec<(Binding, Instant)> = Vec::new();
        let mut last_save = Instant::now();
        let mut registration_attempt = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        let mut last_enabled = false;
        let mut last_owner_check = Instant::now();
        loop {
            let stopped = service.0.lock().unwrap().stopped;
            if stopped {
                if matches!(keyboard_owner(), Ok(Some(owner)) if owner == hwnd) {
                    let device = RawDevice {
                        usage_page: 1,
                        usage: 6,
                        flags: 1,
                        target: null_mut(),
                    };
                    RegisterRawInputDevices(&device, 1, size_of::<RawDevice>() as u32);
                }
                save(&service, &path);
                break;
            }
            let enabled = service.0.lock().unwrap().saved.enabled;
            if enabled != last_enabled {
                previous.fill(0);
                previous_axes.fill(None);
                ranges.fill(None);
                next_probe.fill(Instant::now());
                axis_held.clear();
                last_enabled = enabled;
                registration_attempt = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
            }
            if registered && enabled && last_owner_check.elapsed() >= Duration::from_secs(1) {
                last_owner_check = Instant::now();
                if !matches!(keyboard_owner(), Ok(Some(owner)) if owner == hwnd) {
                    registered = false;
                    service.0.lock().unwrap().error =
                        Some("Keyboard input was registered by another window".into());
                }
            }
            if enabled != registered && registration_attempt.elapsed() >= Duration::from_secs(1) {
                registration_attempt = Instant::now();
                let owner = keyboard_owner();
                let can_change = match owner {
                    Ok(None) => true,
                    Ok(Some(owner)) => owner == hwnd,
                    Err(()) => false,
                };
                if !can_change {
                    if !enabled {
                        registered = false;
                    }
                    service.0.lock().unwrap().error =
                        Some("Keyboard input is already registered by another window".into());
                } else if !enabled && matches!(owner, Ok(None)) {
                    registered = false;
                } else {
                    let device = RawDevice {
                        usage_page: 1,
                        usage: 6,
                        flags: if enabled { 0x100 } else { 1 },
                        target: if enabled { hwnd } else { null_mut() },
                    };
                    if RegisterRawInputDevices(&device, 1, size_of::<RawDevice>() as u32) != 0 {
                        registered = enabled;
                    } else {
                        service.0.lock().unwrap().error =
                            Some("Could not register keyboard input".into());
                    }
                }
            }
            let mut msg: Msg = zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, 1) != 0 {
                if msg.message == 0x00ff && enabled {
                    let mut bytes = [0u64; 32];
                    let mut size = size_of::<[u64; 32]>() as u32;
                    if GetRawInputData(
                        msg.lparam as Handle,
                        0x10000003,
                        bytes.as_mut_ptr().cast(),
                        &mut size,
                        size_of::<RawHeader>() as u32,
                    ) != u32::MAX
                    {
                        let header = &*(bytes.as_ptr() as *const RawHeader);
                        if header.kind == 1
                            && size as usize >= size_of::<RawHeader>() + size_of::<RawKeyboard>()
                        {
                            let key = &*((bytes.as_ptr() as *const u8).add(size_of::<RawHeader>())
                                as *const RawKeyboard);
                            if key.make != 0 && key.vkey != 255 {
                                service.transition(
                                    Binding::Keyboard {
                                        scan: key.make,
                                        extended: key.flags & 6 != 0,
                                    },
                                    key.flags & 1 == 0,
                                );
                            }
                        }
                    }
                }
                DefWindowProcW(msg.hwnd, msg.message, msg.wparam, msg.lparam);
            }
            if enabled {
                let now = Instant::now();
                for device in 0..16u32 {
                    if now < next_probe[device as usize] {
                        continue;
                    }
                    let mut info: JoyInfo = zeroed();
                    info.size = size_of::<JoyInfo>() as u32;
                    info.flags = 0xff;
                    if joyGetPosEx(device, &mut info) == 0 {
                        if ranges[device as usize].is_none() {
                            let mut caps: JoyCaps = zeroed();
                            if joyGetDevCapsW(
                                device as usize,
                                &mut caps,
                                size_of::<JoyCaps>() as u32,
                            ) != 0
                            {
                                continue;
                            }
                            let mask = 3
                                | if caps.caps & 1 != 0 { 4 } else { 0 }
                                | if caps.caps & 2 != 0 { 8 } else { 0 }
                                | if caps.caps & 4 != 0 { 16 } else { 0 }
                                | if caps.caps & 8 != 0 { 32 } else { 0 };
                            ranges[device as usize] = Some((
                                [
                                    (caps.xmin, caps.xmax),
                                    (caps.ymin, caps.ymax),
                                    (caps.zmin, caps.zmax),
                                    (caps.rmin, caps.rmax),
                                    (caps.umin, caps.umax),
                                    (caps.vmin, caps.vmax),
                                ],
                                mask,
                            ));
                        }
                        let (axis_ranges, mask) = ranges[device as usize].unwrap();
                        let raw = [info.x, info.y, info.z, info.r, info.u, info.v];
                        let mut values = [0; 6];
                        for i in 0..values.len() {
                            let (min, max) = axis_ranges[i];
                            if max > min {
                                values[i] = (((raw[i].clamp(min, max) - min) as u64 * 65535)
                                    / (max - min) as u64)
                                    as u32;
                            }
                        }
                        if let Some(mut prior) = previous_axes[device as usize] {
                            for axis in 0..values.len() {
                                if mask & (1 << axis) == 0 {
                                    continue;
                                }
                                if let Some(positive) = axis_direction(prior[axis], values[axis]) {
                                    prior[axis] = values[axis];
                                    let binding = Binding::ControllerAxis {
                                        device,
                                        axis: axis as u8,
                                        positive,
                                    };
                                    axis_held.retain(|(held, _)| {
                                        if matches!(held, Binding::ControllerAxis { device: d, axis: a, positive: p } if *d == device && *a == axis as u8 && *p != positive) {
                                            service.transition(held.clone(), false);
                                            false
                                        } else { true }
                                    });
                                    service.transition(binding.clone(), true);
                                    if let Some((_, at)) =
                                        axis_held.iter_mut().find(|(b, _)| b == &binding)
                                    {
                                        *at = Instant::now();
                                    } else {
                                        axis_held.push((binding, Instant::now()));
                                    }
                                }
                            }
                            previous_axes[device as usize] = Some(prior);
                        } else {
                            previous_axes[device as usize] = Some(values);
                        }
                        let changed = previous[device as usize] ^ info.buttons;
                        for button in 0..32u8 {
                            if changed & (1u32 << button) != 0 {
                                service.transition(
                                    Binding::Controller { device, button },
                                    info.buttons & (1u32 << button) != 0,
                                );
                            }
                        }
                        previous[device as usize] = info.buttons;
                    } else {
                        next_probe[device as usize] = now + Duration::from_secs(1);
                        ranges[device as usize] = None;
                        previous_axes[device as usize] = None;
                        axis_held.retain(|(binding, _)| {
                            if matches!(binding, Binding::ControllerAxis { device: d, .. } if *d == device) { service.transition(binding.clone(), false); false } else { true }
                        });
                        let old = std::mem::take(&mut previous[device as usize]);
                        for button in 0..32u8 {
                            if old & (1u32 << button) != 0 {
                                service.transition(Binding::Controller { device, button }, false);
                            }
                        }
                    }
                }
                axis_held.retain(|(binding, at)| {
                    if at.elapsed() >= Duration::from_millis(120) {
                        service.transition(binding.clone(), false);
                        false
                    } else {
                        true
                    }
                });
            }
            if last_save.elapsed() >= Duration::from_secs(1) {
                save(&service, &path);
                last_save = Instant::now();
            }
            thread::sleep(Duration::from_millis(if enabled { 8 } else { 100 }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn service() -> LiveInput {
        LiveInput(
            Arc::new(Mutex::new(State {
                saved: Saved {
                    enabled: true,
                    ..Saved::default()
                },
                learning: None,
                down: HashSet::new(),
                error: None,
                dirty: false,
                stopped: false,
                storage_available: true,
                _storage_lease: None,
            })),
            Arc::new(Mutex::new(())),
        )
    }
    fn key(scan: u16) -> Binding {
        Binding::Keyboard {
            scan,
            extended: false,
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn disconnected_controller_releases_held_buttons() {
        let input = service();
        let button = Binding::Controller { device: 3, button: 1 };
        input.learn("button".into());
        input.transition(button.clone(), true);
        assert!(input.snapshot().held["button"]);
        input.release_controller(3);
        assert!(!input.snapshot().held["button"]);
        input.transition(button, true);
        assert_eq!(input.count_on(crate::model::today()), 1);
    }

    #[test]
    fn learns_and_counts_only_new_presses() {
        let input = service();
        input.learn("key".into());
        input.transition(key(1), true);
        input.transition(key(1), true);
        assert_eq!(input.count_on(crate::model::today()), 0);
        input.transition(key(1), false);
        input.transition(key(1), true);
        input.transition(key(1), true);
        input.transition(key(2), true);
        assert_eq!(input.count_on(crate::model::today()), 1);
        assert!(input.snapshot().held["key"]);
        input.transition(key(1), false);
        assert!(!input.snapshot().held["key"]);
    }
    #[test]
    fn duplicate_binding_moves_and_dates_remain_distinct() {
        let input = service();
        input.learn("one".into());
        input.transition(key(1), true);
        input.transition(key(1), false);
        input.learn("two".into());
        input.transition(key(1), true);
        input.transition(key(1), false);
        assert!(!input.snapshot().bindings.contains_key("one"));
        input.transition(key(1), true);
        let yesterday = crate::model::today().pred_opt().unwrap();
        assert_eq!(input.count_on(yesterday), 0);
        assert_eq!(input.count_on(crate::model::today()), 1);
    }
    #[test]
    fn axis_direction_ignores_noise_and_handles_wrap() {
        assert_eq!(axis_direction(10000, 10400), None);
        assert_eq!(axis_direction(10000, 11000), Some(true));
        assert_eq!(axis_direction(10000, 9000), Some(false));
        assert_eq!(axis_direction(65000, 200), Some(true));
        assert_eq!(axis_direction(200, 65000), Some(false));
    }
    #[test]
    fn axis_repeated_motion_counts_once_until_release() {
        let input = service();
        let axis = Binding::ControllerAxis {
            device: 0,
            axis: 0,
            positive: true,
        };
        input.learn("knob".into());
        input.transition(axis.clone(), true);
        input.transition(axis.clone(), false);
        input.transition(axis.clone(), true);
        input.transition(axis.clone(), true);
        assert_eq!(input.count_on(crate::model::today()), 1);
        input.transition(axis.clone(), false);
        input.transition(axis, true);
        assert_eq!(input.count_on(crate::model::today()), 2);
    }
    #[cfg(windows)]
    #[test]
    fn storage_lease_excludes_another_instance_until_released() {
        let path = std::env::temp_dir().join(format!(
            "rhythstats-input-lease-test-{}.lock",
            std::process::id()
        ));
        let first = acquire_storage(&path).unwrap();
        assert!(acquire_storage(&path).is_err());
        drop(first);
        assert!(acquire_storage(&path).is_ok());
        let _ = fs::remove_file(path);
    }
    #[test]
    fn persistence_round_trip_contains_only_aggregates() {
        let input = service();
        input.learn("key".into());
        input.transition(key(1), true);
        input.transition(key(1), false);
        input.transition(key(1), true);
        let path =
            std::env::temp_dir().join(format!("rhythstats-input-test-{}.json", std::process::id()));
        save(&input, &path);
        let saved: Saved = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved.totals["key"], 1);
        assert_eq!(saved.daily[&crate::model::today()]["key"], 1);
        let _ = fs::remove_file(path);
    }
}
