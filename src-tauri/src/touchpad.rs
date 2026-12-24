//! Reads the Precision Touchpad and turns edge slides into volume / brightness.
use crate::system;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::{cell::RefCell, collections::HashMap, mem, ptr};
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    None,
    Volume,
    Brightness,
    Scroll,
    Tracks,
    Seek,
}

#[derive(Clone, Copy, serde::Deserialize)]
pub struct Edge {
    pub action: Action,
    pub reverse: bool,
}

#[derive(Clone, Copy, serde::Deserialize)]
pub struct Config {
    pub enabled: bool,
    pub zone: f32, // edge size, % of pad
    pub step: f32, // % of travel per step
    pub left: Edge,
    pub right: Edge,
    pub top: Edge,
}

const OFF: Edge = Edge { action: Action::None, reverse: false };
// Everything stays off until the UI sends the saved settings.
pub static CONFIG: Mutex<Config> = Mutex::new(Config {
    enabled: false, zone: 8.0, step: 4.0, left: OFF, right: OFF, top: OFF,
});
static SLIDING: AtomicBool = AtomicBool::new(false); // freezes the cursor

#[derive(Clone, serde::Serialize)]
pub struct Finger {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    Top,
}

struct Track {
    x: f32, // start point, then last step position
    y: f32,
    side: Option<Side>,
    active: bool,
    done: bool, // a track skip fires once per swipe
}

#[derive(Default)]
struct State {
    tracks: HashMap<u32, Track>,
    remaining: usize, // contacts still expected in this frame
}

type Callback = Box<dyn Fn(Vec<Finger>)>;
thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static ON_FINGERS: RefCell<Option<Callback>> = RefCell::new(None);
}

fn update(state: &mut State, id: u32, x: f32, y: f32, down: bool) {
    if !down {
        state.tracks.remove(&id);
        return;
    }
    let Ok(config) = CONFIG.lock().map(|c| *c) else { return };
    let edge_of = |side| match side {
        Side::Left => config.left,
        Side::Right => config.right,
        Side::Top => config.top,
    };
    let many = state.tracks.len() > 1;
    let first = state.tracks.is_empty();
    let Some(t) = state.tracks.get_mut(&id) else {
        let side = if x >= 100.0 - config.zone {
            Some(Side::Right)
        } else if x <= config.zone {
            Some(Side::Left)
        } else if y <= config.zone {
            Some(Side::Top)
        } else {
            None
        };
        let side = side.filter(|&s| first && edge_of(s).action != Action::None);
        state.tracks.insert(id, Track { x, y, side, active: false, done: false });
        return;
    };
    if many || !config.enabled {
        t.side = None;
        t.active = false;
    }
    let Some(side) = t.side else { return };
    // Side edges slide up/down, the top edge slides left/right.
    let (along, across) = if side == Side::Top {
        (x - t.x, y - t.y)
    } else {
        (t.y - y, x - t.x)
    };
    if !t.active {
        if across.abs() > 6.0 {
            t.side = None; // a normal cursor move
        } else if along.abs() > 3.0 && along.abs() > across.abs() {
            t.active = true;
            (t.x, t.y) = (x, y);
        }
        return;
    }
    let edge = edge_of(side);
    let step = config.step.max(1.0);
    let mut steps = (along / step) as i32;
    if steps == 0 || t.done {
        return;
    }
    (t.x, t.y) = (x, y);
    if edge.reverse {
        steps = -steps;
    }
    match edge.action {
        Action::Volume => system::volume(steps),
        Action::Seek => system::seek(steps),
        Action::Brightness => system::brightness(steps * 4),
        Action::Scroll => system::scroll(steps, side == Side::Top),
        Action::Tracks => {
            system::skip(steps > 0);
            t.done = true;
        }
        Action::None => {}
    }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam as u32 == WM_MOUSEMOVE && SLIDING.load(Relaxed) {
        return 1; // swallow the movement
    }
    CallNextHookEx(ptr::null_mut(), code, wparam, lparam)
}

const PAGE_GENERIC: u16 = 0x01;
const PAGE_DIGITIZER: u16 = 0x0D;
const USAGE_TOUCHPAD: u16 = 0x05;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
const USAGE_TIP_SWITCH: u16 = 0x42;
const USAGE_CONTACT_ID: u16 = 0x51;

/// Reads one numeric field from a HID report.
unsafe fn value(data: PHIDP_PREPARSED_DATA, report: &[u8], page: u16, link: u16, usage: u16) -> Option<u32> {
    let mut out = 0;
    let status = HidP_GetUsageValue(
        HidP_Input, page, link, usage, &mut out,
        data, report.as_ptr(), report.len() as u32,
    );
    (status == HIDP_STATUS_SUCCESS).then_some(out)
}

/// True if the finger in this collection is touching the pad.
unsafe fn touching(data: PHIDP_PREPARSED_DATA, report: &mut [u8], link: u16) -> bool {
    let mut usages = [0u16; 8];
    let mut count = usages.len() as u32;
    let status = HidP_GetUsages(
        HidP_Input, PAGE_DIGITIZER, link, usages.as_mut_ptr(), &mut count,
        data, report.as_mut_ptr(), report.len() as u32,
    );
    status == HIDP_STATUS_SUCCESS && usages[..count as usize].contains(&USAGE_TIP_SWITCH)
}

