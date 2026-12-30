use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicUsize, Ordering};

use super::win32::{
    self, CallNextHookEx, DWORD, GetCurrentProcessId, GetForegroundWindow, GetRawInputData,
    GetRegisteredRawInputDevices,
    GetWindowThreadProcessId, HHOOK, HRAWINPUT, HWND, LPARAM, LRESULT, MOUSE_MOVE_ABSOLUTE, MSG,
    PM_REMOVE, RAWINPUT_MOUSE, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIM_TYPEMOUSE, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_GETMESSAGE, WM_INPUT, WM_MOUSEWHEEL, WM_NULL, WPARAM,
};

/// Whether freecam is currently active.
pub static FREECAM_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Raw mouse counts accumulated while freecam is active.
static RAW_DX: AtomicI32 = AtomicI32::new(0);
static RAW_DY: AtomicI32 = AtomicI32::new(0);
/// Right-stick axes exposed to the game camera while NoClip blocks walk input.
static LOOK_PAD_RX: AtomicU32 = AtomicU32::new(0);
static LOOK_PAD_RY: AtomicU32 = AtomicU32::new(0);

pub fn set_look_pad(rx: f32, ry: f32) {
    LOOK_PAD_RX.store(rx.to_bits(), Ordering::Release);
    LOOK_PAD_RY.store(ry.to_bits(), Ordering::Release);
}
/// Mouse wheel notches accumulated while freecam is active (in multiples of 120).
static WHEEL_ACCUM: AtomicI32 = AtomicI32::new(0);
/// Last QPC timestamp when a WM_INPUT mouse packet arrived (0 = never).
static LAST_RAW_QPC: AtomicI64 = AtomicI64::new(0);

/// Installed `WH_GETMESSAGE` hook handle and the GUI thread ID it is attached to.
static GETMSG_HOOK: AtomicUsize = AtomicUsize::new(0);
static HOOKED_TID: AtomicU32 = AtomicU32::new(0);
/// The same on the thread that receives the raw mouse, where the runtime has its own for it (Darner).
static RAW_HOOK: AtomicUsize = AtomicUsize::new(0);
static RAW_HOOKED_TID: AtomicU32 = AtomicU32::new(0);

pub fn clear_motion() {
    RAW_DX.store(0, Ordering::Relaxed);
    RAW_DY.store(0, Ordering::Relaxed);
    WHEEL_ACCUM.store(0, Ordering::Relaxed);
}

pub fn take_raw_motion() -> (i32, i32) {
    (RAW_DX.swap(0, Ordering::AcqRel), RAW_DY.swap(0, Ordering::AcqRel))
}

pub fn take_wheel_delta() -> i32 {
    WHEEL_ACCUM.swap(0, Ordering::AcqRel)
}

pub fn raw_input_recent(now_qpc: i64) -> bool {
    let last = LAST_RAW_QPC.load(Ordering::Relaxed);
    if last == 0 {
        return false;
    }
    let dt_s = (now_qpc.saturating_sub(last)) as f64 / win32::qpc_freq();
    dt_s < 0.5
}

/// Returns `(hwnd, thread_id)` if the foreground window belongs to this process.
pub fn foreground_game_window() -> Option<(HWND, DWORD)> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let mut pid: DWORD = 0;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if tid != 0 && pid == unsafe { GetCurrentProcessId() } {
        Some((hwnd, tid))
    } else {
        None
    }
}

pub fn is_game_foreground() -> bool {
    foreground_game_window().is_some()
}

/// Ensures our non-destructive `WH_GETMESSAGE` hook is attached to the game window's
/// GUI thread so we observe `WM_INPUT` raw mouse deltas without disturbing the
/// runtime's `RegisterRawInputDevices` registration.
pub fn ensure_getmsg_hook() {
    let Some((_, tid)) = foreground_game_window() else {
        return;
    };
    attach(&GETMSG_HOOK, &HOOKED_TID, tid, "game GUI");
    if let Some(raw_tid) = raw_mouse_window().and_then(|window| own_raw_thread(window, tid)) {
        attach(&RAW_HOOK, &RAW_HOOKED_TID, raw_tid, "raw mouse");
    }
}

