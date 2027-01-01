use crate::log;
use std::{
    ffi::{CStr, c_void},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU16, AtomicU64, AtomicUsize, Ordering},
    },
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;

const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_FREE: u32 = 0x10000;
const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
const MIN_GAME_IMAGE_SIZE: u32 = 0x0abc_e3a0;

// Game build 1.0.2.1 (b99f876b) globals / functions used for the input
// choke points that VODKA drives independently of its GameInput HLE hub.
const GAME_HLE_INPUT_GLOBAL: usize = 0x09ab_15e8;
/// The game's import slot for GameInputCreate. Darner and Tequila Native put their own library there for mods and
/// lets the pad and keys pass through it, but only once a mod has asked for it.
const GAME_INPUT_CREATE_SLOT: usize = 0x0679_3f10;
const GAME_KBM_SET_SOURCE: usize = 0x00a7_5a50;
const KBM_VERIFY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x70];
const KBM_REPLACE_LEN: usize = 7;

#[allow(clashing_extern_declarations)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualProtect(
        address: *mut c_void,
        size: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn VirtualQuery(
        address: *const c_void,
        buffer: *mut MemoryBasicInformation,
        length: usize,
    ) -> usize;
    fn VirtualAlloc(
        address: *mut c_void,
        size: usize,
        alloc_type: u32,
        protect: u32,
    ) -> *mut c_void;
    fn FlushInstructionCache(
        process: *mut c_void,
        base: *const c_void,
        size: usize,
    ) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn GetCurrentProcessId() -> u32;
    fn GetTickCount64() -> u64;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Module32FirstW(snapshot: *mut c_void, entry: *mut ModuleEntry32W) -> i32;
    fn Module32NextW(snapshot: *mut c_void, entry: *mut ModuleEntry32W) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[allow(clashing_extern_declarations)]
#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(vk: i32) -> i16;
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(hwnd: *mut c_void, pid: *mut u32) -> u32;
    fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
    fn CallWindowProcW(prev: isize, hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
}

#[repr(C)]
struct ModuleEntry32W {
    size: u32,
    module_id: u32,
    process_id: u32,
    global_count: u32,
    process_count: u32,
    base: *mut u8,
    base_size: u32,
    module: *mut c_void,
    name: [u16; 256],
    path: [u16; 260],
}

#[repr(C)]
struct MemoryBasicInformation {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    partition_id: u16,
    _pad: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    region_type: u32,
}

// Raw XINPUT_STATE layout (exact Windows ABI, zero extra crate features required).
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct XInputGamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XInputState {
    pub packet_number: u32,
    pub gamepad: XInputGamepad,
}

/// GameInput's `IGameInputReading::GetKeyState` entry layout (12 bytes C ABI).
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct GameKeyState {
    pub scan_code: u32,
    pub code_point: u32,
    pub virtual_key: u8,
    pub dead_key: u8,
    pub _pad: [u8; 2],
}

