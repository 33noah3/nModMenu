use crate::{
    i18n::{ConnectedPad, PadStyle},
    input_block::{XInputGamepad, XInputGetStateFn, XInputState, original_xinput},
    keys::*,
};
use std::ffi::c_void;
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::*,
    },
    core::{s, w},
};

pub const BTN_DPAD_UP: u16 = 0x0001;
pub const BTN_DPAD_DOWN: u16 = 0x0002;
pub const BTN_DPAD_LEFT: u16 = 0x0004;
pub const BTN_DPAD_RIGHT: u16 = 0x0008;
pub const BTN_LEFT_THUMB: u16 = 0x0040;
pub const BTN_RIGHT_THUMB: u16 = 0x0080;
pub const BTN_LB: u16 = 0x0100;
pub const BTN_RB: u16 = 0x0200;
pub const BTN_A: u16 = 0x1000;
pub const BTN_B: u16 = 0x2000;
pub const BTN_Y: u16 = 0x8000;
#[allow(dead_code)]
pub const BTN_X: u16 = 0x4000;

const FIRST_REPEAT_MS: u64 = 400;
const REPEAT_MS: u64 = 95;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PadCombo {
    RbRight = 0,
    LbRb = 1,
    LsRs = 2,
    RbLeft = 3,
    Off = 4,
}

impl PadCombo {
    pub const COUNT: usize = 5;

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::RbRight,
            1 => Self::LbRb,
            2 => Self::LsRs,
            3 => Self::RbLeft,
            _ => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RbRight => "RB + Right",
            Self::LbRb => "LB + RB",
            Self::LsRs => "LS + RS",
            Self::RbLeft => "RB + Left",
            Self::Off => "Off",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::RbRight => "RB+Right",
            Self::LbRb => "LB+RB",
            Self::LsRs => "LS+RS",
            Self::RbLeft => "RB+Left",
            Self::Off => "B",
        }
    }

    pub fn ini_value(self) -> &'static str {
        match self {
            Self::RbRight => "RB+Right",
            Self::LbRb => "LB+RB",
            Self::LsRs => "LS+RS",
            Self::RbLeft => "RB+Left",
            Self::Off => "Off",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "rb+right" | "rb + right" => Self::RbRight,
            "lb+rb" | "lb + rb" => Self::LbRb,
            "ls+rs" | "ls + rs" | "l3+r3" => Self::LsRs,
            "rb+left" | "rb + left" => Self::RbLeft,
            "off" | "none" => Self::Off,
            _ => Self::RbLeft,
        }
    }

    pub fn pressed(self, buttons: u16) -> bool {
        match self {
            Self::RbRight => (buttons & BTN_RB) != 0 && (buttons & BTN_DPAD_RIGHT) != 0,
            Self::LbRb => (buttons & BTN_LB) != 0 && (buttons & BTN_RB) != 0,
            Self::LsRs => (buttons & BTN_LEFT_THUMB) != 0 && (buttons & BTN_RIGHT_THUMB) != 0,
            Self::RbLeft => (buttons & BTN_RB) != 0 && (buttons & BTN_DPAD_LEFT) != 0,
            Self::Off => false,
        }
    }
}

#[derive(Default)]
struct DirState {
    held: bool,
    blocked: bool,
    next_repeat: u64,
}

impl DirState {
    fn step(&mut self, down: bool, now: u64) -> bool {
        let mut fired = false;
        if down && !self.held {
            if !self.blocked {
                fired = true;
            }
            self.next_repeat = now.saturating_add(FIRST_REPEAT_MS);
        } else if down && !self.blocked && now >= self.next_repeat {
            fired = true;
            self.next_repeat = now.saturating_add(REPEAT_MS);
        }
        if !down {
            self.blocked = false;
        }
        self.held = down;
        fired
    }
}

#[derive(Default)]
pub struct PadTracker {
    open_held: bool,
    a_held: bool,
    b_held: bool,
    x_held: bool,
    y_held: bool,
    lb_held: bool,
    rb_held: bool,
    up: DirState,
    down: DirState,
    left: DirState,
    right: DirState,
}

#[derive(Default, PartialEq, Eq, Debug)]
pub struct PadEvents {
    pub toggle: bool,
    pub keys: Vec<u32>,
}