/// True once raw mouse counts come from the runtime's own thread. The runtime then also keeps
/// putting the cursor back, so cursor positions say nothing about the mouse.
pub fn raw_mouse_hooked() -> bool {
    RAW_HOOK.load(Ordering::Acquire) != 0
}

/// The window this process registered for raw mouse input (null: whichever has the focus).
fn raw_mouse_window() -> Option<HWND> {
    let empty = RAWINPUTDEVICE { usUsagePage: 0, usUsage: 0, dwFlags: 0, hwndTarget: std::ptr::null_mut() };
    let mut devices = [empty; 16];
    let mut count = devices.len() as u32;
    let size = std::mem::size_of::<RAWINPUTDEVICE>() as u32;
    let got = unsafe { GetRegisteredRawInputDevices(devices.as_mut_ptr(), &mut count, size) };
    mouse_target(devices.get(..got as usize)?)
}

fn mouse_target(devices: &[RAWINPUTDEVICE]) -> Option<HWND> {
    devices.iter().find(|d| (d.usUsagePage, d.usUsage) == (1, 2)).map(|d| d.hwndTarget)
}

fn own_raw_thread(window: HWND, gui_tid: DWORD) -> Option<DWORD> {
    let tid = unsafe { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
    (tid != 0 && tid != gui_tid).then_some(tid)
}

fn attach(slot: &AtomicUsize, hooked_tid: &AtomicU32, tid: DWORD, what: &str) {
    if hooked_tid.load(Ordering::Relaxed) == tid && slot.load(Ordering::Relaxed) != 0 {
        return;
    }
    let old_hook = slot.swap(0, Ordering::AcqRel);
    if old_hook != 0 {
        unsafe { UnhookWindowsHookEx(old_hook as HHOOK) };
    }
    let hook = unsafe { SetWindowsHookExW(WH_GETMESSAGE, getmsg_proc, std::ptr::null_mut(), tid) };
    if !hook.is_null() {
        slot.store(hook as usize, Ordering::Release);
        hooked_tid.store(tid, Ordering::Release);
        super::log::log_info!("input: attached WH_GETMESSAGE hook to {what} thread tid={tid}");
    }
}

unsafe extern "system" fn getmsg_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam == PM_REMOVE && lparam != 0 {
        let msg = unsafe { &mut *(lparam as *mut MSG) };
        if msg.message == WM_INPUT {
            let mut raw = std::mem::MaybeUninit::<RAWINPUT_MOUSE>::zeroed();
            let mut size = std::mem::size_of::<RAWINPUT_MOUSE>() as u32;
            let got = unsafe {
                GetRawInputData(
                    msg.lParam as HRAWINPUT,
                    RID_INPUT,
                    raw.as_mut_ptr() as *mut c_void,
                    &mut size,
                    std::mem::size_of::<RAWINPUTHEADER>() as u32,
                )
            };
            if got != u32::MAX && (got as usize) >= std::mem::size_of::<RAWINPUTHEADER>() {
                let raw = unsafe { raw.assume_init() };
                if raw.header.dwType == RIM_TYPEMOUSE
                    && (raw.mouse.usFlags & MOUSE_MOVE_ABSOLUTE) == 0
                {
                    LAST_RAW_QPC.store(win32::qpc_now(), Ordering::Relaxed);
                    if FREECAM_ACTIVE.load(Ordering::Relaxed) {
                        RAW_DX.fetch_add(raw.mouse.lLastX, Ordering::Relaxed);
                        RAW_DY.fetch_add(raw.mouse.lLastY, Ordering::Relaxed);
                    }
                }
            }
            // Darner's controls take the mouse on a thread of their own, past our window
            // procedure: while the menu holds the input they get an empty message instead.
            // (Tequila Native has such a thread too; its GetRawInputData import is hooked.)
            if crate::runtime() == crate::Runtime::Darner && crate::input_block::is_holding() {
                unsafe { win32::DefWindowProcW(msg.hwnd, WM_INPUT, msg.wParam, msg.lParam) };
                msg.message = WM_NULL;
            }
        } else if msg.message == WM_MOUSEWHEEL
            && (FREECAM_ACTIVE.load(Ordering::Relaxed) || crate::player::clipping())
        {
            let delta = ((msg.wParam >> 16) as u16) as i16 as i32;
            WHEEL_ACCUM.fetch_add(delta, Ordering::Relaxed);
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

// ---------------------------------------------------------------------------
// Static all-zero IGameInputReading dummy for freezing player gamepad input
// without triggering "Controller Disconnected" popups or stuck buttons.
// ---------------------------------------------------------------------------

#[repr(C)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

#[repr(C)]
struct DummyReadingVtbl([*const c_void; 25]);
unsafe impl Sync for DummyReadingVtbl {}

#[repr(C)]
struct DummyReading {
    vtbl: *const DummyReadingVtbl,
}
unsafe impl Sync for DummyReading {}

unsafe extern "system" fn dummy_qi(_this: *const c_void, _iid: *const c_void, out: *mut *mut c_void) -> i32 {
    if !out.is_null() {
        unsafe { *out = std::ptr::null_mut() };
    }
    -2147467262i32 // E_NOINTERFACE
}

unsafe extern "system" fn dummy_ref(_this: *const c_void) -> u32 {
    1
}

unsafe extern "system" fn dummy_input_kind(_this: *const c_void) -> u32 {
    0x0004_0000 // GameInputKindGamepad
}

unsafe extern "system" fn dummy_seq(_this: *const c_void) -> u64 {
    1
}

unsafe extern "system" fn dummy_zero(_this: *const c_void) -> usize {
    0
}

unsafe extern "system" fn dummy_gamepad_state(_this: *const c_void, out: *mut PadState) -> bool {
    if !out.is_null() {
        unsafe {
            out.write(PadState {
                buttons: 0,
                left_trigger: 0.0,
                right_trigger: 0.0,
                left_x: 0.0,
                left_y: 0.0,
                right_x: f32::from_bits(LOOK_PAD_RX.load(Ordering::Acquire)),
                right_y: f32::from_bits(LOOK_PAD_RY.load(Ordering::Acquire)),
            });
        }
        true
    } else {
        false
    }
}

static DUMMY_VTBL: DummyReadingVtbl = DummyReadingVtbl([
    dummy_qi as *const c_void,            // 0x00 QueryInterface
    dummy_ref as *const c_void,           // 0x08 AddRef
    dummy_ref as *const c_void,           // 0x10 Release
    dummy_input_kind as *const c_void,    // 0x18 GetInputKind
    dummy_seq as *const c_void,           // 0x20 GetSequenceNumber
    dummy_zero as *const c_void,          // 0x28 GetTimestamp
    dummy_zero as *const c_void,          // 0x30 GetDevice
    dummy_zero as *const c_void,          // 0x38
    dummy_zero as *const c_void,          // 0x40
    dummy_zero as *const c_void,          // 0x48
    dummy_zero as *const c_void,          // 0x50
    dummy_zero as *const c_void,          // 0x58
    dummy_zero as *const c_void,          // 0x60
    dummy_zero as *const c_void,          // 0x68
    dummy_zero as *const c_void,          // 0x70 GetKeyCount
    dummy_zero as *const c_void,          // 0x78 GetKeyState
    dummy_zero as *const c_void,          // 0x80
    dummy_zero as *const c_void,          // 0x88
    dummy_zero as *const c_void,          // 0x90
    dummy_zero as *const c_void,          // 0x98
    dummy_zero as *const c_void,          // 0xA0
    dummy_zero as *const c_void,          // 0xA8
    dummy_gamepad_state as *const c_void, // 0xB0 GetGamepadState
    dummy_zero as *const c_void,          // 0xB8
    dummy_zero as *const c_void,          // 0xC0
]);

static DUMMY_READING: DummyReading = DummyReading {
    vtbl: &DUMMY_VTBL,
};

pub fn dummy_reading_ptr() -> usize {
    (&DUMMY_READING as *const DummyReading) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_mouse_target_ignores_other_devices() {
        let dev = |usage, window: usize| RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: usage,
            dwFlags: 0,
            hwndTarget: window as HWND,
        };
        assert_eq!(mouse_target(&[dev(6, 10), dev(2, 20)]), Some(20 as HWND));
        assert_eq!(mouse_target(&[dev(6, 10)]), None);
    }
}
