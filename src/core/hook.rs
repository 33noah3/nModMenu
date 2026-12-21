use crate::{keys::*, log};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, AtomicU32, Ordering::*},
};
use windows::{
    Win32::{
        Foundation::*,
        System::Threading::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::*,
};
pub const ACTION: u32 = WM_APP + 47;
pub const CAPTURE: u32 = WM_APP + 48;
pub static OPEN: AtomicBool = AtomicBool::new(false);
pub static RUNNING: AtomicBool = AtomicBool::new(false);
static TOGGLE_KEY: AtomicU32 = AtomicU32::new(113);
pub static TYPING: AtomicBool = AtomicBool::new(false);
static HOTKEYS:[AtomicU32;8]=[const{AtomicU32::new(0)};8];
pub fn sync_binds(m:&crate::menu::Menu){
    let mut mask=[0u32;8];
    if m.binds.capture.is_some(){mask.fill(u32::MAX)}
    else if !m.typing(){
        for k in m.binds.rows.iter().filter_map(|b|b.key){mask[k as usize/32]|=1<<(k%32)}
    }
    for (bits,value) in HOTKEYS.iter().zip(mask){bits.store(value,Release)}
}
fn bound(k:u32)->bool{k<256 && HOTKEYS[k as usize/32].load(Acquire)&(1<<(k%32))!=0}
static CAPTURING: AtomicBool = AtomicBool::new(false);

pub fn set_toggle_key(vk: u32) {
    TOGGLE_KEY.store(vk, Release);
}
pub fn set_capturing(on: bool) {
    CAPTURING.store(on, Release);
}
pub unsafe fn front() -> Option<HWND> {
    let h = GetForegroundWindow();
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    (pid == GetCurrentProcessId() && !h.is_invalid()).then_some(h)
}
pub unsafe fn down(k: u32) -> bool {
    GetAsyncKeyState(k as i32) < 0
}
pub unsafe fn modified() -> bool {
    [17, 18, 91, 92].into_iter().any(|k| down(k))
}
struct State {
    filter: KeyFilter,
    thread: u32,
}
thread_local! {static STATE:RefCell<Option<State>>=const{RefCell::new(None)};}
unsafe extern "system" fn callback(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == 0
        && std::panic::catch_unwind(|| {
            let e = &*(l.0 as *const KBDLLHOOKSTRUCT);
            let k = e.vkCode;
            if k >= 256 {
                return false;
            }
            STATE.with_borrow_mut(|state| {
                let Some(st) = state else { return false };
                let toggle = TOGGLE_KEY.load(Acquire);
                let pressed = !e.flags.contains(LLKHF_UP);
                let mods = modified() || e.flags.contains(LLKHF_ALTDOWN);
                let is_open = OPEN.load(Acquire);
                let is_front = front().is_some();

                if CAPTURING.load(Acquire) && is_open && is_front && !mods {
                    // Ignore modifier keys themselves while listening for a new toggle key.
                    if matches!(k, 16..=18 | 91 | 92 | 160..=165) {
                        return false;
                    }
                    let held = st.filter.down(k);
                    let take = st.filter.event(k, pressed, true);
                    if take && pressed && !held {
                        CAPTURING.store(false, Release);
                        let _ = PostThreadMessageW(
                            st.thread,
                            CAPTURE,
                            WPARAM(k as usize),
                            LPARAM(0),
                        );
                    }
                    return take;
                }

                let text = TYPING.load(Acquire) && is_text_key(k);
                let hot=bound(k);
                let is_menu = hot || NAV.contains(&k) || k == toggle || text || k == 82;
                if !pressed && !is_menu && st.filter.down(k) {
                    return st.filter.event(k, false, false);
                }
                let is_block_only = !is_menu && is_swallowed_game_key(k);
                if !is_menu && !is_block_only {
                    return false;
                }
                let held = st.filter.down(k);
                let is_elig = if hot {is_open && is_front} else if is_menu && !text {
                    eligible(k, toggle, is_open, is_front, mods)
                } else {
                    is_open && is_front && !mods
                };
                let take = st.filter.event(k, pressed, is_elig);
                if take
                    && is_menu
                    && held != pressed
                    && PostThreadMessageW(
                        st.thread,
                        ACTION,
                        WPARAM(k as usize),
                        LPARAM(pressed as isize),
                    )
                    .is_err()
                {
                    OPEN.store(false, Release)
                }
                take
            })
        })
        .unwrap_or(false)
    {
        return LRESULT(1);
    }
    CallNextHookEx(None, code, w, l)
}
unsafe fn run(module: usize, key: u32, thread: u32) -> Result<()> {
    TOGGLE_KEY.store(key, Release);
    CAPTURING.store(false, Release);
    let mut filter = KeyFilter::default();
    for k in 1..=254 {
        filter.event(k, down(k), false);
    }
    STATE.set(Some(State { filter, thread }));
    let hook = SetWindowsHookExW(
        WH_KEYBOARD_LL,
        Some(callback),
        Some(HINSTANCE(module as _)),
        0,
    )?;
    let mut msg = MSG::default();
    while OPEN.load(Acquire)
        || STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.filter.pending()))
    {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    CAPTURING.store(false, Release);
    UnhookWindowsHookEx(hook)
}
pub unsafe fn start(module: usize, key: u32) -> std::io::Result<()> {
    let thread = GetCurrentThreadId();
    RUNNING.store(true, Release);
    OPEN.store(true, Release);
    if let Err(e) = std::thread::Builder::new().spawn(move || {
        match std::panic::catch_unwind(|| run(module, key, thread)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => log(e),
            Err(_) => log("keyboard thread panic"),
        }
        OPEN.store(false, Release);
        RUNNING.store(false, Release);
    }) {
        OPEN.store(false, Release);
        RUNNING.store(false, Release);
        return Err(e);
    }
    Ok(())
}