impl PadTracker {
    pub fn reset_menu_edges(&mut self, pad: XInputGamepad, combo: PadCombo) {
        self.open_held = combo.pressed(pad.buttons);
        self.a_held = (pad.buttons & BTN_A) != 0;
        self.b_held = (pad.buttons & BTN_B) != 0;
        self.x_held = pad.buttons & BTN_X != 0;
        self.y_held = (pad.buttons & BTN_Y) != 0;
        self.lb_held = (pad.buttons & BTN_LB) != 0;
        self.rb_held = (pad.buttons & BTN_RB) != 0;
        for d in [&mut self.up, &mut self.down, &mut self.left, &mut self.right] {
            d.blocked = true;
        }
        // Menu navigation is D-pad only; the left stick belongs to the game.
        self.up.held = (pad.buttons & BTN_DPAD_UP) != 0;
        self.down.held = (pad.buttons & BTN_DPAD_DOWN) != 0;
        self.left.held = (pad.buttons & BTN_DPAD_LEFT) != 0;
        self.right.held = (pad.buttons & BTN_DPAD_RIGHT) != 0;
    }

    pub fn update(&mut self, pad: XInputGamepad, combo: PadCombo, now: u64) -> PadEvents {
        let mut ev = PadEvents::default();
        let b = pad.buttons;
        let open = combo.pressed(b);
        if open && !self.open_held {
            ev.toggle = true;
        }
        self.open_held = open;

        // D-pad only for menu navigation; the left stick passes through to the
        // game while the menu is open and never moves or adjusts menu rows.
        let up = (b & BTN_DPAD_UP) != 0;
        let down = (b & BTN_DPAD_DOWN) != 0;
        let left = (b & BTN_DPAD_LEFT) != 0;
        let right = (b & BTN_DPAD_RIGHT) != 0;

        if !open && b & BTN_X != 0 && !self.x_held {ev.keys.push(BIND)}
        self.x_held=b & BTN_X != 0;
        let lb = (b & BTN_LB) != 0;
        let rb = (b & BTN_RB) != 0;
        if open {
            for d in [&mut self.up, &mut self.down, &mut self.left, &mut self.right] {
                d.blocked = true;
            }
            self.up.held = up;
            self.down.held = down;
            self.left.held = left;
            self.right.held = right;
            self.lb_held = lb;
            self.rb_held = rb;
        } else {
            if self.up.step(up, now) {
                ev.keys.push(UP);
            }
            if self.down.step(down, now) {
                ev.keys.push(DOWN);
            }
            if self.left.step(left, now) {
                ev.keys.push(LEFT);
            }
            if self.right.step(right, now) {
                ev.keys.push(RIGHT);
            }
            // LB/RB cycle the fullscreen workbench tabs. Suppress their edges
            // while the combo that opens/closes the menu is held so a close chord
            // such as RB + D-pad Left never leaks a tab change first.
            if lb && !self.lb_held {
                ev.keys.push(TAB_PREV);
            }
            if rb && !self.rb_held {
                ev.keys.push(TAB_NEXT);
            }
            self.lb_held = lb;
            self.rb_held = rb;
            let a = (b & BTN_A) != 0;
            let back = (b & BTN_B) != 0;
            let y = (b & BTN_Y) != 0;
            if a && !self.a_held {
                ev.keys.push(ENTER);
            }
            if back && !self.b_held {
                ev.keys.push(BACK);
            }
            if y && !self.y_held {
                ev.keys.push(FAV);
            }
            self.a_held = a;
            self.b_held = back;
            self.y_held = y;
        }

        ev
    }
}

pub struct XInputReader {
    lib: Option<HMODULE>,
    get_state: Option<XInputGetStateFn>,
    tried: bool,
}

impl Default for XInputReader {
    fn default() -> Self {
        Self {
            lib: None,
            get_state: None,
            tried: false,
        }
    }
}

impl XInputReader {
    pub unsafe fn poll(&mut self) -> Option<XInputGamepad> {
        let f = if let Some(orig) = original_xinput() {
            orig
        } else {
            if self.get_state.is_none() && !self.tried {
                self.tried = true;
                let lib = LoadLibraryW(w!("xinput1_4.dll"))
                    .or_else(|_| LoadLibraryW(w!("xinput1_3.dll")))
                    .ok();
                if let Some(m) = lib {
                    self.lib = Some(m);
                    self.get_state = GetProcAddress(m, s!("XInputGetState"))
                        .map(|p| core::mem::transmute(p));
                }
            }
            self.get_state?
        };
        for user in 0..4u32 {
            let mut state = XInputState::default();
            if f(user, &mut state) == 0 {
                return Some(state.gamepad);
            }
        }
        None
    }
}

impl Drop for XInputReader {
    fn drop(&mut self) {
        if let Some(lib) = self.lib.take() {
            let _ = unsafe { FreeLibrary(lib) };
        }
    }
}

// --- Connected controller brand for Button Icons = Auto ---
//
// XInput does not expose a vendor id, so a PlayStation pad that reaches us as
// XInput looks like an Xbox pad there. Raw Input device interface paths keep
// the USB/HID vendor id, which is enough to detect Sony pads (VID 054C:
// DualShock 4, DualSense, and compatible PS controllers) without installing
// or hooking anything. Detection failure always resolves Auto to Xbox.