/// Returns (min, max) of the X or Y axis for one finger collection.
fn range(caps: &[HIDP_VALUE_CAPS], link: u16, usage: u16) -> Option<(i32, i32)> {
    caps.iter()
        .find(|c| unsafe {
            let first = if c.IsRange != 0 { c.Anonymous.Range.UsageMin } else { c.Anonymous.NotRange.Usage };
            c.UsagePage == PAGE_GENERIC && c.LinkCollection == link && first == usage
        })
        .map(|c| (c.LogicalMin, c.LogicalMax))
}

fn percent(v: u32, (min, max): (i32, i32)) -> f32 {
    (v as i32 - min) as f32 / (max - min).max(1) as f32 * 100.0
}

unsafe fn handle_input(lparam: LPARAM) {
    let handle = lparam as HRAWINPUT;
    let header = mem::size_of::<RAWINPUTHEADER>() as u32;

    let mut size = 0u32;
    GetRawInputData(handle, RID_INPUT, ptr::null_mut(), &mut size, header);
    if size == 0 {
        return;
    }
    // u64 storage keeps the buffer correctly aligned.
    let mut buffer = vec![0u64; (size as usize + 7) / 8];
    if GetRawInputData(handle, RID_INPUT, buffer.as_mut_ptr().cast(), &mut size, header) != size {
        return;
    }
    let raw = buffer.as_mut_ptr() as *mut RAWINPUT;
    if (*raw).header.dwType != RIM_TYPEHID {
        return;
    }
    let device = (*raw).header.hDevice;

    // The device's description of its own report layout.
    let mut len = 0u32;
    GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, ptr::null_mut(), &mut len);
    if len == 0 {
        return;
    }
    let mut preparsed = vec![0u64; (len as usize + 7) / 8];
    GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, preparsed.as_mut_ptr().cast(), &mut len);
    let data = preparsed.as_ptr() as PHIDP_PREPARSED_DATA;

    let mut caps: HIDP_CAPS = mem::zeroed();
    if HidP_GetCaps(data, &mut caps) != HIDP_STATUS_SUCCESS {
        return;
    }
    let mut count = caps.NumberInputValueCaps;
    let mut value_caps: Vec<HIDP_VALUE_CAPS> = vec![mem::zeroed(); count as usize];
    if HidP_GetValueCaps(HidP_Input, value_caps.as_mut_ptr(), &mut count, data) != HIDP_STATUS_SUCCESS {
        return;
    }
    value_caps.truncate(count as usize);

    // Each finger lives in its own "link collection".
    let mut links: Vec<u16> = value_caps
        .iter()
        .map(|c| c.LinkCollection)
        .filter(|&l| range(&value_caps, l, USAGE_X).is_some())
        .collect();
    links.sort_unstable();
    links.dedup();

    let report_len = (*raw).data.hid.dwSizeHid as usize;
    let report_count = (*raw).data.hid.dwCount as usize;
    let start = ptr::addr_of_mut!((*raw).data.hid.bRawData) as *mut u8;

    let mut fingers = Vec::new();
    STATE.with_borrow_mut(|state| {
        for i in 0..report_count {
            let report = std::slice::from_raw_parts_mut(start.add(i * report_len), report_len);
            // Contact Count (0x54) says how many slots in this frame are real.
            let total = value(data, report, PAGE_DIGITIZER, 0, 0x54).unwrap_or(0) as usize;
            if total > 0 {
                state.remaining = total;
            }
            let used = links.len().min(state.remaining);
            state.remaining -= used;
            for &link in &links[..used] {
                let down = touching(data, report, link);
                let (Some(id), Some(x), Some(y), Some(rx), Some(ry)) = (
                    value(data, report, PAGE_DIGITIZER, link, USAGE_CONTACT_ID),
                    value(data, report, PAGE_GENERIC, link, USAGE_X),
                    value(data, report, PAGE_GENERIC, link, USAGE_Y),
                    range(&value_caps, link, USAGE_X),
                    range(&value_caps, link, USAGE_Y),
                ) else {
                    continue;
                };
                let (x, y) = (percent(x, rx), percent(y, ry));
                update(state, id, x, y, down);
                if down {
                    fingers.push(Finger { id, x, y });
                }
            }
        }
        SLIDING.store(state.tracks.values().any(|t| t.active), Relaxed);
    });
    ON_FINGERS.with_borrow(|f| {
        if let Some(f) = f {
            f(fingers)
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_INPUT {
        handle_input(lparam);
    }
    // WM_INPUT must still reach DefWindowProc so Windows can clean up.
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn start(on_fingers: impl Fn(Vec<Finger>) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        ON_FINGERS.set(Some(Box::new(on_fingers)));
        let class: Vec<u16> = "TouchProbe\0".encode_utf16().collect();
        let instance = GetModuleHandleW(ptr::null());

        let mut wc: WNDCLASSW = mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        assert!(RegisterClassW(&wc) != 0, "RegisterClassW failed");

        // Invisible window that exists only to receive messages.
        let hwnd = CreateWindowExW(
            0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0,
            HWND_MESSAGE, ptr::null_mut(), instance, ptr::null(),
        );
        assert!(!hwnd.is_null(), "CreateWindowExW failed");

        let device = RAWINPUTDEVICE {
            usUsagePage: PAGE_DIGITIZER,
            usUsage: USAGE_TOUCHPAD,
            dwFlags: RIDEV_INPUTSINK, // receive input even when not focused
            hwndTarget: hwnd,
        };
        let ok = RegisterRawInputDevices(&device, 1, mem::size_of::<RAWINPUTDEVICE>() as u32);
        assert!(ok != 0, "RegisterRawInputDevices failed");

        SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), instance, 0);
        let mut msg: MSG = mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    });
}