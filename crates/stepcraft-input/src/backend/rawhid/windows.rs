//! The Windows Raw Input reader for [`super`] (cfg(windows)).
//!
//! A thread owns a message-only window (system class `"Message"`), registers
//! it for HID usage page 1 usages 4 (joystick) and 5 (gamepad) with
//! `RIDEV_INPUTSINK | RIDEV_DEVNOTIFY` (input keeps coming when the game
//! window is in the background; devices coming and going are announced),
//! lists the devices already there, and turns each `WM_INPUT` packet into
//! [`HidMessage::Report`]s: the clock is read as soon as `GetMessageW`
//! returns the packet, then `HidP_GetUsages` (with the device's preparsed
//! data, `RIDI_PREPARSEDDATA`) lists the buttons each report holds.
//! Dropping the reader stops the thread and removes the registration.
//!
//! Only `windows-sys` calls live here; everything they produce is checked by
//! the platform-free tests in [`super`].

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_GetProductString, HidP_GetButtonCaps, HidP_GetCaps, HidP_GetUsages, HidP_Input,
    HidP_MaxUsageListLength, HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS,
    HIDP_STATUS_USAGE_NOT_FOUND, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices,
    HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RIDEV_DEVNOTIFY,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICEINFO, RIDI_DEVICENAME, RIDI_PREPARSEDDATA,
    RID_DEVICE_INFO, RID_INPUT, RIM_TYPEHID,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, PostMessageW, TranslateMessage,
    GIDC_ARRIVAL, GIDC_REMOVAL, HWND_MESSAGE, MSG, WM_CLOSE, WM_INPUT, WM_INPUT_DEVICE_CHANGE,
};

use super::{
    ButtonLayout, HidDeviceInfo, HidMessage, HidSource, USAGE_GAMEPAD, USAGE_JOYSTICK,
    USAGE_PAGE_BUTTON, USAGE_PAGE_GENERIC,
};
use crate::mouse::parse_vid_pid;
use crate::time::Timestamp;

/// The reader thread's handle. See the module docs.
pub struct WinRawHid {
    rx: Receiver<HidMessage>,
    hwnd: usize,
    thread: Option<JoinHandle<()>>,
}

impl WinRawHid {
    /// Starts the reader. Devices already connected are in the first drain.
    pub fn start(clock: fn() -> Timestamp) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<usize, String>>();
        let thread = std::thread::Builder::new()
            .name("rawhid".into())
            .spawn(move || {
                let hwnd = match open_window() {
                    Ok(h) => h,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let mut reader = Reader {
                    tx,
                    clock,
                    devices: HashMap::new(),
                };
                reader.enumerate();
                let _ = ready_tx.send(Ok(hwnd as usize));
                reader.pump(hwnd);
                close_window(hwnd);
            })
            .map_err(|e| e.to_string())?;
        let hwnd = ready_rx
            .recv()
            .map_err(|_| "raw HID thread exited".to_string())??;
        Ok(WinRawHid {
            rx,
            hwnd,
            thread: Some(thread),
        })
    }
}

impl HidSource for WinRawHid {
    fn drain(&mut self, out: &mut Vec<HidMessage>) {
        while let Ok(m) = self.rx.try_recv() {
            out.push(m);
        }
    }
}

