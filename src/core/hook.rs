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
/// Takes one key event. True if the key is the menu's and the game must not get it.
unsafe fn on_key(st: &mut State, k: u32, pressed: bool, alt: bool) -> bool {
    let toggle = TOGGLE_KEY.load(Acquire);
    let mods = modified() || alt;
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
}
unsafe extern "system" fn callback(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == 0
        && std::panic::catch_unwind(|| {
            let e = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if e.vkCode >= 256 {
                return false;
            }
            STATE.with_borrow_mut(|state| {
                state.as_mut().is_some_and(|st| {
                    on_key(st, e.vkCode, !e.flags.contains(LLKHF_UP), e.flags.contains(LLKHF_ALTDOWN))
                })
            })
        })
        .unwrap_or(false)
    {
        return LRESULT(1);
    }
    CallNextHookEx(None, code, w, l)
}
/// Key events from the keys' present state. The shared keys for Shift, Ctrl and Alt are left out:
/// like the hook, this gives the left and right ones.
unsafe fn poll_keys(st: &mut State, down: impl Fn(u32) -> bool) {
    for k in (8..=254).filter(|k| !matches!(k, 16..=18)) {
        let pressed = down(k);
        if pressed != st.filter.down(k) {
            on_key(st, k, pressed, false);
        }
    }
}
unsafe fn run(module: usize, key: u32, thread: u32) -> Result<()> {
    TOGGLE_KEY.store(key, Release);
    CAPTURING.store(false, Release);
    let mut filter = KeyFilter::default();
    for k in 1..=254 {
        filter.event(k, down(k), false);
    }
    STATE.set(Some(State { filter, thread }));
    // CNF reads the raw keyboard, and Windows then calls no keyboard hook of the same program.
    let poll = crate::runtime() == crate::Runtime::Cnf;
    let hook = if poll {
        None
    } else {
        Some(SetWindowsHookExW(WH_KEYBOARD_LL, Some(callback), Some(HINSTANCE(module as _)), 0)?)
    };
    let mut msg = MSG::default();
    while OPEN.load(Acquire)
        || STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.filter.pending()))
    {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
        if poll {
            STATE.with_borrow_mut(|s| s.as_mut().into_iter().for_each(|s| poll_keys(s, |k| down(k))));
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    CAPTURING.store(false, Release);
    hook.map_or(Ok(()), |hook| UnhookWindowsHookEx(hook))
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
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polled_keys_give_one_press_and_one_release() {
        let mut st = State { filter: KeyFilter::default(), thread: 0 };
        unsafe {
            poll_keys(&mut st, |k| k == DOWN || k == 16);
            assert!(st.filter.down(DOWN) && !st.filter.down(UP));
            // The shared Shift key is none of ours.
            assert!(!st.filter.down(16));
            poll_keys(&mut st, |_| false);
        }
        assert!(!st.filter.down(DOWN) && !st.filter.pending());
    }
}
