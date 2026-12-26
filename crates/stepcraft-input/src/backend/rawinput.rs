//! Windows per-device mouse motion via Raw Input (cfg(windows)).
//!
//! A thread owns a message-only window (system class `"Message"`, so no
//! window class or GDI is needed), registers for mouse raw input with
//! `RIDEV_INPUTSINK | RIDEV_DEVNOTIFY` and forwards each `WM_INPUT` packet's
//! relative motion with its device handle. Device paths from
//! `GetRawInputDeviceInfoW(RIDI_DEVICENAME)` carry `VID_xxxx&PID_xxxx`.
//!
//! The handle is also SDL3's mouse id on Windows (`SDL_MouseID` is the raw
//! input handle cast to 32 bits), so the game can match SDL's mouse names.
//! SDL only registers mouse raw input in relative mode, which StepStream never
//! uses, so the two registrations don't fight. Legacy mouse messages are not
//! suppressed: the pointer and SDL's normal mouse events keep working.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HANDLE, HWND};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices,
    HRAWINPUT, MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER,
    RIDEV_DEVNOTIFY, RIDEV_INPUTSINK, RIDI_DEVICENAME, RID_INPUT, RIM_TYPEMOUSE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, TranslateMessage, HWND_MESSAGE, MSG, WM_INPUT,
    WM_INPUT_DEVICE_CHANGE,
};

use crate::mouse::{parse_vid_pid, MouseInfo, MouseMotion, MouseSource};

/// Raw Input mouse reader. See the module docs.
pub struct RawInputMice {
    devices: Vec<MouseInfo>,
    shared: Arc<Mutex<Vec<MouseInfo>>>,
    rx: Receiver<MouseMotion>,
}