impl Drop for WinRawHid {
    fn drop(&mut self) {
        // SAFETY: posting to a window owned by the reader thread is allowed
        // from any thread; if the window is already gone the call fails
        // harmlessly.
        unsafe { PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn registrations(hwnd: HWND, flags: u32) -> [RAWINPUTDEVICE; 2] {
    [USAGE_JOYSTICK, USAGE_GAMEPAD].map(|usage| RAWINPUTDEVICE {
        usUsagePage: USAGE_PAGE_GENERIC,
        usUsage: usage,
        dwFlags: flags,
        hwndTarget: hwnd,
    })
}

/// A message-only window registered for joystick and gamepad raw input.
fn open_window() -> Result<HWND, String> {
    let class = wide("Message");
    // SAFETY: plain Win32 calls with valid, NUL-terminated UTF-16 strings
    // that outlive the calls; HWND_MESSAGE makes a message-only window
    // owned by this thread, which only touches it from here.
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
        let rid = registrations(hwnd, RIDEV_INPUTSINK | RIDEV_DEVNOTIFY);
        if RegisterRawInputDevices(
            rid.as_ptr(),
            rid.len() as u32,
            std::mem::size_of::<RAWINPUTDEVICE>() as u32,
        ) == 0
        {
            DestroyWindow(hwnd);
            return Err("RegisterRawInputDevices failed".into());
        }
        Ok(hwnd)
    }
}

/// Removes the registration and the window.
fn close_window(hwnd: HWND) {
    // RIDEV_REMOVE needs a null target window.
    let rid = registrations(std::ptr::null_mut(), RIDEV_REMOVE);
    // SAFETY: `rid` is a valid array of two entries; `hwnd` is this
    // thread's window.
    unsafe {
        RegisterRawInputDevices(
            rid.as_ptr(),
            rid.len() as u32,
            std::mem::size_of::<RAWINPUTDEVICE>() as u32,
        );
        DestroyWindow(hwnd);
    }
}

/// A device's preparsed data, kept for `HidP_GetUsages`. `u64` storage keeps
/// the opaque structure 8-byte aligned.
struct Device {
    preparsed: Vec<u64>,
    max_usages: u32,
}

impl Device {
    fn preparsed(&self) -> PHIDP_PREPARSED_DATA {
        self.preparsed.as_ptr() as PHIDP_PREPARSED_DATA
    }
}

struct Reader {
    tx: Sender<HidMessage>,
    clock: fn() -> Timestamp,
    devices: HashMap<usize, Device>,
}

impl Reader {
    /// Announces the game controllers already connected.
    fn enumerate(&mut self) {
        for h in device_handles() {
            self.arrived(h);
        }
    }

    /// The message loop; returns on `WM_CLOSE` or when the game side is gone.
    fn pump(&mut self, hwnd: HWND) {
        // SAFETY: MSG is plain data; zeroed is a valid initial value.
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        loop {
            // SAFETY: `msg` is a valid out pointer; `hwnd` belongs to this
            // thread.
            let r = unsafe { GetMessageW(&mut msg, hwnd, 0, 0) };
            if r <= 0 || msg.message == WM_CLOSE {
                return;
            }
            let ok = match msg.message {
                WM_INPUT => {
                    // Stamp first: this is the time of receipt.
                    let ts = (self.clock)();
                    self.input(msg.lParam as HRAWINPUT, ts)
                }
                WM_INPUT_DEVICE_CHANGE => {
                    let h = msg.lParam as HANDLE;
                    match msg.wParam as u32 {
                        GIDC_ARRIVAL => self.arrived(h),
                        GIDC_REMOVAL => self.removed(h),
                        _ => true,
                    }
                }
                _ => true,
            };
            if !ok {
                return;
            }
            // SAFETY: `msg` came from GetMessageW. Dispatching lets the
            // default window procedure clean up after WM_INPUT.
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn send(&self, m: HidMessage) -> bool {
        self.tx.send(m).is_ok()
    }

    fn arrived(&mut self, h: HANDLE) -> bool {
        let Some(info) = device_info(h) else {
            return true;
        };
        let controller = info.usage_page == USAGE_PAGE_GENERIC
            && matches!(info.usage, USAGE_JOYSTICK | USAGE_GAMEPAD);
        if !controller {
            return true;
        }
        let Some(preparsed) = preparsed_data(h) else {
            return true;
        };
        let mut dev = Device {
            preparsed,
            max_usages: 0,
        };
        // SAFETY: the preparsed data came from RIDI_PREPARSEDDATA for this
        // device and lives in `dev`.
        dev.max_usages =
            unsafe { HidP_MaxUsageListLength(HidP_Input, USAGE_PAGE_BUTTON, dev.preparsed()) };
        let layout = button_layout(&dev);
        let path = device_name(h).unwrap_or_default();
        let name = product_string(&path);
        let (vid, pid) = (info.vid, info.pid);
        self.devices.insert(h as usize, dev);
        log::debug!("raw HID: {vid:04X}:{pid:04X} {name:?} {path}");
        self.send(HidMessage::Arrived(HidDeviceInfo {
            handle: h as usize as u64,
            vid,
            pid,
            usage_page: info.usage_page,
            usage: info.usage,
            path,
            name,
            layout,
        }))
    }

    fn removed(&mut self, h: HANDLE) -> bool {
        if self.devices.remove(&(h as usize)).is_none() {
            return true;
        }
        self.send(HidMessage::Removed {
            handle: h as usize as u64,
            timestamp: (self.clock)(),
        })
    }

    /// One WM_INPUT packet: every HID report in it.
    fn input(&mut self, h: HRAWINPUT, ts: Timestamp) -> bool {
        let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        // RAWINPUT = header, then (for HID) dwSizeHid, dwCount, the reports.
        let data = std::mem::offset_of!(RAWINPUT, data);
        let mut size = 0u32;
        // SAFETY: a null buffer asks for the packet size in bytes.
        if unsafe { GetRawInputData(h, RID_INPUT, std::ptr::null_mut(), &mut size, header) }
            == u32::MAX
            || (size as usize) < data + 8
        {
            return true;
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        // SAFETY: `buf` holds at least `size` bytes, 8-byte aligned like
        // RAWINPUT.
        let n =
            unsafe { GetRawInputData(h, RID_INPUT, buf.as_mut_ptr().cast(), &mut size, header) };
        if n == u32::MAX || (n as usize) < data + 8 {
            return true;
        }
        // SAFETY: `buf` owns `buf.len() * 8` initialised bytes, and `n` of
        // them were written.
        let bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), (n as usize).min(buf.len() * 8))
        };
        // SAFETY: the packet starts with a RAWINPUTHEADER (size checked).
        let head = unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<RAWINPUTHEADER>()) };
        if head.dwType != RIM_TYPEHID {
            return true;
        }
        let handle = head.hDevice as usize;
        let Some(dev) = self.devices.get(&handle) else {
            return true;
        };
        let word = |at: usize| {
            u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let (each, count) = (word(data) as usize, word(data + 4) as usize);
        let start = data + 8;
        let mut reports = Vec::new();
        for i in 0..count {
            let from = start + i * each;
            let Some(report) = bytes.get(from..from + each) else {
                break;
            };
            if let Some(m) = parse_report(dev, handle as u64, report, ts) {
                reports.push(m);
            }
        }
        reports.into_iter().all(|m| self.send(m))
    }
}

/// The buttons one input report holds, via `HidP_GetUsages`.
fn parse_report(dev: &Device, handle: u64, report: &[u8], ts: Timestamp) -> Option<HidMessage> {
    let report_id = *report.first()?;
    let mut copy = report.to_vec();
    let mut usages = vec![0u16; dev.max_usages.max(1) as usize];
    let mut len = usages.len() as u32;
    // SAFETY: `usages` holds `len` entries; `copy` is the whole report and
    // its length is passed; the preparsed data belongs to this device.
    let status = unsafe {
        HidP_GetUsages(
            HidP_Input,
            USAGE_PAGE_BUTTON,
            0,
            usages.as_mut_ptr(),
            &mut len,
            dev.preparsed(),
            copy.as_mut_ptr(),
            copy.len() as u32,
        )
    };
    let pressed = if status == HIDP_STATUS_SUCCESS {
        usages.truncate(len as usize);
        usages
    } else if status == HIDP_STATUS_USAGE_NOT_FOUND {
        Vec::new()
    } else {
        return None;
    };
    Some(HidMessage::Report {
        handle,
        report_id,
        pressed,
        timestamp: ts,
    })
}

/// Which report IDs carry which buttons (`HidP_GetButtonCaps`).
fn button_layout(dev: &Device) -> ButtonLayout {
    // SAFETY: HIDP_CAPS is plain data; the preparsed data is this device's.
    let mut caps: HIDP_CAPS = unsafe { std::mem::zeroed() };
    if unsafe { HidP_GetCaps(dev.preparsed(), &mut caps) } != HIDP_STATUS_SUCCESS {
        return ButtonLayout::default();
    }
    let mut n = caps.NumberInputButtonCaps;
    if n == 0 {
        return ButtonLayout { ranges: Vec::new() };
    }
    // SAFETY: HIDP_BUTTON_CAPS is plain data.
    let mut list = vec![unsafe { std::mem::zeroed::<HIDP_BUTTON_CAPS>() }; n as usize];
    // SAFETY: `list` holds `n` entries; the call writes at most that many.
    if unsafe { HidP_GetButtonCaps(HidP_Input, list.as_mut_ptr(), &mut n, dev.preparsed()) }
        != HIDP_STATUS_SUCCESS
    {
        return ButtonLayout::default();
    }
    list.truncate(n as usize);
    let ranges = list
        .iter()
        .filter(|c| c.UsagePage == USAGE_PAGE_BUTTON)
        .map(|c| {
            // SAFETY: IsRange says which union member is valid.
            let (lo, hi) = unsafe {
                if c.IsRange {
                    (c.Anonymous.Range.UsageMin, c.Anonymous.Range.UsageMax)
                } else {
                    (c.Anonymous.NotRange.Usage, c.Anonymous.NotRange.Usage)
                }
            };
            (c.ReportID, lo, hi)
        })
        .collect::<Vec<_>>();
    if ranges.is_empty() {
        // Button caps exist but none on the button page: no buttons.
        ButtonLayout {
            ranges: vec![(0, 1, 0)],
        }
    } else {
        ButtonLayout { ranges }
    }
}

struct DeviceFacts {
    vid: u16,
    pid: u16,
    usage_page: u16,
    usage: u16,
}

/// `RIDI_DEVICEINFO` for a HID device (None for mice and keyboards).
fn device_info(h: HANDLE) -> Option<DeviceFacts> {
    // SAFETY: RID_DEVICE_INFO is plain data; cbSize is set as required and
    // the call writes at most `size` bytes.
    unsafe {
        let mut info: RID_DEVICE_INFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<RID_DEVICE_INFO>() as u32;
        let mut size = info.cbSize;
        let n = GetRawInputDeviceInfoW(
            h,
            RIDI_DEVICEINFO,
            (&mut info as *mut RID_DEVICE_INFO).cast(),
            &mut size,
        );
        if n == u32::MAX || n == 0 || info.dwType != RIM_TYPEHID {
            return None;
        }
        let hid = info.Anonymous.hid;
        Some(DeviceFacts {
            vid: hid.dwVendorId as u16,
            pid: hid.dwProductId as u16,
            usage_page: hid.usUsagePage,
            usage: hid.usUsage,
        })
    }
}

/// `RIDI_PREPARSEDDATA`, 8-byte aligned.
fn preparsed_data(h: HANDLE) -> Option<Vec<u64>> {
    let mut size = 0u32;
    // SAFETY: a null buffer asks for the size in bytes.
    unsafe { GetRawInputDeviceInfoW(h, RIDI_PREPARSEDDATA, std::ptr::null_mut(), &mut size) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: `buf` holds at least `size` bytes.
    let n = unsafe {
        GetRawInputDeviceInfoW(h, RIDI_PREPARSEDDATA, buf.as_mut_ptr().cast(), &mut size)
    };
    (n != u32::MAX && n != 0).then_some(buf)
}

/// `RIDI_DEVICENAME`: the device interface path.
fn device_name(h: HANDLE) -> Option<String> {
    let mut chars = 0u32;
    // SAFETY: a null buffer asks for the size in characters.
    unsafe { GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, std::ptr::null_mut(), &mut chars) };
    if chars == 0 {
        return None;
    }
    let mut buf = vec![0u16; chars as usize + 1];
    // SAFETY: `buf` holds `chars` + 1 UTF-16 units.
    let n =
        unsafe { GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, buf.as_mut_ptr().cast(), &mut chars) };
    if n == u32::MAX || n == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..len]);
    // Sanity: the path names the VID/PID too (some virtual devices don't).
    if parse_vid_pid(&path).is_none() {
        log::debug!("raw HID path without VID/PID: {path}");
    }
    Some(path)
}

