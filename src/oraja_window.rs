//! Small, non-interactive native overlay for the current BMS selection.

#[cfg(windows)]
mod platform {
    use std::{
        ffi::c_void,
        mem::zeroed,
        ptr::{null, null_mut},
        sync::{mpsc, OnceLock},
        thread,
        time::Duration,
    };

    type Handle = *mut c_void;
    type WindowProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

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
    struct PaintStruct {
        dc: Handle,
        erase: i32,
        paint: Rect,
        restore: i32,
        inc_update: i32,
        reserved: [u8; 32],
    }
    #[repr(C)]
    struct WindowClass {
        style: u32,
        proc: Option<WindowProc>,
        class_extra: i32,
        window_extra: i32,
        instance: Handle,
        icon: Handle,
        cursor: Handle,
        background: Handle,
        menu_name: *const u16,
        class_name: *const u16,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WindowClass) -> u16;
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
        fn DefWindowProcW(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize;
        fn PeekMessageW(msg: *mut Msg, hwnd: Handle, min: u32, max: u32, remove: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn SetWindowLongPtrW(hwnd: Handle, index: i32, value: isize) -> isize;
        fn GetWindowLongPtrW(hwnd: Handle, index: i32) -> isize;
        fn SetLayeredWindowAttributes(hwnd: Handle, key: u32, alpha: u8, flags: u32) -> i32;
        fn SetWindowPos(
            hwnd: Handle,
            after: Handle,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            flags: u32,
        ) -> i32;
        fn ShowWindow(hwnd: Handle, command: i32) -> i32;
        fn InvalidateRect(hwnd: Handle, rect: *const Rect, erase: i32) -> i32;
        fn SystemParametersInfoW(action: u32, param: u32, data: Handle, flags: u32) -> i32;
        fn BeginPaint(hwnd: Handle, paint: *mut PaintStruct) -> Handle;
        fn EndPaint(hwnd: Handle, paint: *const PaintStruct) -> i32;
        fn FillRect(dc: Handle, rect: *const Rect, brush: Handle) -> i32;
        fn DrawTextW(dc: Handle, text: *const u16, count: i32, rect: *mut Rect, format: u32)
            -> i32;
        fn SetWindowRgn(hwnd: Handle, region: Handle, redraw: i32) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(color: u32) -> Handle;
        fn DeleteObject(object: Handle) -> i32;
        fn SetBkMode(dc: Handle, mode: i32) -> i32;
        fn SetTextColor(dc: Handle, color: u32) -> u32;
        fn CreateFontW(
            height: i32,
            width: i32,
            escapement: i32,
            orientation: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strikeout: u32,
            charset: u32,
            out_precision: u32,
            clip_precision: u32,
            quality: u32,
            pitch_family: u32,
            face: *const u16,
        ) -> Handle;
        fn SelectObject(dc: Handle, object: Handle) -> Handle;
        fn CreateRoundRectRgn(
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
            width: i32,
            height: i32,
        ) -> Handle;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> Handle;
    }

    const WIDTH: i32 = 360;
    const GWLP_USERDATA: i32 = -21;
    const WM_PAINT: u32 = 0x000f;
    const WM_ERASEBKGND: u32 = 0x0014;
    const DT_SINGLELINE: u32 = 0x20;
    const DT_END_ELLIPSIS: u32 = 0x8000;
    const DT_NOPREFIX: u32 = 0x800;

    struct State {
        text: String,
        height: i32,
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    fn rgb(r: u8, g: u8, b: u8) -> u32 {
        r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
    }

    unsafe extern "system" fn window_proc(hwnd: Handle, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
                let mut ps: PaintStruct = zeroed();
                let dc = BeginPaint(hwnd, &mut ps);
                if !state.is_null() && !dc.is_null() {
                    let state = &*state;
                    let bg = CreateSolidBrush(rgb(20, 24, 36));
                    FillRect(
                        dc,
                        &Rect {
                            left: 0,
                            top: 0,
                            right: WIDTH,
                            bottom: state.height,
                        },
                        bg,
                    );
                    DeleteObject(bg);
                    let accent = CreateSolidBrush(rgb(117, 200, 235));
                    FillRect(
                        dc,
                        &Rect {
                            left: 0,
                            top: 0,
                            right: 4,
                            bottom: state.height,
                        },
                        accent,
                    );
                    DeleteObject(accent);
                    SetBkMode(dc, 1);
                    let face = wide("Yu Gothic UI");
                    for (i, line) in state.text.lines().take(8).enumerate() {
                        let title = i == 0;
                        let font = CreateFontW(
                            if title { -17 } else { -15 },
                            0,
                            0,
                            0,
                            if title { 700 } else { 400 },
                            0,
                            0,
                            0,
                            1,
                            0,
                            0,
                            5,
                            0,
                            face.as_ptr(),
                        );
                        let old = SelectObject(dc, font);
                        SetTextColor(
                            dc,
                            if title {
                                rgb(245, 248, 255)
                            } else {
                                rgb(190, 212, 229)
                            },
                        );
                        let text = wide(line);
                        let top = 12 + i as i32 * 24;
                        let mut rect = Rect {
                            left: 16,
                            top,
                            right: WIDTH - 14,
                            bottom: top + 23,
                        };
                        DrawTextW(
                            dc,
                            text.as_ptr(),
                            -1,
                            &mut rect,
                            DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                        );
                        SelectObject(dc, old);
                        DeleteObject(font);
                    }
                }
                EndPaint(hwnd, &ps);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    pub fn show(text: Option<String>) {
        static SENDER: OnceLock<mpsc::Sender<Option<String>>> = OnceLock::new();
        let sender = SENDER.get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            thread::Builder::new()
                .name("oraja-selection-overlay".into())
                .spawn(move || run(rx))
                .ok();
            tx
        });
        let _ = sender.send(text);
    }

    fn run(rx: mpsc::Receiver<Option<String>>) {
        unsafe {
            let instance = GetModuleHandleW(null());
            let class_name = wide("RhythStatsOrajaSelectionOverlay");
            let class = WindowClass {
                style: 0,
                proc: Some(window_proc),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null_mut(),
                cursor: null_mut(),
                background: null_mut(),
                menu_name: null(),
                class_name: class_name.as_ptr(),
            };
            RegisterClassW(&class);
            // Tool window, always on top, translucent, click-through and non-activating.
            let hwnd = CreateWindowExW(
                0x00000008 | 0x00000020 | 0x00000080 | 0x00080000 | 0x08000000,
                class_name.as_ptr(),
                wide("").as_ptr(),
                0x80000000,
                0,
                0,
                WIDTH,
                48,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            if hwnd.is_null() {
                return;
            }
            let mut state = Box::new(State {
                text: String::new(),
                height: 48,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *state as *mut State) as isize);
            SetLayeredWindowAttributes(hwnd, 0, 235, 2);
            loop {
                let mut msg: Msg = zeroed();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, 1) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(Some(text)) if !text.trim().is_empty() => {
                        state.height = 24 + text.lines().count().clamp(1, 8) as i32 * 24;
                        state.text = text;
                        let mut work = Rect {
                            left: 0,
                            top: 0,
                            right: 1920,
                            bottom: 1080,
                        };
                        SystemParametersInfoW(0x0030, 0, &mut work as *mut Rect as Handle, 0);
                        SetWindowPos(
                            hwnd,
                            -1isize as Handle,
                            work.right - WIDTH - 16,
                            work.top + 16,
                            WIDTH,
                            state.height,
                            0x0010,
                        );
                        let region = CreateRoundRectRgn(0, 0, WIDTH + 1, state.height + 1, 14, 14);
                        if !region.is_null() && SetWindowRgn(hwnd, region, 1) == 0 {
                            DeleteObject(region);
                        }
                        InvalidateRect(hwnd, null(), 0);
                        ShowWindow(hwnd, 4);
                    }
                    Ok(_) => {
                        ShowWindow(hwnd, 0);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        }
    }
}

#[cfg(windows)]
pub use platform::show;

#[cfg(unix)]
pub fn show(text: Option<String>) {
    use std::{
        io::Write,
        process::{Command, Stdio},
        sync::{mpsc, OnceLock},
    };
    static SENDER: OnceLock<mpsc::Sender<Option<String>>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Option<String>>();
        std::thread::spawn(move || {
            let mut child = match Command::new("python3")
                .args(["-u", "-c", include_str!("oraja_window_unix.py")])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => child,
                Err(_) => return,
            };
            if let Some(mut input) = child.stdin.take() {
                while let Ok(text) = rx.recv() {
                    if writeln!(input, "{}", serde_json::to_string(&text).unwrap()).is_err() {
                        break;
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        });
        tx
    });
    let _ = sender.send(text);
}

#[cfg(not(any(windows, unix)))]
pub fn show(_text: Option<String>) {}