/// VODKA GameInput HLE's gamepad reading layout (`PadState`, 28 bytes C ABI).
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct GameInputPadState {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

const _: () = assert!(std::mem::size_of::<GameKeyState>() == 12);
const _: () = assert!(std::mem::size_of::<GameInputPadState>() == 28);

pub type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
type GetAsyncKeyStateFn = unsafe extern "system" fn(i32) -> i16;
type GetKeyStateFn = unsafe extern "system" fn(i32) -> i16;
type GetRawInputDataFn = unsafe extern "system" fn(
    hraw: usize,
    command: u32,
    data: *mut c_void,
    size: *mut u32,
    header_size: u32,
) -> u32;

const ERROR_SUCCESS: u32 = 0;
const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
// While the menu is open `keep_blocking` refreshes this heartbeat every UI
// frame (~8 ms). The lease is deliberately longer than one frame so a slow
// paint, screenshot or 3D stage creation stall can never let a held trigger,
// stick, button or key leak into gameplay for that gap. `stop_blocking`
// clears the timestamp and releases immediately on close.
const HOLD_MS: u64 = 1500;
const MAX_SLOTS: usize = 8;

static INSTALLED: AtomicBool = AtomicBool::new(false);
static BLOCK_ASKED_AT: AtomicU64 = AtomicU64::new(0);
static SESSION_ACTIVE: AtomicBool = AtomicBool::new(false);

// Mouse state captured by the game-window WndProc subclass while the menu holds
// input. The menu window is click-through, so the game window receives these
// messages; they stay swallowed so the player cannot fire/aim while dragging.
static POINTER_X: AtomicI32 = AtomicI32::new(0);
static POINTER_Y: AtomicI32 = AtomicI32::new(0);
static POINTER_LEFT: AtomicBool = AtomicBool::new(false);
static POINTER_RIGHT: AtomicBool = AtomicBool::new(false);
static POINTER_WHEEL: AtomicI32 = AtomicI32::new(0);
static POINTER_MOVED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerState {
    pub x: i32,
    pub y: i32,
    pub left: bool,
    pub right: bool,
    pub wheel: i32,
    pub moved: bool,
}

pub fn pointer_frame() -> PointerState {
    PointerState {
        x: POINTER_X.load(Ordering::Relaxed),
        y: POINTER_Y.load(Ordering::Relaxed),
        left: POINTER_LEFT.load(Ordering::Relaxed),
        right: POINTER_RIGHT.load(Ordering::Relaxed),
        wheel: POINTER_WHEEL.swap(0, Ordering::AcqRel),
        moved: POINTER_MOVED.swap(false, Ordering::AcqRel),
    }
}

pub fn reset_pointer() {
    POINTER_LEFT.store(false, Ordering::Release);
    POINTER_RIGHT.store(false, Ordering::Release);
    POINTER_WHEEL.store(0, Ordering::Release);
    POINTER_MOVED.store(false, Ordering::Release);
}

static ORIG_XINPUT: AtomicUsize = AtomicUsize::new(0);
static ORIG_ASYNC_KEY: AtomicUsize = AtomicUsize::new(0);
static ORIG_KEY_STATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_RAW_INPUT: AtomicUsize = AtomicUsize::new(0);

static XINPUT_SLOTS: [AtomicUsize; MAX_SLOTS] = [const { AtomicUsize::new(0) }; MAX_SLOTS];
static ASYNC_SLOTS: [AtomicUsize; MAX_SLOTS] = [const { AtomicUsize::new(0) }; MAX_SLOTS];
static KEY_STATE_SLOTS: [AtomicUsize; MAX_SLOTS] = [const { AtomicUsize::new(0) }; MAX_SLOTS];
static RAW_INPUT_SLOTS: [AtomicUsize; MAX_SLOTS] = [const { AtomicUsize::new(0) }; MAX_SLOTS];

// Counts from the last IAT install, for the once-per-open summary line.
static IAT_XINPUT_COUNT: AtomicUsize = AtomicUsize::new(0);
static IAT_ASYNC_COUNT: AtomicUsize = AtomicUsize::new(0);
static IAT_RAW_COUNT: AtomicUsize = AtomicUsize::new(0);
static IAT_KEY_STATE_COUNT: AtomicUsize = AtomicUsize::new(0);

// Sticky buttons/keys held when the menu closed stay hidden from the game until released.
static STICKY_PAD: [AtomicU16; 4] = [const { AtomicU16::new(0) }; 4];
static STICKY_PAD_AXES: [AtomicU8; 4] = [const { AtomicU8::new(0) }; 4];
static STICKY_KEYS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

// HLE GameInput reading filter sticky state (one game keyboard / pad).
static KEY_STICKY: Mutex<[u64; 4]> = Mutex::new([0; 4]);
static PAD_STICKY: Mutex<PadSticky> = Mutex::new(PadSticky::new());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadSticky {
    pub buttons: u32,
    pub axes: u8,
}

impl PadSticky {
    pub const fn new() -> Self {
        Self { buttons: 0, axes: 0 }
    }
}

/// Normal menus keep triggers and both sticks. Workbench capture is
/// applied separately before this default passthrough.
fn xinput_passthrough(pad: &XInputGamepad) -> XInputGamepad {
    XInputGamepad {
        left_trigger: pad.left_trigger,
        right_trigger: pad.right_trigger,
        thumb_lx: pad.thumb_lx,
        thumb_ly: pad.thumb_ly,
        thumb_rx: pad.thumb_rx,
        thumb_ry: pad.thumb_ry,
        ..Default::default()
    }
}

fn hle_pad_passthrough(pad: &GameInputPadState) -> GameInputPadState {
    GameInputPadState {
        left_trigger: pad.left_trigger,
        right_trigger: pad.right_trigger,
        left_x: pad.left_x,
        left_y: pad.left_y,
        right_x: pad.right_x,
        right_y: pad.right_y,
        ..Default::default()
    }
}

/// Pure sticky-button filter for controller state passed to the game (legacy XInput helper).
pub fn filter_pad_for_game(pad: &mut XInputGamepad, holding: bool, sticky: &mut u16) {
    if holding {
        *sticky |= pad.buttons;
        *pad = xinput_passthrough(pad);
    } else if *sticky != 0 {
        *sticky &= pad.buttons;
        pad.buttons &= !*sticky;
    }
}

const XINPUT_TRIGGER_ON: u8 = 30;
const XINPUT_STICK_ON: i16 = 6500;

fn xinput_stick_on(v: i16) -> bool {
    v.abs() > XINPUT_STICK_ON
}

fn xinput_axes_mask(pad: &XInputGamepad) -> u8 {
    let mut m = 0u8;
    if pad.left_trigger > XINPUT_TRIGGER_ON {
        m |= 1;
    }
    if pad.right_trigger > XINPUT_TRIGGER_ON {
        m |= 2;
    }
    if xinput_stick_on(pad.thumb_lx) {
        m |= 4;
    }
    if xinput_stick_on(pad.thumb_ly) {
        m |= 8;
    }
    if xinput_stick_on(pad.thumb_rx) {
        m |= 16;
    }
    if xinput_stick_on(pad.thumb_ry) {
        m |= 32;
    }
    m
}

/// Sticks and triggers steer the weapon studio or the freecam, not the player.
fn captures_axes() -> bool {
    crate::weapons::preview3d::owns_axes() || crate::freecam::holds_player()
}

/// Normal menus pass analog input through. The weapon studio and the freecam capture
/// both sticks and triggers and keeps deflected axes masked until neutral.
pub fn filter_xinput_for_game(
    pad: &mut XInputGamepad,
    holding: bool,
    sticky_buttons: &mut u16,
    sticky_axes: &mut u8,
) {
    filter_xinput_axes(pad, holding, captures_axes(), sticky_buttons, sticky_axes);
}

fn filter_xinput_axes(
    pad: &mut XInputGamepad,
    holding: bool,
    studio: bool,
    sticky_buttons: &mut u16,
    sticky_axes: &mut u8,
) {
    if holding {
        *sticky_buttons = pad.buttons;
        if studio {
            *sticky_axes = xinput_axes_mask(pad);
            *pad = XInputGamepad::default();
            return;
        }
        *pad = xinput_passthrough(pad);
    } else if *sticky_buttons != 0 {
        *sticky_buttons &= pad.buttons;
        pad.buttons &= !*sticky_buttons;
    }
    let active = xinput_axes_mask(pad);
    let mut remaining = 0u8;
    let mut mask_axis = |bit: u8, value: &mut dyn FnMut()| -> bool {
        if (*sticky_axes & bit) != 0 {
            if (active & bit) != 0 {
                remaining |= bit;
                value();
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    if mask_axis(1, &mut || pad.left_trigger = 0) {}
    if mask_axis(2, &mut || pad.right_trigger = 0) {}
    if mask_axis(4, &mut || pad.thumb_lx = 0) {}
    if mask_axis(8, &mut || pad.thumb_ly = 0) {}
    if mask_axis(16, &mut || pad.thumb_rx = 0) {}
    if mask_axis(32, &mut || pad.thumb_ry = 0) {}
    *sticky_axes = remaining;
}

const HLE_PAD_AXIS_ON: f32 = 0.15;

fn hle_pad_active(field: usize, pad: &GameInputPadState) -> bool {
    match field {
        0 => pad.left_trigger > HLE_PAD_AXIS_ON,
        1 => pad.right_trigger > HLE_PAD_AXIS_ON,
        2 => pad.left_x.abs() > HLE_PAD_AXIS_ON,
        3 => pad.left_y.abs() > HLE_PAD_AXIS_ON,
        4 => pad.right_x.abs() > HLE_PAD_AXIS_ON,
        5 => pad.right_y.abs() > HLE_PAD_AXIS_ON,
        _ => false,
    }
}

fn hle_pad_axes_mask(pad: &GameInputPadState) -> u8 {
    let mut m = 0u8;
    for field in 0..6 {
        if hle_pad_active(field, pad) {
            m |= 1 << field;
        }
    }
    m
}

fn hle_pad_zero_axis(field: usize, pad: &mut GameInputPadState) {
    match field {
        0 => pad.left_trigger = 0.0,
        1 => pad.right_trigger = 0.0,
        2 => pad.left_x = 0.0,
        3 => pad.left_y = 0.0,
        4 => pad.right_x = 0.0,
        5 => pad.right_y = 0.0,
        _ => {}
    }
}

/// Apply the same workbench capture and sticky release to GameInput.
pub fn filter_hle_pad_for_game(
    pad: &mut GameInputPadState,
    holding: bool,
    sticky: &mut PadSticky,
) {
    filter_hle_axes(pad, holding, captures_axes(), sticky);
}

fn filter_hle_axes(
    pad: &mut GameInputPadState,
    holding: bool,
    studio: bool,
    sticky: &mut PadSticky,
) {
    if holding {
        sticky.buttons = pad.buttons;
        if studio {
            sticky.axes = hle_pad_axes_mask(pad);
            *pad = GameInputPadState::default();
            return;
        }
        *pad = hle_pad_passthrough(pad);
    } else if sticky.buttons != 0 {
        sticky.buttons &= pad.buttons;
        pad.buttons &= !sticky.buttons;
    }
    if sticky.axes != 0 {
        let mut remaining = 0u8;
        for field in 0..6 {
            let bit = 1u8 << field;
            if (sticky.axes & bit) != 0 {
                if hle_pad_active(field, pad) {
                    remaining |= bit;
                    hle_pad_zero_axis(field, pad);
                }
            }
        }
        sticky.axes = remaining;
    }
}

/// Pure keyboard reading filter: zeroes every key while holding and keeps keys
/// held at close hidden until they are physically released.
pub fn filter_keys_for_game(keys: &mut [GameKeyState], holding: bool, sticky: &mut [u64; 4]) {
    let mut present = [0u64; 4];
    for k in keys.iter() {
        if k.virtual_key != 0 || k.scan_code != 0 {
            let vk = k.virtual_key as usize;
            present[vk / 64] |= 1u64 << (vk % 64);
        }
    }
    if holding {
        *sticky = present;
        for k in keys.iter_mut() {
            *k = GameKeyState::default();
        }
        return;
    }
    for k in keys.iter_mut() {
        if k.virtual_key != 0 || k.scan_code != 0 {
            let vk = k.virtual_key as usize;
            if (sticky[vk / 64] & (1u64 << (vk % 64))) != 0 {
                *k = GameKeyState::default();
            }
        }
    }
    for (word, present_word) in sticky.iter_mut().zip(present.iter()) {
        *word &= *present_word;
    }
}

/// Moves the keys that are left to the front and returns how many there are. Darner and Tequila Native take
/// every returned entry for a key that is down, also a zeroed one.
fn compact_keys(keys: &mut [GameKeyState]) -> usize {
    let mut kept = 0;
    for i in 0..keys.len() {
        if keys[i] != GameKeyState::default() {
            keys.swap(kept, i);
            kept += 1;
        }
    }
    kept
}

/// Pure key-block filter: blocks all keyboard/mouse virtual keys while holding,
/// and keeps keys held at close hidden until physically released.
pub fn should_block_vk(vk: i32) -> bool {
    (1..=0xFE).contains(&vk)
}

#[cfg(test)]
pub fn filter_key_for_game(vk: i32, raw_state: i16, holding: bool, sticky: &mut [u64; 4]) -> i16 {
    if !should_block_vk(vk) {
        return raw_state;
    }
    let k = vk as usize;
    let word = k / 64;
    let bit = 1u64 << (k % 64);
    let down = raw_state < 0;
    if holding {
        if down {
            sticky[word] |= bit;
        }
        return 0;
    }
    if (sticky[word] & bit) != 0 {
        if down {
            return 0;
        }
        sticky[word] &= !bit;
    }
    raw_state
}

/// Whether the game gets no input: the menu is open, or the freecam flies while the player stands.
#[inline]
pub(crate) fn is_holding() -> bool {
    menu_holding() || crate::freecam::holds_player()
}

fn menu_holding() -> bool {
    let asked = BLOCK_ASKED_AT.load(Ordering::Acquire);
    if asked == 0 {
        return false;
    }
    let now = unsafe { GetTickCount64() };
    now.saturating_sub(asked) < HOLD_MS
}

unsafe extern "system" fn hooked_xinput_get_state(user: u32, state: *mut XInputState) -> u32 {
    let orig_addr = ORIG_XINPUT.load(Ordering::Acquire);
    if orig_addr == 0 {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    let orig: XInputGetStateFn = core::mem::transmute(orig_addr);
    let res = orig(user, state);
    if res != ERROR_SUCCESS || state.is_null() || user >= 4 {
        return res;
    }
    let holding = is_holding();
    let idx = user as usize;
    let mut sticky_buttons = STICKY_PAD[idx].load(Ordering::Relaxed);
    let mut sticky_axes = STICKY_PAD_AXES[idx].load(Ordering::Relaxed);
    filter_xinput_for_game(
        &mut (*state).gamepad,
        holding,
        &mut sticky_buttons,
        &mut sticky_axes,
    );
    STICKY_PAD[idx].store(sticky_buttons, Ordering::Relaxed);
    STICKY_PAD_AXES[idx].store(sticky_axes, Ordering::Relaxed);
    res
}

fn filter_atomic_key(vk: i32, raw_state: i16, holding: bool) -> i16 {
    if !should_block_vk(vk) {
        return raw_state;
    }
    let k = vk as usize;
    let word = k / 64;
    let bit = 1u64 << (k % 64);
    let down = raw_state < 0;
    if holding {
        if down {
            STICKY_KEYS[word].fetch_or(bit, Ordering::Relaxed);
        }
        return 0;
    }
    let cur = STICKY_KEYS[word].load(Ordering::Relaxed);
    if (cur & bit) != 0 {
        if down {
            return 0;
        }
        STICKY_KEYS[word].fetch_and(!bit, Ordering::Relaxed);
    }
    raw_state
}

unsafe extern "system" fn hooked_get_async_key_state(vk: i32) -> i16 {
    let orig_addr = ORIG_ASYNC_KEY.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: GetAsyncKeyStateFn = core::mem::transmute(orig_addr);
    let raw = orig(vk);
    filter_atomic_key(vk, raw, is_holding())
}

unsafe extern "system" fn hooked_get_key_state(vk: i32) -> i16 {
    let orig_addr = ORIG_KEY_STATE.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: GetKeyStateFn = core::mem::transmute(orig_addr);
    let raw = orig(vk);
    filter_atomic_key(vk, raw, is_holding())
}

/// CNF reads its keyboard only here: without the release it would take a key that was down when
/// the menu opened as held for good.
unsafe fn is_key_release(hraw: usize) -> bool {
    use windows::Win32::UI::Input::{GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT};
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let got = GetRawInputData(
        HRAWINPUT(hraw as _),
        RID_INPUT,
        Some((&raw mut raw).cast()),
        &mut size,
        size_of::<RAWINPUTHEADER>() as u32,
    );
    got != u32::MAX && is_release(&raw)
}

fn is_release(raw: &windows::Win32::UI::Input::RAWINPUT) -> bool {
    const RIM_TYPEKEYBOARD: u32 = 1;
    const RI_KEY_BREAK: u16 = 1;
    raw.header.dwType == RIM_TYPEKEYBOARD && unsafe { raw.data.keyboard.Flags } & RI_KEY_BREAK != 0
}

unsafe extern "system" fn hooked_get_raw_input_data(
    hraw: usize,
    command: u32,
    data: *mut c_void,
    size: *mut u32,
    header_size: u32,
) -> u32 {
    if is_holding() && !(crate::runtime() == crate::Runtime::Cnf && is_key_release(hraw)) {
        // VODKA's 1:1 mouse-look raw_input() treats u32::MAX as failure and
        // drops the packet, so no camera delta accumulates while the menu is open.
        return u32::MAX;
    }
    let orig_addr = ORIG_RAW_INPUT.load(Ordering::Acquire);
    if orig_addr == 0 {
        return u32::MAX;
    }
    let orig: GetRawInputDataFn = core::mem::transmute(orig_addr);
    orig(hraw, command, data, size, header_size)
}

// --- PE IAT patching on host exe (vodka.exe / darner.exe / larp.exe) ---

#[repr(C)]
struct ImageImportDescriptor {
    original_first_thunk: u32,
    time_date_stamp: u32,
    forwarder_chain: u32,
    name: u32,
    first_thunk: u32,
}

unsafe fn swap_iat_slot(slot: *mut usize, new_fn: usize) -> Option<usize> {
    let mut old_prot = 0u32;
    if VirtualProtect(
        slot as *mut c_void,
        core::mem::size_of::<usize>(),
        PAGE_READWRITE,
        &mut old_prot,
    ) == 0
    {
        return None;
    }
    let prev = (*(slot as *const AtomicUsize)).swap(new_fn, Ordering::AcqRel);
    let mut ignored = 0u32;
    let _ = VirtualProtect(
        slot as *mut c_void,
        core::mem::size_of::<usize>(),
        old_prot,
        &mut ignored,
    );
    Some(prev)
}

unsafe fn record_slot(slots: &[AtomicUsize; MAX_SLOTS], slot_addr: usize) {
    for s in slots {
        if s.compare_exchange(0, slot_addr, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            return;
        }
    }
}

unsafe fn restore_slots(slots: &[AtomicUsize; MAX_SLOTS], orig: &AtomicUsize) {
    let orig_fn = orig.load(Ordering::Acquire);
    if orig_fn == 0 {
        return;
    }
    for s in slots {
        let addr = s.swap(0, Ordering::AcqRel);
        if addr != 0 {
            let _ = swap_iat_slot(addr as *mut usize, orig_fn);
        }
    }
}

/// Hooks the host executable's IAT for `XInputGetState`, `GetAsyncKeyState`,
/// `GetKeyState`, and `GetRawInputData`. In Tequila Native the executable is the game
/// itself; pads, keys and the raw mouse are read by Tequila's library, so its IAT is hooked.
/// Does not modify `nModMenu.dll`'s own imports, so the menu continues reading real input.
pub unsafe fn install() {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        log("input: IAT install skipped (already installed)");
        return;
    }
    let native = crate::runtime() == crate::Runtime::TequilaNative;
    let host = if native { crate::TEQUILA_LIBRARY } else { windows::core::PCWSTR::null() };
    let exe = match GetModuleHandleW(host) {
        Ok(h) => h,
        Err(e) => {
            log(format!("input: IAT install skipped (GetModuleHandleW failed: {e})"));
            return;
        }
    };
    let base = exe.0 as usize;
    if base < 0x10000 {
        log(format!("input: IAT install skipped (invalid exe base {base:#x})"));
        return;
    }
    // Validate DOS + PE32+ headers.
    let mz = *(base as *const u16);
    if mz != 0x5A4D {
        log(format!("input: IAT install skipped (host exe at {base:#x} has bad MZ {mz:#x})"));
        return;
    }
    let lfanew = *((base + 0x3C) as *const u32) as usize;
    if !(0x40..=0x1000).contains(&lfanew) {
        log(format!("input: IAT install skipped (invalid e_lfanew={lfanew:#x})"));
        return;
    }
    let pe = base + lfanew;
    let sig = *(pe as *const u32);
    if sig != 0x0000_4550 {
        log(format!("input: IAT install skipped (bad PE signature {sig:#x})"));
        return;
    }
    let magic = *((pe + 0x18) as *const u16);
    if magic != 0x020B {
        log(format!("input: IAT install skipped (not PE32+, magic={magic:#x})"));
        return;
    }
    // DataDirectory[1] (IMPORT) in PE32+ OptionalHeader is at pe + 0x18 + 0x70 + 8 = pe + 0x90.
    let import_rva = *((pe + 0x90) as *const u32) as usize;
    if import_rva == 0 {
        log("input: IAT install skipped (host exe has no import directory)");
        return;
    }

    let mut desc = (base + import_rva) as *const ImageImportDescriptor;
    let mut xinput_count = 0usize;
    let mut async_count = 0usize;
    let mut keystate_count = 0usize;
    let mut raw_count = 0usize;
    let mut swap_failures = 0usize;

    while (*desc).name != 0 {
        let dll_name = CStr::from_ptr((base + (*desc).name as usize) as *const i8)
            .to_str()
            .unwrap_or("");
        let is_xinput = dll_name.eq_ignore_ascii_case("xinput1_4.dll")
            || dll_name.eq_ignore_ascii_case("xinput1_3.dll");
        let is_user32 = dll_name.eq_ignore_ascii_case("user32.dll");

        if is_xinput || is_user32 {
            let mut thunk = (base + (*desc).first_thunk as usize) as *mut usize;
            let orig_rva = if (*desc).original_first_thunk != 0 {
                (*desc).original_first_thunk
            } else {
                (*desc).first_thunk
            };
            let mut names = (base + orig_rva as usize) as *const u64;
            while *names != 0 {
                let entry = *names;
                let by_ord = (entry & (1u64 << 63)) != 0;
                if is_xinput {
                    let is_get_state = if by_ord {
                        (entry & 0xFFFF) == 2
                    } else {
                        let name_ptr = (base + (entry as usize) + 2) as *const i8;
                        CStr::from_ptr(name_ptr).to_str().ok() == Some("XInputGetState")
                    };
                    let hook_fn = hooked_xinput_get_state as *const () as usize;
                    if is_get_state && *thunk != hook_fn {
                        if let Some(prev) = swap_iat_slot(thunk, hook_fn) {
                            let _ = ORIG_XINPUT.compare_exchange(
                                0,
                                prev,
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            );
                            record_slot(&XINPUT_SLOTS, thunk as usize);
                            xinput_count += 1;
                        } else {
                            swap_failures += 1;
                        }
                    }
                } else if is_user32 && !by_ord {
                    let name_ptr = (base + (entry as usize) + 2) as *const i8;
                    let async_fn = hooked_get_async_key_state as *const () as usize;
                    let state_fn = hooked_get_key_state as *const () as usize;
                    let raw_fn = hooked_get_raw_input_data as *const () as usize;
                    match CStr::from_ptr(name_ptr).to_str().ok() {
                        Some("GetAsyncKeyState") if *thunk != async_fn => {
                            if let Some(prev) = swap_iat_slot(thunk, async_fn) {
                                let _ = ORIG_ASYNC_KEY.compare_exchange(
                                    0,
                                    prev,
                                    Ordering::AcqRel,
                                    Ordering::Acquire,
                                );
                                record_slot(&ASYNC_SLOTS, thunk as usize);
                                async_count += 1;
                            } else {
                                swap_failures += 1;
                            }
                        }
                        Some("GetKeyState") if *thunk != state_fn => {
                            if let Some(prev) = swap_iat_slot(thunk, state_fn) {
                                let _ = ORIG_KEY_STATE.compare_exchange(
                                    0,
                                    prev,
                                    Ordering::AcqRel,
                                    Ordering::Acquire,
                                );
                                record_slot(&KEY_STATE_SLOTS, thunk as usize);
                                keystate_count += 1;
                            } else {
                                swap_failures += 1;
                            }
                        }
                        Some("GetRawInputData") if *thunk != raw_fn => {
                            if let Some(prev) = swap_iat_slot(thunk, raw_fn) {
                                let _ = ORIG_RAW_INPUT.compare_exchange(
                                    0,
                                    prev,
                                    Ordering::AcqRel,
                                    Ordering::Acquire,
                                );
                                record_slot(&RAW_INPUT_SLOTS, thunk as usize);
                                raw_count += 1;
                            } else {
                                swap_failures += 1;
                            }
                        }
                        _ => {}
                    }
                }
                thunk = thunk.add(1);
                names = names.add(1);
            }
        }
        desc = desc.add(1);
    }

    IAT_XINPUT_COUNT.store(xinput_count, Ordering::Release);
    IAT_ASYNC_COUNT.store(async_count, Ordering::Release);
    IAT_RAW_COUNT.store(raw_count, Ordering::Release);
    IAT_KEY_STATE_COUNT.store(keystate_count, Ordering::Release);
    log(format!(
        "input: IAT hooks installed (XInputGetState={xinput_count}, GetAsyncKeyState={async_count}, GetKeyState={keystate_count}, GetRawInputData={raw_count}, swap_failed={swap_failures})"
    ));
    log("input: pad passthrough outside weapon preview = L2/R2 analog triggers + left stick axes + right stick axes (XInput thumb_lx/thumb_ly/thumb_rx/thumb_ry, GameInput left_x/left_y/right_x/right_y); all buttons (incl. R3/L3 clicks) and D-pad stay blocked");
}

// --- Game image helpers ---

static GAME_BASE: AtomicUsize = AtomicUsize::new(0);

unsafe fn is_game_pe(base: usize) -> bool {
    if base < 0x10000 {
        return false;
    }
    let mz = *(base as *const u16);
    if mz != 0x5A4D {
        return false;
    }
    let lfanew = *((base + 0x3C) as *const u32) as usize;
    if !(0x40..=0x1000).contains(&lfanew) {
        return false;
    }
    let pe = base + lfanew;
    if *(pe as *const u32) != 0x0000_4550 {
        return false;
    }
    *((pe + 0x18) as *const u16) == 0x020B
}

fn find_game_module() -> Option<(usize, u32)> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0);
        if snap.is_null() || snap == (-1isize as *mut c_void) {
            return None;
        }
        let mut entry: ModuleEntry32W = core::mem::zeroed();
        entry.size = core::mem::size_of::<ModuleEntry32W>() as u32;
        let mut found = None;
        if Module32FirstW(snap, &mut entry) != 0 {
            loop {
                let base = entry.base as usize;
                if entry.base_size >= MIN_GAME_IMAGE_SIZE && is_game_pe(base) {
                    found = Some((base, entry.base_size));
                    break;
                }
                if Module32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

fn game_base() -> Option<usize> {
    let cached = GAME_BASE.load(Ordering::Acquire);
    if cached != 0 {
        return Some(cached);
    }
    let (base, _) = find_game_module()?;
    GAME_BASE.store(base, Ordering::Release);
    Some(base)
}

// --- Inline hook on the game's KBM source setter (VODKA native actions) ---

static KBM_PATCH_STATE: AtomicU8 = AtomicU8::new(0); // 0 = untried, 1 = installed, 2 = skipped
static KBM_ORIG_TRAMP: AtomicUsize = AtomicUsize::new(0);
static KBM_ORIG_QWORD: AtomicU64 = AtomicU64::new(0);
static KBM_PATCH_ADDR: AtomicUsize = AtomicUsize::new(0);

type KbmSetSourceFn = unsafe extern "win64" fn(usize, *mut f32, u32, *const u32, f32);

unsafe fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut u8> {
    const GRANULARITY: usize = 0x10000;
    const MAX_DIST: usize = 0x7000_0000;

    let try_range = |start: usize, end: usize| -> Option<*mut u8> {
        let mut cur = (start + GRANULARITY - 1) & !(GRANULARITY - 1);
        while cur < end {
            let mut mbi: MemoryBasicInformation = unsafe { core::mem::zeroed() };
            let got = unsafe {
                VirtualQuery(
                    cur as *const c_void,
                    &mut mbi,
                    core::mem::size_of::<MemoryBasicInformation>(),
                )
            };
            if got == 0 || mbi.region_size == 0 {
                break;
            }
            let region_end = (mbi.base_address as usize).saturating_add(mbi.region_size);
            if mbi.state == MEM_FREE {
                let candidate = (cur + GRANULARITY - 1) & !(GRANULARITY - 1);
                if candidate + 0x1000 <= region_end && candidate < end {
                    let p = unsafe {
                        VirtualAlloc(
                            candidate as *mut c_void,
                            0x1000,
                            MEM_COMMIT | MEM_RESERVE,
                            PAGE_READWRITE,
                        )
                    };
                    if !p.is_null() {
                        return Some(p as *mut u8);
                    }
                }
            }
            cur = (region_end + GRANULARITY - 1) & !(GRANULARITY - 1);
        }
        None
    };

    let above_start = near_base.saturating_add(image_size);
    let above_end = near_base.saturating_add(MAX_DIST);
    if let Some(p) = try_range(above_start, above_end) {
        return Some(p);
    }
    let below_start = near_base.saturating_sub(MAX_DIST).max(0x1000_0000);
    let below_end = near_base.saturating_sub(GRANULARITY);
    try_range(below_start, below_end)
}

unsafe extern "win64" fn hooked_kbm_set_source(
    device: usize,
    state: *mut f32,
    src: u32,
    flags: *const u32,
    value: f32,
) {
    if is_holding() && value != 0.0 {
        // VODKA's native_actions injects wheel pulses / PC actions directly into
        // the game's KBM source slots. Block non-zero values while the menu is
        // open; keep zero passes so any source that was active before opening is
        // cleared by VODKA's own next state update.
        return;
    }
    let tramp = KBM_ORIG_TRAMP.load(Ordering::Acquire);
    if tramp != 0 {
        let orig: KbmSetSourceFn = core::mem::transmute(tramp);
        orig(device, state, src, flags, value);
    }
}

unsafe fn install_kbm_hook(base: usize, image_size: usize) -> Result<(), String> {
    match KBM_PATCH_STATE.load(Ordering::Acquire) {
        1 => return Ok(()),
        2 => return Err("already skipped".into()),
        _ => {}
    }
    let addr = base + GAME_KBM_SET_SOURCE;
    let mut actual = [0u8; 8];
    core::ptr::copy_nonoverlapping(addr as *const u8, actual.as_mut_ptr(), 8);
    if actual[..KBM_REPLACE_LEN] != KBM_VERIFY {
        KBM_PATCH_STATE.store(2, Ordering::Release);
        return Err(format!(
            "KBM_SET_SOURCE prologue mismatch at {addr:#x} (found {:02x?})",
            &actual[..KBM_REPLACE_LEN]
        ));
    }
    let Some(page) = alloc_near_page(base, image_size as usize) else {
        KBM_PATCH_STATE.store(2, Ordering::Release);
        return Err("no near page for KBM_SET_SOURCE relay".into());
    };

    // [0x00] relay: jmp qword ptr [rip+0]; dq hooked_kbm_set_source
    let mut relay = [0u8; 14];
    relay[0..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    relay[6..14].copy_from_slice(&(hooked_kbm_set_source as *const () as u64).to_le_bytes());
    core::ptr::copy_nonoverlapping(relay.as_ptr(), page, relay.len());

    // [0x20] trampoline: original 7 bytes; jmp qword ptr [rip+0]; dq addr+7
    let tramp = page.add(0x20);
    let mut tb = [0u8; 21];
    tb[..KBM_REPLACE_LEN].copy_from_slice(&actual[..KBM_REPLACE_LEN]);
    tb[7..13].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    tb[13..21].copy_from_slice(&((addr + KBM_REPLACE_LEN) as u64).to_le_bytes());
    core::ptr::copy_nonoverlapping(tb.as_ptr(), tramp, tb.len());

    let mut old_prot = 0u32;
    if VirtualProtect(page as *mut c_void, 0x1000, PAGE_EXECUTE_READ, &mut old_prot) == 0 {
        KBM_PATCH_STATE.store(2, Ordering::Release);
        return Err("VirtualProtect(RX) failed for KBM relay".into());
    }
    FlushInstructionCache(GetCurrentProcess(), page as *const c_void, 0x40);

    let diff = (page as i64) - ((addr + 5) as i64);
    let Ok(rel) = i32::try_from(diff) else {
        KBM_PATCH_STATE.store(2, Ordering::Release);
        return Err("KBM relay out of rel32 reach".into());
    };
    let mut patched = actual;
    patched[0] = 0xE9;
    patched[1..5].copy_from_slice(&rel.to_le_bytes());
    patched[5] = 0x90;
    patched[6] = 0x90;
    let mut ignored = 0u32;
    if VirtualProtect(addr as *mut c_void, 8, PAGE_EXECUTE_READWRITE, &mut ignored) == 0 {
        KBM_PATCH_STATE.store(2, Ordering::Release);
        return Err("VirtualProtect(RWX) failed for KBM_SET_SOURCE".into());
    }
    core::ptr::write_unaligned(addr as *mut u64, u64::from_le_bytes(patched));
    let mut restored_prot = 0u32;
    let _ = VirtualProtect(addr as *mut c_void, 8, ignored, &mut restored_prot);
    FlushInstructionCache(GetCurrentProcess(), addr as *const c_void, 8);

    KBM_ORIG_QWORD.store(u64::from_le_bytes(actual), Ordering::Release);
    KBM_PATCH_ADDR.store(addr, Ordering::Release);
    KBM_ORIG_TRAMP.store(tramp as usize, Ordering::Release);
    KBM_PATCH_STATE.store(1, Ordering::Release);
    Ok(())
}

unsafe fn restore_kbm_hook() {
    if KBM_PATCH_STATE.load(Ordering::Acquire) != 1 {
        return;
    }
    let addr = KBM_PATCH_ADDR.load(Ordering::Acquire);
    let orig = KBM_ORIG_QWORD.load(Ordering::Acquire);
    if addr != 0 && orig != 0 {
        let mut old = 0u32;
        if VirtualProtect(addr as *mut c_void, 8, PAGE_EXECUTE_READWRITE, &mut old) != 0 {
            core::ptr::write_unaligned(addr as *mut u64, orig);
            let mut ignored = 0u32;
            let _ = VirtualProtect(addr as *mut c_void, 8, old, &mut ignored);
            FlushInstructionCache(GetCurrentProcess(), addr as *const c_void, 8);
        }
    }
    KBM_PATCH_STATE.store(0, Ordering::Release);
}

// --- VODKA GameInput HLE reading filter ---

struct ReadingVtblSlot {
    vt: AtomicUsize,
    orig_key: AtomicUsize,
    orig_pad: AtomicUsize,
}

impl ReadingVtblSlot {
    const fn new() -> Self {
        Self {
            vt: AtomicUsize::new(0),
            orig_key: AtomicUsize::new(0),
            orig_pad: AtomicUsize::new(0),
        }
    }
}

static READING_VTBL_SLOTS: [ReadingVtblSlot; 4] = [const { ReadingVtblSlot::new() }; 4];
static HLE_HOOK_LOCK: Mutex<()> = Mutex::new(());
static HLE_PATCH_STATE: AtomicU8 = AtomicU8::new(0); // 0 = untried, 1 = installed, 2 = failed
static HLE_READING_OK: AtomicBool = AtomicBool::new(false);
static HLE_OBJ: AtomicUsize = AtomicUsize::new(0);
static HLE_OBJ_VTBL: AtomicUsize = AtomicUsize::new(0);

static ORIG_HLE_CURRENT: AtomicUsize = AtomicUsize::new(0);
static ORIG_HLE_NEXT: AtomicUsize = AtomicUsize::new(0);
static ORIG_HLE_PREV: AtomicUsize = AtomicUsize::new(0);
static ORIG_HLE_TEMPORAL: AtomicUsize = AtomicUsize::new(0);

unsafe fn swap_ptr_slot(addr: usize, new_fn: usize) -> Option<usize> {
    let mut old_prot = 0u32;
    if VirtualProtect(
        addr as *mut c_void,
        core::mem::size_of::<usize>(),
        PAGE_READWRITE,
        &mut old_prot,
    ) == 0
    {
        return None;
    }
    let prev = (*(addr as *const AtomicUsize)).swap(new_fn, Ordering::AcqRel);
    let mut ignored = 0u32;
    let _ = VirtualProtect(
        addr as *mut c_void,
        core::mem::size_of::<usize>(),
        old_prot,
        &mut ignored,
    );
    Some(prev)
}

fn find_reading_slot(vt: usize) -> Option<usize> {
    for (i, slot) in READING_VTBL_SLOTS.iter().enumerate() {
        if slot.vt.load(Ordering::Acquire) == vt {
            return Some(i);
        }
    }
    None
}

unsafe fn ensure_reading_vtable_hooked(reading: usize) {
    if reading < 0x10000 {
        return;
    }
    let vt = unsafe { *(reading as *const usize) };
    if vt < 0x10000 || find_reading_slot(vt).is_some() {
        return;
    }
    let _guard = HLE_HOOK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if find_reading_slot(vt).is_some() {
        return;
    }
    let key_addr = vt + 0x78;
    let pad_addr = vt + 0xb0;
    let orig_key = unsafe { *(key_addr as *const usize) };
    let orig_pad = unsafe { *(pad_addr as *const usize) };
    if orig_key == hooked_hle_key_state as *const () as usize
        || orig_pad == hooked_hle_gamepad_state as *const () as usize
    {
        return;
    }
    let Some(empty) = (0..READING_VTBL_SLOTS.len())
        .find(|&i| READING_VTBL_SLOTS[i].vt.load(Ordering::Acquire) == 0)
    else {
        return;
    };
    let slot = &READING_VTBL_SLOTS[empty];
    // Publish the record first (hooks cannot be called before the swaps below).
    slot.vt.store(vt, Ordering::Release);
    slot.orig_key.store(orig_key, Ordering::Release);
    slot.orig_pad.store(orig_pad, Ordering::Release);
    let key_ok = unsafe {
        swap_ptr_slot(key_addr, hooked_hle_key_state as *const () as usize)
            .is_some_and(|prev| prev == orig_key)
    };
    let pad_ok = key_ok
        && unsafe {
            swap_ptr_slot(pad_addr, hooked_hle_gamepad_state as *const () as usize)
                .is_some_and(|prev| prev == orig_pad)
        };
    if !key_ok || !pad_ok {
        if key_ok {
            let _ = unsafe { swap_ptr_slot(key_addr, orig_key) };
        }
        slot.vt.store(0, Ordering::Release);
        return;
    }
    HLE_READING_OK.store(true, Ordering::Release);
    static READING_PATCH_LOGGED: AtomicBool = AtomicBool::new(false);
    if !READING_PATCH_LOGGED.swap(true, Ordering::AcqRel) {
        log("input: HLE GameInput reading vtable hooked (key_state + gamepad_state filters active)");
    }
}

unsafe extern "system" fn hooked_hle_current(
    this: usize,
    kind: u32,
    device: usize,
    out: *mut usize,
) -> i32 {
    let p = ORIG_HLE_CURRENT.load(Ordering::Acquire);
    if p == 0 {
        return -2147467259i32;
    }
    let orig: unsafe extern "system" fn(usize, u32, usize, *mut usize) -> i32 =
        core::mem::transmute(p);
    let hr = orig(this, kind, device, out);
    if hr >= 0 && !out.is_null() {
        let r = *out;
        if r != 0 {
            ensure_reading_vtable_hooked(r);
        }
    }
    hr
}

unsafe extern "system" fn hooked_hle_next(
    this: usize,
    reference: usize,
    kind: u32,
    device: usize,
    out: *mut usize,
) -> i32 {
    let p = ORIG_HLE_NEXT.load(Ordering::Acquire);
    if p == 0 {
        return -2147467259i32;
    }
    let orig: unsafe extern "system" fn(usize, usize, u32, usize, *mut usize) -> i32 =
        core::mem::transmute(p);
    let hr = orig(this, reference, kind, device, out);
    if hr >= 0 && !out.is_null() {
        let r = *out;
        if r != 0 {
            ensure_reading_vtable_hooked(r);
        }
    }
    hr
}

unsafe extern "system" fn hooked_hle_prev(
    this: usize,
    reference: usize,
    kind: u32,
    device: usize,
    out: *mut usize,
) -> i32 {
    let p = ORIG_HLE_PREV.load(Ordering::Acquire);
    if p == 0 {
        return -2147467259i32;
    }
    let orig: unsafe extern "system" fn(usize, usize, u32, usize, *mut usize) -> i32 =
        core::mem::transmute(p);
    let hr = orig(this, reference, kind, device, out);
    if hr >= 0 && !out.is_null() {
        let r = *out;
        if r != 0 {
            ensure_reading_vtable_hooked(r);
        }
    }
    hr
}

unsafe extern "system" fn hooked_hle_temporal(
    this: usize,
    timestamp: u64,
    device: usize,
    out: *mut usize,
) -> i32 {
    let p = ORIG_HLE_TEMPORAL.load(Ordering::Acquire);
    if p == 0 {
        return -2147467259i32;
    }
    let orig: unsafe extern "system" fn(usize, u64, usize, *mut usize) -> i32 =
        core::mem::transmute(p);
    let hr = orig(this, timestamp, device, out);
    if hr >= 0 && !out.is_null() {
        let r = *out;
        if r != 0 {
            ensure_reading_vtable_hooked(r);
        }
    }
    hr
}

unsafe extern "system" fn hooked_hle_key_state(
    this: usize,
    count: u32,
    out: *mut GameKeyState,
) -> u32 {
    let vt = unsafe { *(this as *const usize) };
    let Some(idx) = find_reading_slot(vt) else {
        return 0;
    };
    let p = READING_VTBL_SLOTS[idx].orig_key.load(Ordering::Acquire);
    if p == 0 {
        return 0;
    }
    let orig: unsafe extern "system" fn(usize, u32, *mut GameKeyState) -> u32 =
        core::mem::transmute(p);
    let n = orig(this, count, out);
    // Darner and Tequila Native ask for exactly the keys that are down: none means that all were released.
    let only_down = crate::runtime().replaces_controls();
    if (n > 0 || only_down) && !out.is_null() {
        let len = (n as usize).min(count as usize).min(1024);
        let keys = unsafe { std::slice::from_raw_parts_mut(out, len) };
        let holding = is_holding();
        let mut sticky = KEY_STICKY.lock().unwrap_or_else(|e| e.into_inner());
        // Tequila Native does not ask at all while no key is down, so a key could stay masked after
        // its release. The IAT hooks already hide keys held at close there.
        if crate::runtime() == crate::Runtime::TequilaNative {
            *sticky = [0; 4];
        }
        filter_keys_for_game(keys, holding, &mut sticky);
        if only_down {
            return compact_keys(keys) as u32;
        }
    }
    n
}

unsafe extern "system" fn hooked_hle_gamepad_state(this: usize, out: *mut GameInputPadState) -> bool {
    let vt = unsafe { *(this as *const usize) };
    let Some(idx) = find_reading_slot(vt) else {
        return false;
    };
    let p = READING_VTBL_SLOTS[idx].orig_pad.load(Ordering::Acquire);
    if p == 0 {
        return false;
    }
    let orig: unsafe extern "system" fn(usize, *mut GameInputPadState) -> bool =
        core::mem::transmute(p);
    let res = orig(this, out);
    if res && !out.is_null() {
        let holding = is_holding();
        let mut sticky = PAD_STICKY.lock().unwrap_or_else(|e| e.into_inner());
        filter_hle_pad_for_game(&mut *out, holding, &mut sticky);
    }
    res
}

/// The controller library's object, or 0 while there is none.
unsafe fn hle_object(base: usize) -> usize {
    if !crate::runtime().replaces_controls() {
        return unsafe { *((base + GAME_HLE_INPUT_GLOBAL) as *const usize) };
    }
    let create = unsafe { ((base + GAME_INPUT_CREATE_SLOT) as *const usize).read_volatile() };
    // Until the game's imports are bound the slot holds a number and no address.
    if create <= u32::MAX as usize || create >> 47 != 0 {
        return 0;
    }
    let create: unsafe extern "system" fn(*mut usize) -> i32 =
        unsafe { core::mem::transmute(create) };
    let mut obj = 0usize;
    if unsafe { create(&mut obj) } < 0 { 0 } else { obj }
}

unsafe fn install_hle_hooks(base: usize) -> bool {
    match HLE_PATCH_STATE.load(Ordering::Acquire) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    let obj = unsafe { hle_object(base) };
    if obj < 0x10000 {
        return false;
    }
    let vt = unsafe { *(obj as *const usize) };
    if vt < 0x10000 {
        return false;
    }
    let slots: [(usize, usize, &AtomicUsize); 4] = [
        (0x20, hooked_hle_current as *const () as usize, &ORIG_HLE_CURRENT),
        (0x28, hooked_hle_next as *const () as usize, &ORIG_HLE_NEXT),
        (0x30, hooked_hle_prev as *const () as usize, &ORIG_HLE_PREV),
        (0x38, hooked_hle_temporal as *const () as usize, &ORIG_HLE_TEMPORAL),
    ];
    for &(offset, hook, orig) in &slots {
        if orig.load(Ordering::Acquire) == 0 {
            let addr = vt + offset;
            match unsafe { swap_ptr_slot(addr, hook) } {
                Some(prev) if prev != hook => {
                    orig.store(prev, Ordering::Release);
                }
                Some(_) => {}
                None => {
                    HLE_PATCH_STATE.store(2, Ordering::Release);
                    return false;
                }
            }
        }
    }
    HLE_OBJ.store(obj, Ordering::Release);
    HLE_OBJ_VTBL.store(vt, Ordering::Release);
    HLE_PATCH_STATE.store(1, Ordering::Release);
    true
}

unsafe fn prime_hle_reading() {
    let p = ORIG_HLE_CURRENT.load(Ordering::Acquire);
    let obj = HLE_OBJ.load(Ordering::Acquire);
    if p == 0 || obj == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, u32, usize, *mut usize) -> i32 =
        core::mem::transmute(p);
    for kind in [0x40000u32, 0x10u32] {
        let mut out = 0usize;
        let hr = orig(obj, kind, 0, &mut out);
        if hr >= 0 && out != 0 {
            ensure_reading_vtable_hooked(out);
            let vt = *(out as *const usize);
            if vt >= 0x10000 {
                let release_ptr = *((vt as *const usize).add(2));
                if release_ptr >= 0x10000 {
                    let release: unsafe extern "system" fn(usize) -> u32 =
                        core::mem::transmute(release_ptr);
                    release(out);
                }
            }
        }
    }
}

// --- Game window WndProc filter ---

static GAME_HWND: AtomicUsize = AtomicUsize::new(0);
static ORIG_WNDPROC: AtomicUsize = AtomicUsize::new(0);
static WINDOW_SUBCLASSED: AtomicBool = AtomicBool::new(false);

const GWL_WNDPROC: i32 = -4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PointerMsg {
    /// Not a mouse message handled while the menu holds input.
    None,
    Move(i32, i32),
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
    Wheel(i32),
    /// Swallow the message without updating camera state.
    Swallow,
    /// Forward the message to the original game WndProc.
    Forward,
}

/// Classify a window message captured by the game-window subclass while the
/// menu holds input. Pure so the routing can be unit tested without a window.
fn pointer_msg(msg: u32, wparam: usize, lparam: isize) -> PointerMsg {
    match msg {
        // Mouse movement: client coordinates for the 3D workbench camera.
        0x0200 => {
            let x = (lparam as u32 & 0xffff) as u16 as i16 as i32;
            let y = ((lparam >> 16) as u32 & 0xffff) as u16 as i16 as i32;
            PointerMsg::Move(x, y)
        }
        0x0201 => PointerMsg::LeftDown,
        0x0204 => PointerMsg::RightDown,
        0x020A => {
            let delta = ((wparam >> 16) as u16) as i16 as i32;
            PointerMsg::Wheel(delta)
        }
        // Button down/double-click and horizontal wheel: swallow so VODKA's
        // message latches and pending fire/aim actions never see them.
        0x0203 | 0x0206 | 0x0207 | 0x0209 | 0x020B | 0x020D | 0x020E => PointerMsg::Swallow,
        // Button-ups update the camera state and are still forwarded so
        // VODKA's mouse-button latch and pending actions clear.
        0x0202 => PointerMsg::LeftUp,
        0x0205 => PointerMsg::RightUp,
        0x0208 | 0x020C => PointerMsg::Forward,
        _ => PointerMsg::None,
    }
}

unsafe extern "system" fn input_wnd_proc(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    let orig = ORIG_WNDPROC.load(Ordering::Acquire);
    if orig == 0 {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if is_holding() {
        // Keyboard messages: the game reads GameInput/GetAsyncKeyState, and
        // VODKA's window handler must not process its PC hotkeys either.
        // The freecam leaves them, so that Alt+F4 and those hotkeys keep working.
        if menu_holding() && matches!(msg, 0x0100..=0x0107 | 0x0109 | 0x0312) {
            return 0;
        }
        // Raw mouse input: drop the packet's processing; DefWindowProc
        // still runs the raw-input cleanup.
        if msg == 0x00FF {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        match pointer_msg(msg, wparam, lparam) {
            PointerMsg::Move(x, y) => {
                POINTER_X.store(x, Ordering::Relaxed);
                POINTER_Y.store(y, Ordering::Relaxed);
                POINTER_MOVED.store(true, Ordering::Release);
                return 0;
            }
            PointerMsg::LeftDown => {
                POINTER_LEFT.store(true, Ordering::Release);
                return 0;
            }
            PointerMsg::RightDown => {
                POINTER_RIGHT.store(true, Ordering::Release);
                return 0;
            }
            PointerMsg::Wheel(delta) => {
                POINTER_WHEEL.fetch_add(delta, Ordering::AcqRel);
                return 0;
            }
            PointerMsg::Swallow => return 0,
            PointerMsg::LeftUp => {
                POINTER_LEFT.store(false, Ordering::Release);
                return CallWindowProcW(orig as isize, hwnd, msg, wparam, lparam);
            }
            PointerMsg::RightUp => {
                POINTER_RIGHT.store(false, Ordering::Release);
                return CallWindowProcW(orig as isize, hwnd, msg, wparam, lparam);
            }
            PointerMsg::Forward => {
                return CallWindowProcW(orig as isize, hwnd, msg, wparam, lparam);
            }
            PointerMsg::None => {}
        }
    }
    CallWindowProcW(orig as isize, hwnd, msg, wparam, lparam)
}

unsafe fn post_stuck_button_ups(hwnd: isize) {
    // VODKA latches mouse buttons from WM_*BUTTONDOWN messages. If a button is
    // physically down at menu open, inject the matching up so the latch (and
    // native_actions' vehicle-aim source) is cleared; the real button stays
    // masked by the GetAsyncKeyState sticky filter until it is released.
    let raws = [
        (1i32, 0x0202u32, 0usize),
        (2, 0x0205, 0),
        (4, 0x0208, 0),
        (5, 0x020C, 1usize << 16),
        (6, 0x020C, 2usize << 16),
    ];
    for (vk, msg, wparam) in raws {
        if unsafe { GetAsyncKeyState(vk) } < 0 {
            let _ = unsafe { PostMessageW(hwnd, msg, wparam, 0) };
        }
    }
}

unsafe fn install_window_subclass() -> bool {
    if WINDOW_SUBCLASSED.load(Ordering::Acquire) {
        return true;
    }
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return false;
    }
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid != unsafe { GetCurrentProcessId() } {
        return false;
    }
    GAME_HWND.store(hwnd as usize, Ordering::Release);
    let old =
        unsafe { SetWindowLongPtrW(hwnd as isize, GWL_WNDPROC, input_wnd_proc as *const () as isize) };
    if old == 0 {
        GAME_HWND.store(0, Ordering::Release);
        return false;
    }
    ORIG_WNDPROC.store(old as usize, Ordering::Release);
    WINDOW_SUBCLASSED.store(true, Ordering::Release);
    unsafe { post_stuck_button_ups(hwnd as isize) };
    true
}

unsafe fn restore_window_subclass() {
    if !WINDOW_SUBCLASSED.swap(false, Ordering::AcqRel) {
        return;
    }
    let hwnd = GAME_HWND.swap(0, Ordering::AcqRel);
    let orig = ORIG_WNDPROC.load(Ordering::Acquire);
    if hwnd != 0 && orig != 0 {
        let _ = unsafe { SetWindowLongPtrW(hwnd as isize, GWL_WNDPROC, orig as isize) };
    }
}

/// Restores all hooked IAT slots (safe on DLL unload).
pub unsafe fn uninstall() {
    BLOCK_ASKED_AT.store(0, Ordering::Release);
    SESSION_ACTIVE.store(false, Ordering::Release);
    restore_window_subclass();
    restore_kbm_hook();
    restore_hle_hooks();
    if !INSTALLED.swap(false, Ordering::AcqRel) {
        return;
    }
    restore_slots(&XINPUT_SLOTS, &ORIG_XINPUT);
    restore_slots(&ASYNC_SLOTS, &ORIG_ASYNC_KEY);
    restore_slots(&KEY_STATE_SLOTS, &ORIG_KEY_STATE);
    restore_slots(&RAW_INPUT_SLOTS, &ORIG_RAW_INPUT);
}

unsafe fn restore_hle_hooks() {
    let obj_vt = HLE_OBJ_VTBL.swap(0, Ordering::AcqRel);
    if obj_vt != 0 {
        let pairs: [(usize, &AtomicUsize); 4] = [
            (0x20, &ORIG_HLE_CURRENT),
            (0x28, &ORIG_HLE_NEXT),
            (0x30, &ORIG_HLE_PREV),
            (0x38, &ORIG_HLE_TEMPORAL),
        ];
        for (offset, orig) in pairs {
            let prev = orig.swap(0, Ordering::AcqRel);
            if prev != 0 {
                let _ = unsafe { swap_ptr_slot(obj_vt + offset, prev) };
            }
        }
    }
    for slot in READING_VTBL_SLOTS.iter() {
        let vt = slot.vt.swap(0, Ordering::AcqRel);
        if vt != 0 {
            let orig_key = slot.orig_key.swap(0, Ordering::AcqRel);
            let orig_pad = slot.orig_pad.swap(0, Ordering::AcqRel);
            if orig_key != 0 {
                let _ = unsafe { swap_ptr_slot(vt + 0x78, orig_key) };
            }
            if orig_pad != 0 {
                let _ = unsafe { swap_ptr_slot(vt + 0xb0, orig_pad) };
            }
        }
    }
    HLE_PATCH_STATE.store(0, Ordering::Release);
    HLE_READING_OK.store(false, Ordering::Release);
    HLE_OBJ.store(0, Ordering::Release);
}

fn sticky_key_count() -> u32 {
    let host: u32 = STICKY_KEYS
        .iter()
        .map(|w| w.load(Ordering::Relaxed).count_ones())
        .sum();
    let hle: u32 = KEY_STICKY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|w| w.count_ones())
        .sum();
    host.max(hle)
}

unsafe fn begin_open() {
    reset_pointer();
    let mut hle_ok = false;
    let mut kbm_ok = false;
    let mut kbm_err = String::new();
    if let Some(base) = game_base() {
        hle_ok = unsafe { install_hle_hooks(base) };
        if hle_ok {
            unsafe { prime_hle_reading() };
        }
        let size = find_game_module().map_or(0, |(_, s)| s);
        match unsafe { install_kbm_hook(base, size as usize) } {
            Ok(()) => kbm_ok = true,
            Err(e) => kbm_err = e,
        }
    }
    let window_ok = unsafe { install_window_subclass() };
    let hle_reading = HLE_READING_OK.load(Ordering::Acquire);
    log(format!(
        "input: open block=1 blocked=[keyboard:GameInputReading+GetAsyncKeyState+WndProc mouse_look:WndProcWM_INPUT+GetRawInputData mouse_buttons:GameInputReading+GetAsyncKeyState+WndProc wheel:GameInputReading+WndProc+KBM pad_buttons_and_dpad:GameInputReading+XInput (left_stick+triggers+right_stick passthrough outside weapon preview) native_actions:KBM] status=[iat:XInput={},AsyncKey={},KeyState={},RawInput={} hle_obj={} hle_reading={} wndproc={} kbm_source={}] sticky=active",
        IAT_XINPUT_COUNT.load(Ordering::Acquire),
        IAT_ASYNC_COUNT.load(Ordering::Acquire),
        IAT_KEY_STATE_COUNT.load(Ordering::Acquire),
        IAT_RAW_COUNT.load(Ordering::Acquire),
        if hle_ok { "ok" } else { "unavailable" },
        if hle_reading { "ok" } else { "wait" },
        if window_ok { "ok" } else { "failed" },
        if kbm_ok { "ok" } else if kbm_err.is_empty() { "unavailable" } else { "skipped" },
    ));
    if !kbm_err.is_empty() {
        log(format!("input: KBM source hook skipped ({kbm_err})"));
    }
}

fn end_open() {
    reset_pointer();
    unsafe { restore_window_subclass() };
    let pad = *PAD_STICKY.lock().unwrap_or_else(|e| e.into_inner());
    let x_buttons: u32 = STICKY_PAD
        .iter()
        .map(|b| u32::from(b.load(Ordering::Relaxed)))
        .fold(0, |a, b| a | b);
    let x_axes: u8 = STICKY_PAD_AXES
        .iter()
        .fold(0, |a, b| a | b.load(Ordering::Relaxed));
    log(format!(
        "input: close block=0 sticky_keys={} sticky_hle_pad_buttons=0x{:x} sticky_hle_pad_axes=0x{:02x} sticky_xinput_pad_buttons=0x{:x} sticky_xinput_pad_axes=0x{:02x} result=released",
        sticky_key_count(),
        pad.buttons,
        pad.axes,
        x_buttons,
        x_axes,
    ));
}

unsafe fn retry_lazy_hooks() {
    let need_hooks = HLE_PATCH_STATE.load(Ordering::Acquire) == 0
        || KBM_PATCH_STATE.load(Ordering::Acquire) == 0;
    let need_window = !WINDOW_SUBCLASSED.load(Ordering::Acquire);
    if !need_hooks && !need_window {
        return;
    }
    let mut attached = false;
    if need_hooks && let Some(base) = game_base() {
        if HLE_PATCH_STATE.load(Ordering::Acquire) == 0 && unsafe { install_hle_hooks(base) } {
            unsafe { prime_hle_reading() };
            attached = true;
        }
        if KBM_PATCH_STATE.load(Ordering::Acquire) == 0 {
            let size = find_game_module().map_or(0, |(_, s)| s);
            if unsafe { install_kbm_hook(base, size as usize) }.is_ok() {
                attached = true;
            }
        }
    }
    // The game window is usually already foreground when the menu opens, but
    // controller toggles or an alt-tab at open time can defer it. Retrying here
    // guarantees mouse orbit/pan/wheel still reaches the workbench and that
    // button/wheel messages stay swallowed instead of latching gameplay fire.
    if !WINDOW_SUBCLASSED.load(Ordering::Acquire) && unsafe { install_window_subclass() } {
        attached = true;
    }
    if attached {
        log(format!(
            "input: late hook attach hle_obj={} hle_reading={} kbm_source={} wndproc={}",
            if HLE_PATCH_STATE.load(Ordering::Acquire) == 1 { "ok" } else { "unavailable" },
            if HLE_READING_OK.load(Ordering::Acquire) { "ok" } else { "wait" },
            if KBM_PATCH_STATE.load(Ordering::Acquire) == 1 { "ok" } else { "unavailable" },
            if WINDOW_SUBCLASSED.load(Ordering::Acquire) { "ok" } else { "retry" },
        ));
    }
}

/// Heartbeat called each frame while the menu is open to keep game input blocked.
pub fn keep_blocking() {
    let now = unsafe { GetTickCount64() };
    let was_active = SESSION_ACTIVE.swap(true, Ordering::AcqRel);
    BLOCK_ASKED_AT.store(now, Ordering::Release);
    if !was_active {
        unsafe { begin_open() };
    }
    unsafe { retry_lazy_hooks() };
}

/// Immediately releases game input blocking when the menu closes (sticky held buttons/keys/axes stay masked until released).
pub fn stop_blocking() {
    let was_active = SESSION_ACTIVE.swap(false, Ordering::AcqRel);
    BLOCK_ASKED_AT.store(0, Ordering::Release);
    if was_active {
        end_open();
    }
}

/// Called by the freecam's loop: keeps the window's mouse messages away from the game while the
/// freecam flies with the menu closed.
pub(crate) fn follow_freecam() {
    static HELD: AtomicBool = AtomicBool::new(false);
    let want = crate::freecam::holds_player();
    if HELD.swap(want, Ordering::AcqRel) != want {
        log(format!("input: freecam holds the player={want}"));
    }
    if SESSION_ACTIVE.load(Ordering::Acquire) {
        return;
    }
    if want {
        unsafe { retry_lazy_hooks() };
    } else {
        unsafe { restore_window_subclass() };
    }
}

/// Returns the saved original `XInputGetState` pointer if hooked, so our own controller poller bypasses the block.
pub fn original_xinput() -> Option<XInputGetStateFn> {
    let p = ORIG_XINPUT.load(Ordering::Acquire);
    if p != 0 {
        Some(unsafe { core::mem::transmute(p) })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_block_covers_keyboard_mouse_and_escape_keys() {
        for vk in [1, 2, 3, 4, 5, 6, 8, 13, 32, 37, 38, 39, 40, 65, 87, 112, 113, 123, 160, 165, 254] {
            assert!(should_block_vk(vk), "vk {vk} should be blocked");
        }
        assert!(!should_block_vk(0));
        assert!(!should_block_vk(255));
        assert!(!should_block_vk(-1));
    }

    #[test]
    fn only_key_releases_pass_the_raw_input_lock() {
        let mut raw = windows::Win32::UI::Input::RAWINPUT::default();
        raw.header.dwType = 1;
        assert!(!is_release(&raw));
        raw.data.keyboard.Flags = 1 | 2;
        assert!(is_release(&raw));
        raw.header.dwType = 0;
        assert!(!is_release(&raw));
    }

    #[test]
    fn key_state_filter_blocks_all_and_keeps_held_key_sticky() {
        let mut sticky = [0u64; 4];
        let down = |vk: u8| GameKeyState {
            scan_code: u32::from(vk),
            virtual_key: vk,
            ..Default::default()
        };
        // While holding: all entries zeroed, sticky remembers Enter + W.
        let mut keys = [down(0x0D), down(b'W')];
        filter_keys_for_game(&mut keys, true, &mut sticky);
        assert!(keys.iter().all(|k| *k == GameKeyState::default()));
        let bit_of = |vk: usize| (1u64 << (vk % 64), vk / 64);
        let (enter_bit, enter_word) = bit_of(0x0D);
        let (w_bit, w_word) = bit_of(b'W' as usize);
        assert_ne!(sticky[enter_word] & enter_bit, 0);
        assert_ne!(sticky[w_word] & w_bit, 0);

        // W is released while the menu is still open: sticky forgets it.
        let mut still_open = [down(0x0D)];
        filter_keys_for_game(&mut still_open, true, &mut sticky);
        assert_eq!(still_open[0], GameKeyState::default());
        assert_ne!(sticky[enter_word] & enter_bit, 0);
        assert_eq!(sticky[w_word] & w_bit, 0);

        // Close: Enter still held -> masked; W pressed freshly after close -> passes.
        let mut after = [down(0x0D), down(b'W')];
        filter_keys_for_game(&mut after, false, &mut sticky);
        assert_eq!(after[0], GameKeyState::default());
        assert_eq!(after[1], down(b'W'));
        assert_ne!(sticky[enter_word] & enter_bit, 0);
        assert_eq!(sticky[w_word] & w_bit, 0);

        // Release Enter: cleared and not suppressed; next press passes.
        let mut released: [GameKeyState; 0] = [];
        filter_keys_for_game(&mut released, false, &mut sticky);
        assert_eq!(sticky, [0; 4]);
        let mut fresh = [down(0x0D)];
        filter_keys_for_game(&mut fresh, false, &mut sticky);
        assert_eq!(fresh[0], down(0x0D));

        // Under Darner blocked entries must not be left as keys: only the others count.
        let mut mixed = [GameKeyState::default(), down(b'W'), GameKeyState::default(), down(b'D')];
        assert_eq!(compact_keys(&mut mixed), 2);
        assert_eq!(mixed[..2], [down(b'W'), down(b'D')]);
        assert_eq!(compact_keys(&mut [GameKeyState::default(); 3]), 0);
    }

    #[test]
    fn hle_pad_filter_blocks_hold_and_sticky_release() {
        let mut sticky = PadSticky::new();
        let full = GameInputPadState {
            buttons: 0x1 | 0x1000,
            left_trigger: 0.9,
            right_trigger: 0.0,
            left_x: 0.8,
            left_y: -0.7,
            right_x: 0.0,
            right_y: 0.0,
        };
        let mut pad = full;
        filter_hle_pad_for_game(&mut pad, true, &mut sticky);
        // Trigger and both sticks pass through to the game; buttons stay blocked.
        assert_eq!(pad.buttons, 0);
        assert_eq!(pad.left_trigger, 0.9);
        assert_eq!(pad.right_trigger, 0.0);
        assert_eq!(pad.left_x, 0.8);
        assert_eq!(pad.left_y, -0.7);
        assert_eq!(sticky.buttons, 0x1 | 0x1000);
        assert_eq!(sticky.axes, 0);

        // Close while A and left stick are still held: only A stays masked;
        // the left stick keeps passing through and nothing is left sticky.
        let mut after = GameInputPadState {
            buttons: 0x1,
            left_trigger: 0.9,
            left_x: 0.8,
            left_y: -0.7,
            right_x: 0.5,
            ..Default::default()
        };
        filter_hle_pad_for_game(&mut after, false, &mut sticky);
        assert_eq!(after.buttons, 0);
        assert_eq!(after.left_trigger, 0.9);
        assert_eq!(after.left_x, 0.8);
        assert_eq!(after.left_y, -0.7);
        assert_eq!(after.right_x, 0.5);
        assert_ne!(sticky.buttons & 1, 0);
        assert_eq!(sticky.axes, 0);

        // Release everything -> sticky clears; fresh press passes.
        let mut neutral = GameInputPadState::default();
        filter_hle_pad_for_game(&mut neutral, false, &mut sticky);
        assert_eq!(sticky, PadSticky::new());
        let mut fresh = GameInputPadState {
            buttons: 0x1,
            left_trigger: 0.9,
            ..Default::default()
        };
        filter_hle_pad_for_game(&mut fresh, false, &mut sticky);
        assert_eq!(fresh.buttons, 0x1);
        assert_eq!(fresh.left_trigger, 0.9);
    }

    #[test]
    fn xinput_filter_blocks_all_and_clears_axes_after_release() {
        let mut buttons = 0u16;
        let mut axes = 0u8;
        let mut pad = XInputGamepad {
            buttons: 0x1000 | 0x2000,
            left_trigger: 200,
            right_trigger: 0,
            thumb_lx: 22000,
            thumb_ly: 0,
            thumb_rx: 0,
            thumb_ry: 0,
        };
        filter_xinput_for_game(&mut pad, true, &mut buttons, &mut axes);
        assert_eq!(pad.buttons, 0);
        assert_eq!(pad.left_trigger, 200);
        assert_eq!(pad.thumb_lx, 22000);
        assert_eq!(buttons, 0x1000 | 0x2000);
        assert_eq!(axes, 0);

        // Close while A and LX still held: A is masked until neutral; the
        // left stick passes straight through and was never sticky.
        let mut after = XInputGamepad {
            buttons: 0x1000,
            left_trigger: 200,
            thumb_lx: 22000,
            ..Default::default()
        };
        filter_xinput_for_game(&mut after, false, &mut buttons, &mut axes);
        assert_eq!(after.buttons, 0);
        assert_eq!(after.left_trigger, 200);
        assert_eq!(after.thumb_lx, 22000);
        assert_eq!(axes, 0);

        let mut neutral = XInputGamepad::default();
        filter_xinput_for_game(&mut neutral, false, &mut buttons, &mut axes);
        assert_eq!(buttons, 0);
        assert_eq!(axes, 0);
        let mut fresh = XInputGamepad {
            buttons: 0x1000,
            ..Default::default()
        };
        filter_xinput_for_game(&mut fresh, false, &mut buttons, &mut axes);
        assert_eq!(fresh.buttons, 0x1000);
    }

    #[test]
    fn studio_captures_both_input_paths_until_axes_return_to_neutral() {
        let raw = XInputGamepad {
            buttons: 64, thumb_lx: 21000, thumb_ry: -25000, right_trigger: 200, ..Default::default()
        };
        let mut x = raw;
        let (mut buttons, mut axes) = (0, 0);
        filter_xinput_axes(&mut x, true, true, &mut buttons, &mut axes);
        assert_eq!(x, XInputGamepad::default());
        let hraw = GameInputPadState {
            buttons: 64, left_x: 0.7, right_y: -0.8, right_trigger: 0.9, ..Default::default()
        };
        let mut h = hraw;
        let mut sticky = PadSticky::new();
        filter_hle_axes(&mut h, true, true, &mut sticky);
        assert_eq!(h, GameInputPadState::default());
        for holding in [true, false] {
            x = raw;
            h = hraw;
            filter_xinput_axes(&mut x, holding, false, &mut buttons, &mut axes);
            filter_hle_axes(&mut h, holding, false, &mut sticky);
            assert_eq!(x, XInputGamepad::default());
            assert_eq!(h, GameInputPadState::default());
        }
        filter_xinput_axes(&mut x, false, false, &mut buttons, &mut axes);
        filter_hle_axes(&mut h, false, false, &mut sticky);
        assert_eq!((buttons, axes, sticky.buttons, sticky.axes), (0, 0, 0, 0));
    }

    #[test]
    fn pad_passthrough_keeps_triggers_and_both_sticks() {
        // XInput: all buttons, triggers and sticks active.
        let all = XInputGamepad {
            buttons: 0xFFFF,
            left_trigger: 180,
            right_trigger: 240,
            thumb_lx: 20000,
            thumb_ly: -20000,
            thumb_rx: 22000,
            thumb_ry: -22000,
        };
        let filtered = xinput_passthrough(&all);
        assert_eq!(filtered.buttons, 0); // R3/L3 clicks, D-pad and all buttons blocked
        assert_eq!(filtered.left_trigger, 180);
        assert_eq!(filtered.right_trigger, 240);
        assert_eq!(filtered.thumb_lx, 20000);
        assert_eq!(filtered.thumb_ly, -20000);
        assert_eq!(filtered.thumb_rx, 22000);
        assert_eq!(filtered.thumb_ry, -22000);

        let mut sticky_buttons = 0u16;
        let mut sticky_axes = 0u8;
        let mut holding = all;
        filter_xinput_for_game(&mut holding, true, &mut sticky_buttons, &mut sticky_axes);
        assert_eq!(holding, filtered);
        // Only blocked buttons become sticky; triggers and both sticks stay live.
        assert_eq!(sticky_buttons, 0xFFFF);
        assert_eq!(sticky_axes, 0);

        // Closing with everything still held keeps triggers and both sticks live;
        // only the blocked buttons stay masked.
        let mut after = all;
        filter_xinput_for_game(&mut after, false, &mut sticky_buttons, &mut sticky_axes);
        assert_eq!(after.buttons, 0);
        assert_eq!(after.left_trigger, 180);
        assert_eq!(after.right_trigger, 240);
        assert_eq!((after.thumb_lx, after.thumb_ly), (20000, -20000));
        assert_eq!((after.thumb_rx, after.thumb_ry), (22000, -22000));

        // GameInput HLE: all 16 button bits and both sticks active.
        let all_hle = GameInputPadState {
            buttons: 0xFFFF,
            left_trigger: 0.25,
            right_trigger: 0.75,
            left_x: 0.5,
            left_y: -0.5,
            right_x: 0.6,
            right_y: -0.6,
        };
        let filtered_hle = hle_pad_passthrough(&all_hle);
        assert_eq!(filtered_hle.buttons, 0); // all buttons blocked, incl. R3/L3
        assert_eq!(filtered_hle.left_trigger, 0.25);
        assert_eq!(filtered_hle.right_trigger, 0.75);
        assert_eq!((filtered_hle.left_x, filtered_hle.left_y), (0.5, -0.5));
        assert_eq!((filtered_hle.right_x, filtered_hle.right_y), (0.6, -0.6));

        let mut sticky = PadSticky::new();
        let mut holding_hle = all_hle;
        filter_hle_pad_for_game(&mut holding_hle, true, &mut sticky);
        assert_eq!(holding_hle, filtered_hle);
        assert_eq!(sticky.buttons, 0xFFFF);
        assert_eq!(sticky.axes, 0);

        let mut after_hle = all_hle;
        filter_hle_pad_for_game(&mut after_hle, false, &mut sticky);
        assert_eq!(after_hle.buttons, 0);
        assert_eq!(after_hle.left_trigger, 0.25);
        assert_eq!(after_hle.right_trigger, 0.75);
        assert_eq!((after_hle.left_x, after_hle.left_y), (0.5, -0.5));
        assert_eq!((after_hle.right_x, after_hle.right_y), (0.6, -0.6));
        assert_eq!(sticky.axes, 0);
    }

    #[test]
    fn menu_closed_pad_filter_is_unchanged() {
        let xpad = XInputGamepad {
            buttons: 0xFFFF,
            left_trigger: 120,
            right_trigger: 230,
            thumb_lx: 20000,
            thumb_ly: -15000,
            thumb_rx: 17000,
            thumb_ry: -19000,
        };
        let mut xclosed = xpad;
        let mut sticky_buttons = 0u16;
        let mut sticky_axes = 0u8;
        filter_xinput_for_game(&mut xclosed, false, &mut sticky_buttons, &mut sticky_axes);
        assert_eq!(xclosed.buttons, xpad.buttons);
        assert_eq!(xclosed.left_trigger, xpad.left_trigger);
        assert_eq!(xclosed.right_trigger, xpad.right_trigger);
        assert_eq!(xclosed.thumb_lx, xpad.thumb_lx);
        assert_eq!(xclosed.thumb_ly, xpad.thumb_ly);
        assert_eq!(xclosed.thumb_rx, xpad.thumb_rx);
        assert_eq!(xclosed.thumb_ry, xpad.thumb_ry);
        assert_eq!((sticky_buttons, sticky_axes), (0, 0));

        let hle = GameInputPadState {
            buttons: 0xFFFF,
            left_trigger: 0.4,
            right_trigger: 0.8,
            left_x: 0.5,
            left_y: -0.5,
            right_x: 0.6,
            right_y: -0.6,
        };
        let mut hclosed = hle;
        let mut sticky = PadSticky::new();
        filter_hle_pad_for_game(&mut hclosed, false, &mut sticky);
        assert_eq!(hclosed, hle);
        assert_eq!(sticky, PadSticky::new());
    }

    #[test]
    fn pointer_messages_route_camera_drag_and_swallow_game_clicks() {
        let xy = |x: u32, y: u32| (((y & 0xffff) << 16) | (x & 0xffff)) as isize;
        // Signed client coordinates survive the 16-bit lParam packing.
        assert_eq!(pointer_msg(0x0200, 0, xy(300, 400)), PointerMsg::Move(300, 400));
        assert_eq!(
            pointer_msg(0x0200, 0, xy(0xfffb, 25)),
            PointerMsg::Move(-5, 25)
        );
        // LMB drag rotate / RMB pan button states update the camera.
        assert_eq!(pointer_msg(0x0201, 0, 0), PointerMsg::LeftDown);
        assert_eq!(pointer_msg(0x0202, 0, 0), PointerMsg::LeftUp);
        assert_eq!(pointer_msg(0x0204, 0, 0), PointerMsg::RightDown);
        assert_eq!(pointer_msg(0x0205, 0, 0), PointerMsg::RightUp);
        // Wheel zoom reads the signed high word (positive and negative detents).
        assert_eq!(pointer_msg(0x020A, (120u32 << 16) as usize, 0), PointerMsg::Wheel(120));
        assert_eq!(
            pointer_msg(0x020A, ((-120i32 as u32) << 16) as usize, 0),
            PointerMsg::Wheel(-120)
        );
        // Double-clicks, middle/X buttons and horizontal wheel never reach the game.
        for msg in [0x0203u32, 0x0206, 0x0207, 0x0209, 0x020B, 0x020D, 0x020E] {
            assert_eq!(pointer_msg(msg, 0, 0), PointerMsg::Swallow, "msg {msg:#x}");
        }
        assert_eq!(pointer_msg(0x0208, 0, 0), PointerMsg::Forward);
        assert_eq!(pointer_msg(0x020C, 0, 0), PointerMsg::Forward);
        assert_eq!(pointer_msg(0x0100, 0, 0), PointerMsg::None);
    }

    #[test]
    fn studio_captures_r3_l3_clicks_and_sticks_while_normal_menu_blocks_buttons() {
        use crate::pad::{BTN_LEFT_THUMB, BTN_RIGHT_THUMB};
        let raw = XInputGamepad {
            buttons: BTN_RIGHT_THUMB | BTN_LEFT_THUMB | 0x1000,
            left_trigger: 200,
            right_trigger: 220,
            thumb_lx: 24000,
            thumb_ly: -24000,
            thumb_rx: 26000,
            thumb_ry: -26000,
        };
        // Studio (workbench preview) owns every button and axis: right-stick
        // orbit, R3 reset and L3 all stay inside the preview while the menu is
        // open, and the game gets zero movement/aim/fire input.
        let mut x = raw;
        let (mut buttons, mut axes) = (0, 0);
        filter_xinput_axes(&mut x, true, true, &mut buttons, &mut axes);
        assert_eq!(x, XInputGamepad::default());
        assert_eq!(buttons, raw.buttons);
        // After leaving the workbench, every still-held axis stays masked until neutral.
        let raw_axes = xinput_axes_mask(&raw);
        assert_ne!(raw_axes, 0);
        for holding in [true, false] {
            x = raw;
            filter_xinput_axes(&mut x, holding, false, &mut buttons, &mut axes);
            assert_eq!(x, XInputGamepad::default());
        }
        assert_eq!(axes, raw_axes);
        let mut neutral = XInputGamepad::default();
        filter_xinput_axes(&mut neutral, false, false, &mut buttons, &mut axes);
        assert_eq!((buttons, axes), (0, 0));
        // GameInput HLE path mirrors the same full capture.
        let mut h = GameInputPadState {
            buttons: (BTN_RIGHT_THUMB | BTN_LEFT_THUMB) as u32,
            left_trigger: 0.8,
            right_trigger: 0.9,
            left_x: 0.7,
            left_y: -0.7,
            right_x: 0.8,
            right_y: -0.8,
        };
        let mut sticky = PadSticky::new();
        filter_hle_axes(&mut h, true, true, &mut sticky);
        assert_eq!(h, GameInputPadState::default());
        assert_eq!(sticky.buttons, (BTN_RIGHT_THUMB | BTN_LEFT_THUMB) as u32);
        filter_hle_axes(&mut h, false, false, &mut sticky);
        assert_eq!(sticky.buttons, 0);
        assert_eq!(sticky.axes, 0);
    }
}