/// The HID product string, opening the device without read/write access
/// (allowed even while another program holds it).
pub(crate) fn product_string(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let wpath = wide(path);
    // SAFETY: `wpath` is NUL-terminated; zero access rights only allow
    // querying the device; the handle is closed below.
    unsafe {
        let file = CreateFileW(
            wpath.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if file == INVALID_HANDLE_VALUE || file.is_null() {
            return None;
        }
        let mut buf = [0u16; 127];
        let ok = HidD_GetProductString(file, buf.as_mut_ptr().cast(), (buf.len() * 2) as u32);
        CloseHandle(file);
        if !ok {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

/// Every Raw Input HID device handle.
fn device_handles() -> Vec<HANDLE> {
    let item = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
    let mut count = 0u32;
    // SAFETY: a null list pointer asks for the device count only.
    if unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, item) } == u32::MAX {
        return Vec::new();
    }
    // SAFETY: RAWINPUTDEVICELIST is plain data.
    let mut list = vec![unsafe { std::mem::zeroed::<RAWINPUTDEVICELIST>() }; count as usize];
    // SAFETY: `list` holds `count` entries; the call writes at most that
    // many and returns how many it wrote.
    let n = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut count, item) };
    if n == u32::MAX {
        return Vec::new();
    }
    list.truncate(n as usize);
    list.iter()
        .filter(|d| d.dwType == RIM_TYPEHID)
        .map(|d| d.hDevice)
        .collect()
}