impl RawInputMice {
    /// Starts the reader thread; fails if the window or registration fails.
    pub fn start() -> Result<Self, String> {
        let shared = Arc::new(Mutex::new(list_mice()));
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let list = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("rawinput-mice".into())
            .spawn(move || {
                let hwnd = match open_window() {
                    Ok(h) => {
                        let _ = ready_tx.send(Ok(()));
                        h
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                pump(hwnd, &tx, &list);
            })
            .map_err(|e| e.to_string())?;
        ready_rx
            .recv()
            .map_err(|_| "raw input thread exited".to_string())??;
        let devices = shared.lock().map(|d| d.clone()).unwrap_or_default();
        Ok(RawInputMice {
            devices,
            shared,
            rx,
        })
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Creates a message-only window and registers it for mouse raw input.
fn open_window() -> Result<HWND, String> {
    let class = wide("Message");
    // SAFETY: plain Win32 calls with valid, NUL-terminated UTF-16 strings that
    // outlive the call; HWND_MESSAGE makes a message-only window owned by
    // this thread, which only ever touches it from here.
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed".into());
        }
        let rid = RAWINPUTDEVICE {
            usUsagePage: 0x01, // generic desktop
            usUsage: 0x02,     // mouse
            dwFlags: RIDEV_INPUTSINK | RIDEV_DEVNOTIFY,
            hwndTarget: hwnd,
        };
        if RegisterRawInputDevices(&rid, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            return Err("RegisterRawInputDevices failed".into());
        }
        Ok(hwnd)
    }
}

/// The thread's message loop: forwards motion, refreshes the device list on
/// hotplug. Ends when the receiver is dropped.
fn pump(hwnd: HWND, tx: &mpsc::Sender<MouseMotion>, list: &Mutex<Vec<MouseInfo>>) {
    // SAFETY: MSG is plain data; zeroed is a valid initial value.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        // SAFETY: `msg` is a valid out pointer; `hwnd` belongs to this thread.
        let r = unsafe { GetMessageW(&mut msg, hwnd, 0, 0) };
        if r <= 0 {
            return;
        }
        match msg.message {
            WM_INPUT => {
                if let Some(m) = read_motion(msg.lParam as HRAWINPUT) {
                    if tx.send(m).is_err() {
                        return;
                    }
                }
            }
            WM_INPUT_DEVICE_CHANGE => {
                if let Ok(mut l) = list.lock() {
                    *l = list_mice();
                }
            }
            _ => {}
        }
        // SAFETY: `msg` came from GetMessageW. Dispatching lets the default
        // window procedure release WM_INPUT's buffer.
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Relative motion in one WM_INPUT packet (None for absolute devices such as
/// touch screens and tablets, or non-mouse input).
fn read_motion(h: HRAWINPUT) -> Option<MouseMotion> {
    // SAFETY: RAWINPUT is plain data; GetRawInputData writes at most `size`
    // bytes into it and returns the count or u32::MAX on error. A mouse
    // packet always fits in one RAWINPUT.
    unsafe {
        let mut raw: RAWINPUT = std::mem::zeroed();
        let mut size = std::mem::size_of::<RAWINPUT>() as u32;
        let n = GetRawInputData(
            h,
            RID_INPUT,
            (&mut raw as *mut RAWINPUT).cast(),
            &mut size,
            std::mem::size_of::<RAWINPUTHEADER>() as u32,
        );
        if n == u32::MAX || raw.header.dwType != RIM_TYPEMOUSE {
            return None;
        }
        let m = raw.data.mouse;
        if m.usFlags & MOUSE_MOVE_ABSOLUTE != 0 || (m.lLastX == 0 && m.lLastY == 0) {
            return None;
        }
        Some(MouseMotion {
            backend_id: handle_id(raw.header.hDevice),
            dx: m.lLastX as f32,
            dy: m.lLastY as f32,
        })
    }
}

/// SDL3's mouse id for a raw-input handle: the handle truncated to 32 bits.
fn handle_id(h: HANDLE) -> u64 {
    u64::from(h as usize as u32)
}

/// Every raw-input mouse with its device path and VID/PID.
fn list_mice() -> Vec<MouseInfo> {
    let mut out = Vec::new();
    let item = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0u32;
    // SAFETY: a null list pointer asks for the device count only.
    if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, item) } == u32::MAX {
        return out;
    }
    // SAFETY: RAWINPUTDEVICELIST is plain data.
    let mut list = vec![unsafe { std::mem::zeroed::<RAWINPUTDEVICELIST>() }; count as usize];
    // SAFETY: `list` holds `count` entries; the call writes at most that many
    // and returns how many it wrote.
    let n = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut count, item) };
    if n == u32::MAX {
        return out;
    }
    list.truncate(n as usize);
    for d in list.iter().filter(|d| d.dwType == RIM_TYPEMOUSE) {
        let path = device_name(d.hDevice);
        let (vid, pid) = path.as_deref().and_then(parse_vid_pid).unwrap_or((0, 0));
        out.push(MouseInfo {
            backend_id: handle_id(d.hDevice),
            name: "Mouse".into(),
            vid,
            pid,
            path,
        });
    }
    out
}

/// `RIDI_DEVICENAME`: the device's interface path (`\\?\HID#VID_..&PID_..#..`).
fn device_name(h: HANDLE) -> Option<String> {
    let mut chars = 0u32;
    // SAFETY: a null buffer asks for the required size in characters.
    unsafe { GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, std::ptr::null_mut(), &mut chars) };
    if chars == 0 {
        return None;
    }
    let mut buf = vec![0u16; chars as usize + 1];
    // SAFETY: `buf` holds `chars` + 1 UTF-16 units, as the size query asked.
    let n =
        unsafe { GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, buf.as_mut_ptr().cast(), &mut chars) };
    if n == u32::MAX || n == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

impl MouseSource for RawInputMice {
    fn name(&self) -> &str {
        "rawinput"
    }

    fn devices(&self) -> &[MouseInfo] {
        &self.devices
    }

    fn poll(&mut self, out: &mut Vec<MouseMotion>) {
        while let Ok(m) = self.rx.try_recv() {
            out.push(m);
        }
        if let Ok(l) = self.shared.try_lock() {
            if *l != self.devices {
                self.devices = l.clone();
            }
        }
    }
}