const RIM_TYPEHID: u32 = 2;
const RIDI_DEVICENAME: u32 = 0x2000_0007;

#[repr(C)]
#[derive(Clone, Copy)]
struct RawInputDeviceList {
    h_device: *mut c_void,
    dw_type: u32,
}

#[allow(clashing_extern_declarations)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetRawInputDeviceList(
        list: *mut RawInputDeviceList,
        count: *mut u32,
        size: u32,
    ) -> u32;
    fn GetRawInputDeviceInfoW(
        device: *mut c_void,
        command: u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> u32;
}

/// Pure brand classifier over Raw Input device paths, kept testable.
pub(crate) fn detect_pad_from_paths(paths: &[String]) -> Option<ConnectedPad> {
    let mut xbox = false;
    for path in paths {
        let lower = path.to_ascii_lowercase();
        if lower.contains("vid_054c") || lower.contains("dualsense") || lower.contains("dualshock") {
            return Some(ConnectedPad::PlayStation);
        }
        if lower.contains("vid_045e") || lower.contains("xbox") {
            xbox = true;
        }
    }
    xbox.then_some(ConnectedPad::Xbox)
}

/// Detects the brand of an attached HID controller. Returns None when no
/// known pad brand can be identified, which makes Auto fall back to Xbox.
pub(crate) fn detect_connected_pad() -> Option<ConnectedPad> {
    let size = std::mem::size_of::<RawInputDeviceList>() as u32;
    let mut count = 0u32;
    let queried = unsafe { GetRawInputDeviceList(std::ptr::null_mut(), &mut count, size) };
    if queried == u32::MAX || count == 0 {
        return None;
    }
    let len = count as usize;
    let mut devices = vec![
        RawInputDeviceList {
            h_device: std::ptr::null_mut(),
            dw_type: 0,
        };
        len
    ];
    let got = unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, size) };
    if got == u32::MAX {
        return None;
    }
    let mut paths = Vec::new();
    for device in devices.iter().take(count as usize) {
        if device.dw_type != RIM_TYPEHID {
            continue;
        }
        let mut chars = 0u32;
        unsafe {
            GetRawInputDeviceInfoW(
                device.h_device,
                RIDI_DEVICENAME,
                std::ptr::null_mut(),
                &mut chars,
            );
        }
        if chars == 0 || chars > 4096 {
            continue;
        }
        let mut buf = vec![0u16; chars as usize + 1];
        let mut buf_chars = buf.len() as u32;
        let written = unsafe {
            GetRawInputDeviceInfoW(
                device.h_device,
                RIDI_DEVICENAME,
                buf.as_mut_ptr().cast(),
                &mut buf_chars,
            )
        };
        if written == u32::MAX || written == 0 {
            continue;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if let Ok(path) = String::from_utf16(&buf[..end])
            && !path.is_empty()
        {
            paths.push(path);
        }
    }
    detect_pad_from_paths(&paths)
}

/// Logs one line when Auto changes its effective glyph style due to a
/// controller connect/disconnect. The caller updates the menu state.
pub(crate) fn log_style_change(before: PadStyle, after: PadStyle) {
    crate::log(format!(
        "i18n: PadStyle changed {} -> {} (source=Auto)",
        before.label(),
        after.label()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_input_paths_detect_playstation_and_xbox_brands() {
        assert_eq!(
            detect_pad_from_paths(&["\\\\?\\HID#VID_054C&PID_0CE6#7&1".into()]),
            Some(ConnectedPad::PlayStation)
        );
        assert_eq!(
            detect_pad_from_paths(&["\\\\?\\HID#VID_054c&PID_05C4".into()]),
            Some(ConnectedPad::PlayStation)
        );
        assert_eq!(
            detect_pad_from_paths(&["\\\\?\\HID#VID_045E&PID_0B13".into()]),
            Some(ConnectedPad::Xbox)
        );
        // Mice, keyboards and unrelated HID devices are not controllers.
        assert_eq!(
            detect_pad_from_paths(&["\\\\?\\HID#VID_046D&PID_C52B".into()]),
            None
        );
        assert_eq!(detect_pad_from_paths(&[]), None);
        // A paired PlayStation pad wins over a simultaneously attached Xbox pad.
        assert_eq!(
            detect_pad_from_paths(&[
                "\\\\?\\HID#VID_045E&PID_0B13".into(),
                "\\\\?\\HID#VID_054C&PID_0CE6".into(),
            ]),
            Some(ConnectedPad::PlayStation)
        );
    }
}
