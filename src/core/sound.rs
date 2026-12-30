//! Core sound cues, tagged playback and the ViceHook script fiber. Feature
//! hooks (player/weapons ticks, preview tick, sound-test logging) are invoked
//! through the tab registry.

#[path = "loading_pcm.rs"]
pub(crate) mod loading_pcm;

use crate::{keys::*, log, menu::Menu};
use std::{
    ffi::c_void,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicU64, AtomicUsize, Ordering},
    },
};
use windows::{
    Win32::System::{LibraryLoader::*, Threading::GetCurrentProcess},
    core::*,
};

const RVA_PLAY: usize = 0x01d28d60;
const RVA_G_FE: usize = 0x0ab43450;
const RVA_QUEUED_FLAG: usize = 0x09d275c8;
const RVA_QUEUED_COUNT: usize = 0x09d171b0;
const RVA_GLOBAL_MUTE_FLAG: usize = 0x071275b4; // read by 0x05ea5650 in PlaySound
const RVA_METADATA_SLOT1: usize = 0x0764e3a8; // [ptr + 0xd7] read by 0x05171d60(1)
const OFF_METADATA_READY: usize = 0xd7;
const MAX_CUE_LOGS_PER_STATE: u32 = 20;

// `audFrontendAudioEntity::Update` (vtable +0x28) runs from audController on
// the audio update thread every audio frame, including pause/loading screens.
// The stock pause/resume cue is queued from this same function (0x043d8cbd),
// so calling PlaySound after the original returns is the unpaused game path.
const RVA_FE_UPDATE: usize = 0x043d89d0;
const FE_UPDATE_VERIFY: [u8; 5] = [0x41, 0x57, 0x41, 0x56, 0x56]; // push r15; push r14; push rsi
const OFF_FE_PAUSED: usize = 0x6e6; // latched pause-menu flag read by Update

const PROLOGUE: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x48,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cue {
    Open,
    Close,
    Navigate,
    Change,
    Slider,
    TabPrev,
    TabNext,
    Select,
    Confirm,
    Back,
    Toggle,
    Error,
}

// GTA VI audio sets from ui_content.rpf:
// - FRONTEND_MENU_SOUNDS (c39b8368): pause/resume open/close.
// - INVENTORY_WEAPON_MENU_SOUNDSET (f42f04db): weapon menu feedback
//   (ui_content.rpf/1a83c1e077618101.zmt.xml, INVENTORY_WEAPON_MENU).
// - SHOP_MENU_SOUNDSET (fd94c5aa): weapon store/shop apply/delete/reset
//   (ui_content.rpf/dd39eb1bde14226e.zmt.xml, SHOP_MENU feedback).
// Multiple keys of one set can resolve to the same recorded root; the chosen
// pairs are the exact game events listed in research/UI_SOUNDS.md.
pub const CUE_OPEN: Option<(u32, u32)> = Some((0x9d8cddc8, 0xc39b8368)); // pause
pub const CUE_CLOSE: Option<(u32, u32)> = Some((0x2505a370, 0xc39b8368)); // resume
pub const CUE_NAVIGATE: Option<(u32, u32)> = Some((0xdcc558bb, 0xf42f04db)); // NAV_UP
pub const CUE_CHANGE: Option<(u32, u32)> = Some((0x4c3fe1e7, 0xf42f04db)); // NAV_RIGHT
pub const CUE_SLIDER: Option<(u32, u32)> = Some((0x4c3fe1e7, 0xf42f04db)); // NAV_RIGHT (same root as NAV_LEFT)
pub const CUE_TAB_PREV: Option<(u32, u32)> = Some((0x94c04065, 0xf42f04db)); // BUMPER_LEFT
pub const CUE_TAB_NEXT: Option<(u32, u32)> = Some((0xbe530fa2, 0xf42f04db)); // BUMPER_RIGHT
pub const CUE_SELECT: Option<(u32, u32)> = Some((0x5dafdc72, 0xf42f04db)); // ACCEPT
pub const CUE_CONFIRM: Option<(u32, u32)> = Some((0x45021b6f, 0xfd94c5aa)); // SHOP_MENU SELECT
pub const CUE_BACK: Option<(u32, u32)> = Some((0x37418674, 0xf42f04db)); // BACK
pub const CUE_TOGGLE: Option<(u32, u32)> = Some((0x457a03e0, 0xf42f04db)); // TOGGLE_STATS
pub const CUE_ERROR: Option<(u32, u32)> = Some((0x44de791c, 0xf42f04db)); // NAV_ERROR

pub fn cue_sound(cue: Cue) -> Option<(u32, u32)> {
    match cue {
        Cue::Open => CUE_OPEN,
        Cue::Close => CUE_CLOSE,
        Cue::Navigate => CUE_NAVIGATE,
        Cue::Change => CUE_CHANGE,
        Cue::Slider => CUE_SLIDER,
        Cue::TabPrev => CUE_TAB_PREV,
        Cue::TabNext => CUE_TAB_NEXT,
        Cue::Select => CUE_SELECT,
        Cue::Confirm => CUE_CONFIRM,
        Cue::Back => CUE_BACK,
        Cue::Toggle => CUE_TOGGLE,
        Cue::Error => CUE_ERROR,
    }
}

/// Cue for keybind capture/replace/cancel/delete transitions.
pub fn decide_bind_cue(
    before: &crate::core::binds::Binds,
    after: &crate::core::binds::Binds,
) -> Option<Cue> {
    if before == after {
        return None;
    }
    if after.capture_rejected() {
        return Some(Cue::Error);
    }
    if before.capture.is_some() && after.capture.is_none() && after.rows == before.rows {
        return Some(Cue::Back);
    }
    Some(Cue::Change)
}

/// Fallback cue from the focused row kind. Used when the press had no visible
/// State/Menu change (effects outside Menu state such as engine requests,
/// queued jobs or asynchronous game readback).
pub(crate) fn row_cue(view: &crate::core::tab::RowView, key: u32) -> Option<Cue> {
    use crate::core::tab::Widget;
    if view.read_only {
        return None;
    }
    match key {
        ENTER => match view.widget {
            Widget::Plain | Widget::EmptyHint => None,
            Widget::HomeUpdate { .. } => Some(if view.available { Cue::Confirm } else { Cue::Error }),
            Widget::Slider { .. } => (!view.available).then_some(Cue::Error),
            Widget::Switch { .. } => Some(if view.available { Cue::Toggle } else { Cue::Error }),
            Widget::Action { .. } => Some(if view.available { Cue::Confirm } else { Cue::Error }),
            _ => Some(if view.available { Cue::Change } else { Cue::Error }),
        },
        LEFT | RIGHT => match view.widget {
            Widget::Switch { on } => {
                if !view.available {
                    Some(Cue::Error)
                } else if (key == LEFT && on) || (key == RIGHT && !on) {
                    Some(Cue::Toggle)
                } else {
                    None
                }
            }
            Widget::Choice { .. } | Widget::Setting { .. } => {
                Some(if view.available { Cue::Change } else { Cue::Error })
            }
            // The weapon menu maps an exceeded adjustable value to NAV_ERROR;
            // an emptied press on a slider at its endpoint uses the same cue.
            Widget::Slider { .. } => Some(Cue::Error),
            _ => None,
        },
        _ => None,
    }
}

/// Pure decision function for which UI sound cue should play after a key press.
pub fn decide_cue(key: u32, toggle: u32, before: &Menu, after: &Menu, closed: bool) -> Option<Cue> {
    use crate::core::tab::Widget;

    if closed {
        return Some(Cue::Close);
    }
    if before.binds.capture.is_some() || after.binds.capture.is_some() {
        return decide_bind_cue(&before.binds, &after.binds);
    }
    if let Some(cue) = decide_bind_cue(&before.binds, &after.binds) {
        return Some(cue);
    }
    if key == toggle && !before.capturing_key && !before.typing() {
        return Some(Cue::Close);
    }
    if after.page != before.page {
        return Some(match key {
            BACK | ESC => Cue::Back,
            TAB_PREV | FAV => Cue::TabPrev,
            TAB_NEXT | BIND => Cue::TabNext,
            LEFT | RIGHT => Cue::Change,
            ENTER => Cue::Select,
            _ if after.page == crate::menu::HOME_PAGE || after.page < before.page => Cue::Back,
            _ => Cue::Select,
        });
    }
    if key == FAV && after.favorites != before.favorites {
        return Some(Cue::Change);
    }
    if let Some(cue) = crate::tabs::weapons::summary_cycle_cue(before, after, key) {
        return Some(cue);
    }
    if matches!(key, TAB_PREV | TAB_NEXT | FAV | BIND)
        && crate::tabs::weapons::bench_subtab_changed(before, after)
    {
        return Some(if matches!(key, TAB_PREV | FAV) {
            Cue::TabPrev
        } else {
            Cue::TabNext
        });
    }
    if matches!(key, UP | DOWN) && after.row != before.row {
        return Some(Cue::Navigate);
    }
    if before.capturing_key != after.capturing_key {
        return Some(if !after.capturing_key && after.toggle_key == before.toggle_key {
            Cue::Back
        } else {
            Cue::Change
        });
    }
    let view = before.row_view(before.row);
    let state_changed = crate::tabs::changed(before, after);

    // Inline text edits that finished on this key: commit is Confirm, cancel
    // is Back; an unchanged preset rename is rejected with Error.
    if before.tabs.settings.preset_renaming.is_some()
        && after.tabs.settings.preset_renaming.is_none()
    {
        return Some(if matches!(key, BACK | ESC) {
            Cue::Back
        } else if before.tabs.settings.presets == after.tabs.settings.presets {
            Cue::Error
        } else {
            Cue::Confirm
        });
    }
    if crate::tabs::vehicles::is_renaming(before)
        && !crate::tabs::vehicles::is_renaming(after)
    {
        return Some(if matches!(key, BACK | ESC) {
            Cue::Back
        } else if key == ENTER {
            Cue::Confirm
        } else {
            Cue::Change
        });
    }
    if crate::tabs::weapons::bench_input_active(before)
        && !crate::tabs::weapons::bench_input_active(after)
    {
        return Some(if matches!(key, BACK | ESC) {
            Cue::Back
        } else if key == ENTER {
            Cue::Confirm
        } else {
            Cue::Change
        });
    }

    // Row-kind cues that can also mutate State on the same press.
    if !view.read_only && key == ENTER {
        match view.widget {
            Widget::Switch { .. } => {
                return Some(if view.available { Cue::Toggle } else { Cue::Error });
            }
            Widget::Action { .. } => {
                return Some(if view.available { Cue::Confirm } else { Cue::Error });
            }
            _ => {}
        }
    }
    if !view.read_only && matches!(key, LEFT | RIGHT) {
        match view.widget {
            Widget::Switch { on } => {
                if !view.available {
                    return Some(Cue::Error);
                }
                if (key == LEFT && on) || (key == RIGHT && !on) {
                    return Some(Cue::Toggle);
                }
                return None;
            }
            Widget::Slider { .. } => {
                return Some(if view.available && state_changed {
                    Cue::Slider
                } else {
                    Cue::Error
                });
            }
            _ => {}
        }
    }
    if (before.typing() || matches!(key, LEFT | RIGHT | ENTER)) && state_changed {
        return Some(Cue::Change);
    }
    if key == ENTER && after.row != before.row {
        return Some(Cue::Navigate);
    }
    // Inline rename text field: swallowed keys are not row activations.
    if (before.tabs.settings.preset_renaming.is_some()
        || crate::tabs::vehicles::is_renaming(before)
        || crate::tabs::weapons::bench_input_active(before))
        && matches!(view.widget, Widget::Setting { capturing: true, .. })
    {
        return None;
    }
    row_cue(&view, key)
}

/// Cue for a bound row activated by a shortcut key or mouse button while the
/// menu is open. Unavailable targets cue Error; otherwise the widget kind picks
/// the same weapon-menu cue as a normal press.
pub fn decide_bound_cue(
    before: &Menu,
    after: &Menu,
    fired: bool,
    input: crate::core::binds::Input,
) -> Option<Cue> {
    use crate::core::tab::Widget;
    if !fired {
        return None;
    }
    let target = before.binds.target_for(input)?;
    let view = target.view(before);
    if after.page != before.page {
        return Some(if after.page < before.page {
            Cue::Back
        } else {
            Cue::Select
        });
    }
    if !view.available {
        return Some(Cue::Error);
    }
    if view.read_only {
        return None;
    }
    if let Some(cue) = decide_bind_cue(&before.binds, &after.binds) {
        return Some(cue);
    }
    Some(match view.widget {
        Widget::Switch { .. } => Cue::Toggle,
        Widget::Action { .. } => Cue::Confirm,
        Widget::Slider { .. } => Cue::Slider,
        _ => Cue::Change,
    })
}

const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_READWRITE: u32 = 0x04;
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_FREE: u32 = 0x10000;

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

#[allow(clashing_extern_declarations)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut c_void,
        base_address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        bytes_read: *mut usize,
    ) -> i32;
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
    fn FlushInstructionCache(process: *mut c_void, base: *const c_void, size: usize) -> i32;
    fn GetTickCount64() -> u64;
}

unsafe fn safe_read_bytes(addr: usize, buf: &mut [u8]) -> bool {
    if addr < 0x10000 || addr.checked_add(buf.len()).is_none() {
        return false;
    }
    let mut read = 0usize;
    ReadProcessMemory(
        GetCurrentProcess().0,
        addr as *const c_void,
        buf.as_mut_ptr().cast(),
        buf.len(),
        &mut read,
    ) != 0
        && read == buf.len()
}

fn verify_game_image(base: usize) -> std::result::Result<usize, &'static str> {
    let mut dos = [0u8; 64];
    if !unsafe { safe_read_bytes(base, &mut dos) } {
        return Err("cannot read DOS header");
    }
    if &dos[0..2] != b"MZ" {
        return Err("invalid DOS signature");
    }
    let lfanew = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]) as usize;
    if lfanew < 0x40 || lfanew > 0x1000 {
        return Err("invalid PE header offset");
    }
    let mut pe = [0u8; 0x60];
    let Some(pe_addr) = base.checked_add(lfanew) else {
        return Err("PE header overflow");
    };
    if !unsafe { safe_read_bytes(pe_addr, &mut pe) } {
        return Err("cannot read PE header");
    }
    if &pe[0..4] != b"PE\0\0" {
        return Err("invalid PE signature");
    }
    let magic = u16::from_le_bytes([pe[0x18], pe[0x19]]);
    if magic != 0x20b {
        return Err("not PE32+");
    }
    let image_size = crate::title_image_size(u32::from_le_bytes([pe[0x50], pe[0x51], pe[0x52], pe[0x53]])) as usize;
    let max_needed = RVA_G_FE + OFF_FE_PAUSED + 1;
    if image_size < max_needed || RVA_PLAY + PROLOGUE.len() > image_size {
        return Err("mapped image smaller than expected RVAs");
    }
    let mut bytes = [0u8; 16];
    let Some(play_addr) = base.checked_add(RVA_PLAY) else {
        return Err("play address overflow");
    };
    if !unsafe { safe_read_bytes(play_addr, &mut bytes) } {
        return Err("cannot read play prologue");
    }
    if bytes != PROLOGUE {
        return Err("play prologue mismatch");
    }
    Ok(image_size)
}

type GetGameBaseFn = unsafe extern "C-unwind" fn() -> u64;
type ScriptRegisterFn = unsafe extern "C-unwind" fn(*mut c_void, unsafe extern "C-unwind" fn());
type ScriptWaitFn = unsafe extern "C-unwind" fn(u32);
type PlaySoundFn = unsafe extern "C-unwind" fn(*mut c_void, u32, u32, u8, u8, f32);
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

// ViceHook 0.15 binds its native table after plugin load; probing at init
// before that makes every module latch "unavailable" (found live on 1.0.2.1).
const NATIVE_PROBE_HASH: u64 = 0x6471_F11F_F69D_8A77; // PLAYER_PED_ID
const NATIVE_GATE_MAX_WAIT_MS: u64 = 30_000; // VODKA maps the game late; stay generous
const NATIVE_GATE_MAX_ATTEMPTS: u32 = 10_000;
/// ViceHook's scanNatives() (~55 ms) runs after getGameBase() becomes non-zero.
/// Once PLAYER_PED_ID is first visible, wait a full 200 ms before letting tabs
/// probe/latch capabilities so the native table is complete.
const NATIVE_GATE_SETTLE_MS: u64 = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum GateOutcome {
    Ready,
    Waiting,
    Timeout,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct NativeGate {
    started_ms: Option<u64>,
    ready_since_ms: Option<u64>,
    attempts: u32,
}

impl NativeGate {
    pub(crate) const fn new() -> Self {
        Self {
            started_ms: None,
            ready_since_ms: None,
            attempts: 0,
        }
    }

    pub(crate) fn probe(&mut self, ready: bool, now_ms: u64) -> GateOutcome {
        let start = *self.started_ms.get_or_insert(now_ms);
        self.attempts = self.attempts.saturating_add(1);
        if ready {
            let since = *self.ready_since_ms.get_or_insert(now_ms);
            if now_ms.saturating_sub(since) >= NATIVE_GATE_SETTLE_MS {
                return GateOutcome::Ready;
            }
        } else {
            // A missing probe restarts the settle interval so a transient map
            // state cannot let init_fiber run too early.
            self.ready_since_ms = None;
        }
        if self.attempts >= NATIVE_GATE_MAX_ATTEMPTS
            || now_ms.saturating_sub(start) >= NATIVE_GATE_MAX_WAIT_MS
        {
            GateOutcome::Timeout
        } else {
            GateOutcome::Waiting
        }
    }

    pub(crate) fn attempts(&self) -> u32 {
        self.attempts
    }

    pub(crate) fn waited_ms(&self, now_ms: u64) -> u64 {
        self.started_ms
            .map_or(0, |start| now_ms.saturating_sub(start))
    }
}

static NATIVE_GATE: Mutex<NativeGate> = Mutex::new(NativeGate::new());

const STATE_UNINIT: u8 = 0;
const STATE_READY: u8 = 1;
const STATE_DISABLED: u8 = 2;

const FE_HOOK_OFF: u8 = 0;
const FE_HOOK_ON: u8 = 1;
const FE_HOOK_FAILED: u8 = 2;
const AUDIO_STATE_UNKNOWN: u8 = 0;
const AUDIO_STATE_PAUSED: u8 = 1;
const AUDIO_STATE_LOADING: u8 = 2;
const AUDIO_STATE_INGAME: u8 = 3;
const CUE_ID_NONE: u8 = 0;
const CUE_ID_OPEN: u8 = 1;
const CUE_ID_CLOSE: u8 = 2;
const CUE_ID_NAVIGATE: u8 = 3;
const CUE_ID_CHANGE: u8 = 4;
const CUE_ID_SLIDER: u8 = 5;
const CUE_ID_TAB_PREV: u8 = 6;
const CUE_ID_TAB_NEXT: u8 = 7;
const CUE_ID_SELECT: u8 = 8;
const CUE_ID_CONFIRM: u8 = 9;
const CUE_ID_BACK: u8 = 10;
const CUE_ID_TOGGLE: u8 = 11;
const CUE_ID_ERROR: u8 = 12;
const FIBER_ACTIVE_MS: u64 = 1500;
const STATE_STABLE_CALLS: u32 = 4;

static STATE: AtomicU8 = AtomicU8::new(STATE_UNINIT);
static LOGGED_WAITING: AtomicBool = AtomicBool::new(false);
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static PLAY_FN: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_WAIT: AtomicUsize = AtomicUsize::new(0);
static PENDING: AtomicU64 = AtomicU64::new(0);
static PENDING_META: AtomicU32 = AtomicU32::new(0);
static PENDING_CUE: AtomicU8 = AtomicU8::new(CUE_ID_NONE);
static FE_HOOK_STATE: AtomicU8 = AtomicU8::new(FE_HOOK_OFF);
static FE_HOOK_TRAMP: AtomicUsize = AtomicUsize::new(0);
static FIBER_LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static CURRENT_STATE: AtomicU8 = AtomicU8::new(AUDIO_STATE_UNKNOWN);
static LOGGED_STATE: AtomicU8 = AtomicU8::new(AUDIO_STATE_UNKNOWN);
static CANDIDATE_STATE: AtomicU8 = AtomicU8::new(AUDIO_STATE_UNKNOWN);
static CANDIDATE_COUNT: AtomicU32 = AtomicU32::new(0);
static CUE_LOG_COUNT: AtomicU32 = AtomicU32::new(0);

pub fn game_base() -> usize {
    GAME_BASE.load(Ordering::Acquire)
}
pub fn is_ready() -> bool {
    STATE.load(Ordering::Acquire) == STATE_READY
}
/// True only once the game has been observed in active gameplay (not during
/// the loading/frontend phase or on the transient loading ped).
pub fn is_ingame() -> bool {
    CURRENT_STATE.load(Ordering::Acquire) == AUDIO_STATE_INGAME
}

fn classify_state(paused: bool, fiber_active: bool) -> u8 {
    if paused {
        AUDIO_STATE_PAUSED
    } else if fiber_active {
        AUDIO_STATE_INGAME
    } else {
        AUDIO_STATE_LOADING
    }
}

pub(crate) fn state_name(state: u8) -> &'static str {
    match state {
        AUDIO_STATE_PAUSED => "paused",
        AUDIO_STATE_LOADING => "loading",
        AUDIO_STATE_INGAME => "ingame",
        _ => "unknown",
    }
}

pub(crate) fn is_loading() -> bool {
    CURRENT_STATE.load(Ordering::Acquire) == AUDIO_STATE_LOADING
}

fn cue_id(cue: Cue) -> u8 {
    match cue {
        Cue::Open => CUE_ID_OPEN,
        Cue::Close => CUE_ID_CLOSE,
        Cue::Navigate => CUE_ID_NAVIGATE,
        Cue::Change => CUE_ID_CHANGE,
        Cue::Slider => CUE_ID_SLIDER,
        Cue::TabPrev => CUE_ID_TAB_PREV,
        Cue::TabNext => CUE_ID_TAB_NEXT,
        Cue::Select => CUE_ID_SELECT,
        Cue::Confirm => CUE_ID_CONFIRM,
        Cue::Back => CUE_ID_BACK,
        Cue::Toggle => CUE_ID_TOGGLE,
        Cue::Error => CUE_ID_ERROR,
    }
}

fn cue_label(id: u8) -> &'static str {
    match id {
        CUE_ID_OPEN => "open",
        CUE_ID_CLOSE => "close",
        CUE_ID_NAVIGATE => "navigate",
        CUE_ID_CHANGE => "change",
        CUE_ID_SLIDER => "slider",
        CUE_ID_TAB_PREV => "tab_prev",
        CUE_ID_TAB_NEXT => "tab_next",
        CUE_ID_SELECT => "select",
        CUE_ID_CONFIRM => "confirm",
        CUE_ID_BACK => "back",
        CUE_ID_TOGGLE => "toggle",
        CUE_ID_ERROR => "error",
        _ => "play",
    }
}

unsafe fn metadata_ready(base: usize) -> bool {
    let mut ptr_buf = [0u8; 8];
    if !safe_read_bytes(base.wrapping_add(RVA_METADATA_SLOT1), &mut ptr_buf) {
        return false;
    }
    let ptr = usize::from_le_bytes(ptr_buf);
    if ptr == 0 {
        return false;
    }
    let mut ready = [0u8; 1];
    safe_read_bytes(ptr.wrapping_add(OFF_METADATA_READY), &mut ready) && ready[0] != 0
}

// GET_IS_LOADING_SCREEN_ACTIVE -> 0x1f6a7c0 -> 0x4f862d0. PlaySound also
// checks it at 0x1d2906d and can synchronously drain via 0x5ab135e.
const RVA_LOADING: usize = 0x07453ed0;
const RVA_CREATE_ENABLED: usize = 0x0aa31c52;
const RVA_ALLOC_ENABLED: usize = 0x09e68a1c;

pub(crate) fn observed_state(latched: bool, loading: bool, seen: bool, active: bool) -> u8 {
    // +0x6e6 is the audio latch (0x43d8c8c..cc2), including pause_menu
    // (0x01c46ad2) and map (0x8646b488). A stopped fiber alone is ambiguous.
    // shortcut: infer pause after gameplay stalls outside a loading screen.
    // Replace this fallback if a separate pause UI signal becomes available.
    classify_state(latched || (seen && !active && !loading), active && !loading)
}

// Update uses the preloaded FRONTEND_MENU_SOUNDS view at +0x180
// (0x5bb33dd..34a7). Avoid relying on the two other sets during loading:
// map each cue to the same recorded root under FRONTEND_MENU_SOUNDS where it
// exists, otherwise fall back to its Select sound.
const LOADING_SELECT: (u32, u32) = (0xb18082d7, 0xc39b8368); // root bea25ea1
pub(crate) fn loading_pair(pair: (u32, u32)) -> (u32, u32) {
    if pair.1 == 0xc39b8368 {
        return pair;
    }
    let pair = Some(pair);
    if pair == CUE_NAVIGATE {
        (0xa36048b4, 0xc39b8368) // root 306289d4
    } else if pair == CUE_CHANGE {
        (0x0d109c91, 0xc39b8368) // root 83875608
    } else if pair == CUE_BACK {
        (0x37418674, 0xc39b8368) // root c4557289
    } else if pair == CUE_CONFIRM {
        (0x45021b6f, 0xc39b8368) // root 857c4a54
    } else if pair == CUE_ERROR {
        (0xc9206cac, 0xc39b8368) // root ac3aa67c
    } else {
        LOADING_SELECT
    }
}

#[repr(align(16))]
struct SoundParams([u8; 0x3a0]);

// Only on the frontend Update thread. Use the same set, key search and
// reference lookup as 0x43d8d1b..d9f. No metadata survives this call.
unsafe fn loading_sound(base: usize, sound: u32, set: u32, sample: &mut StartSample) -> (bool, &'static str) {
    if core::ptr::read_volatile((base + RVA_GLOBAL_MUTE_FLAG) as *const u8) != 0 {
        return (false, "global_mute");
    }
    if !metadata_ready(base) {
        return (false, "metadata_not_ready");
    }
    let view = base + RVA_G_FE + 0x180;
    let entries = core::ptr::read_volatile(view as *const usize);
    if entries == 0 || core::ptr::read_volatile((view + 8) as *const u32) != set {
        return (false, "set_missing");
    }
    let id = core::ptr::read_volatile((view + 12) as *const u32);
    let count: unsafe extern "win64" fn(usize) -> u32 = core::mem::transmute(base + 0x51fcdb0);
    let key_at: unsafe extern "win64" fn(usize, u32) -> u32 = core::mem::transmute(base + 0x51fcd90);
    let mut lo = 0;
    let mut hi = count(entries);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let key = key_at(entries, mid);
        if key < sound {
            lo = mid + 1;
        } else if key > sound {
            hi = mid;
        } else {
            let lookup: unsafe extern "win64" fn(&mut u64, usize, u32, u32) -> usize =
                core::mem::transmute(base + 0x5213f90);
            let mut reference = u64::MAX;
            lookup(&mut reference, entries, id, mid);
            if reference == u64::MAX {
                return (false, "invalid_reference");
            }
            return start_loading_sound(base, reference, sample);
        }
    }
    (false, "sound_missing")
}

// LOADING_SCENE (0xe494db3e) uses slot 0x29 at 0x5db627..34.
// 0x5dc839 installs and 0x5320c29 clears this table entry.
const RVA_LOADING_SCENE: usize = 0x09e25dc0 + 0x29 * 8;

#[derive(Default)]
struct StartSample {
    handle: u64,
    status: Option<u32>,
    flags: u8,
}

// Handle lookup checks the generation against the pool at 0x4da31fe.
// Never keep an object pointer across updates.
unsafe fn resolve_sound(base: usize, handle: &u64) -> usize {
    let resolve: unsafe extern "win64" fn(&u64) -> usize =
        core::mem::transmute(base + 0x4da31b0);
    resolve(handle)
}

pub(crate) fn start_reason(status: Option<u32>) -> &'static str {
    // 0x4de14b0 normalizes everything except 0 and 1 to rejection.
    match status {
        None => "handle_missing",
        Some(0) => "start_pending",
        Some(1) => "start_accepted",
        Some(_) => "start_rejected",
    }
}

// 0x4a7652 rejoins 0x4a7619. That path posts a timed request
// (0x4a799a) and marks only the current buffer (0x4a7ab0). Mirror the
// immediate frontend branch at 0x1d28fb1..047 on the Update thread.
unsafe fn start_loading_sound(
    base: usize, reference: u64, sample: &mut StartSample,
) -> (bool, &'static str) {
    let init: unsafe extern "win64" fn(*mut u8) -> usize = core::mem::transmute(base + 0x52b3070);
    let variable: unsafe extern "win64" fn(*mut u8, u32, f32, u8) -> u8 =
        core::mem::transmute(base + 0x544b920);
    let create: unsafe extern "win64" fn(usize, u64, &mut u64, *mut u8) -> u8 =
        core::mem::transmute(base + 0xf29110);
    let start: unsafe extern "win64" fn(usize, usize, u32, u32) -> u32 =
        core::mem::transmute(base + 0x8404b0);
    let release: unsafe extern "win64" fn(*mut u8) = core::mem::transmute(base + 0x4de1380);
    let mut params = SoundParams([0; 0x3a0]);
    let p = params.0.as_mut_ptr();
    init(p);
    // 0x1d28f22..4e, including the first-play interval (0x1d28e6b).
    *p.add(0x396) |= 4;
    core::ptr::write_unaligned(p.add(0x308).cast::<u32>(), 1);
    core::ptr::write_unaligned(p.add(0x274).cast::<u16>(), 0);
    variable(p, 0xd20a26bc, 5.0, 1);
    sample.handle = 0x000f_ffff_0000_0000;
    let created = create(base + RVA_G_FE, reference, &mut sample.handle, p) != 0;
    if created {
        let obj = resolve_sound(base, &sample.handle);
        if obj != 0 {
            sample.status = Some(start(obj, 0, 0, 0));
            let obj = resolve_sound(base, &sample.handle);
            if obj != 0 {
                sample.flags = core::ptr::read_volatile((obj + 0xf8) as *const u8);
                mark_cue_buffers(base, obj);
            }
        }
    }
    release(p.add(0x37a));
    (created, if created { start_reason(sample.status) } else { "creation_rejected" })
}

// Exactly the new voice's four dirty bits (0x1d29006..47). The engine
// consumes them. No entity, category or scene settings are changed.
unsafe fn mark_cue_buffers(base: usize, obj: usize) {
    let index = core::ptr::read((obj + 0xd4) as *const u16);
    let bank = core::ptr::read((obj + 0x7e) as *const u8);
    let pools = core::ptr::read((base + 0xab73aa0) as *const usize);
    let stride = core::ptr::read((base + 0xab73a8c) as *const u32);
    if index == u16::MAX || bank >= 15 || pools == 0 || stride < 0x63b {
        return;
    }
    let pool = core::ptr::read((pools + bank as usize * 0x8ad0 + 0x8ac0) as *const usize);
    if pool != 0 {
        let voice = pool + index as usize * stride as usize;
        for offset in [0x3d6, 0x476, 0x516, 0x5b6] {
            let flag = (voice + offset) as *mut u8;
            core::ptr::write_volatile(flag, core::ptr::read_volatile(flag) | 1);
        }
    }
}

// Only bounded logged cues enter this two-update delay. One cue at most
// is consumed per Update. Discard samples if the engine shuts down.
static LAST_HANDLE: AtomicU64 = AtomicU64::new(0);
static PRIOR_HANDLE: AtomicU64 = AtomicU64::new(0);

unsafe fn sample_loading_handle(base: usize) {
    let handle = PRIOR_HANDLE.swap(LAST_HANDLE.swap(0, Ordering::Relaxed), Ordering::Relaxed);
    if handle == 0 {
        return;
    }
    if core::ptr::read_volatile((base + RVA_QUEUED_FLAG) as *const u8) & 1 == 0 {
        PRIOR_HANDLE.store(0, Ordering::Relaxed);
        return;
    }
    let obj = resolve_sound(base, &handle);
    if obj == 0 {
        log(format!("sound: handle={handle:#018x} updates=2 resolved=false"));
    } else {
        let flags = core::ptr::read_volatile((obj + 0xf8) as *const u8);
        log(format!("sound: handle={handle:#018x} updates=2 resolved=true flags_f8={flags:#04x}"));
    }
}

// Drains the latest queued cue through the game's frontend PlaySound. Called
// from ViceHook's SEH-guarded script fiber and the audio-update thread hook;
// no Drop values live across game calls and no panicking code runs here.
unsafe fn drain_pending(base: usize, play_addr: usize, path: &'static str) {
    let packed = PENDING.swap(0, Ordering::AcqRel);
    if packed == 0 {
        return;
    }
    let meta = PENDING_META.swap(0, Ordering::Acquire);
    let cue = PENDING_CUE.swap(CUE_ID_NONE, Ordering::Acquire);
    let sound = packed as u32;
    let set = (packed >> 32) as u32;
    let queued_flag = core::ptr::read_volatile(base.wrapping_add(RVA_QUEUED_FLAG) as *const u8);
    let q_before = core::ptr::read_volatile(base.wrapping_add(RVA_QUEUED_COUNT) as *const u32);
    let play_fn: PlaySoundFn = core::mem::transmute(play_addr);
    // Flag bit 0 is set at audio init (0x02426d57) and cleared at shutdown
    // (0x0242efb5): with it clear the audio engine is not running, so skip.
    let audio_up = (queued_flag & 1) != 0;
    let state = CURRENT_STATE.load(Ordering::Acquire);
    let loading = core::ptr::read_volatile((base + RVA_LOADING) as *const u32);
    let direct = audio_up && path == "audio_update" && cue != CUE_ID_NONE
        && meta == 0 && state == AUDIO_STATE_LOADING;
    let (sound, set) = if direct {
        loading_pair((sound, set))
    } else {
        (sound, set)
    };
    let mut sample = StartSample::default();
    let result = if direct {
        Some(loading_sound(base, sound, set, &mut sample))
    } else {
        None
    };
    if audio_up && !direct {
        play_fn(
            base.wrapping_add(RVA_G_FE) as *mut c_void,
            sound,
            set,
            1,
            0,
            -100.0,
        );
    }
    let q_after = core::ptr::read_volatile(base.wrapping_add(RVA_QUEUED_COUNT) as *const u32);
    let (played, reason) = if let Some((_, reason)) = result {
        (matches!(sample.status, Some(0 | 1)), reason)
    } else if !audio_up {
        (false, "audio_not_running")
    } else if q_after > q_before {
        (true, "queued")
    } else {
        let global_mute = core::ptr::read_volatile(
            base.wrapping_add(RVA_GLOBAL_MUTE_FLAG) as *const u8,
        ) != 0;
        if global_mute {
            (false, "global_mute")
        } else if !metadata_ready(base) {
            (false, "metadata_not_ready")
        } else {
            (false, "playsound_rejected")
        }
    };
    if meta != 0 {
        crate::tabs::sound_played(
            meta,
            sound,
            set,
            queued_flag as u32,
            q_before,
            q_after,
        );
    }
    // Include a bounded gameplay sample for comparison when the UI latch
    // stays clear while the user is in the pause menu.
    if state != AUDIO_STATE_INGAME || cue != CUE_ID_NONE {
        let slot = CUE_LOG_COUNT.fetch_add(1, Ordering::AcqRel);
        if slot < MAX_CUE_LOGS_PER_STATE {
            let name = if cue != CUE_ID_NONE {
                cue_label(cue)
            } else if meta != 0 {
                "soundtest"
            } else {
                "play"
            };
            let latch = core::ptr::read_volatile((base + RVA_G_FE + OFF_FE_PAUSED) as *const u8);
            let create = core::ptr::read_volatile((base + RVA_CREATE_ENABLED) as *const u8);
            let alloc = core::ptr::read_volatile((base + RVA_ALLOC_ENABLED) as *const u8);
            let scene = core::ptr::read_volatile((base + RVA_LOADING_SCENE) as *const usize) != 0;
            let detail = if direct {
                if sample.status.is_some() {
                    LAST_HANDLE.store(sample.handle, Ordering::Relaxed);
                }
                format!(" handle={:#018x} start_status={:?} flags_f8={:#04x}",
                    sample.handle, sample.status, sample.flags)
            } else {
                String::new()
            };
            let route = if direct { "frontend_immediate" } else { "frontend_queue" };
            let created = match result {
                Some((true, _)) => "yes",
                Some((false, _)) => "no",
                None => "unknown",
            };
            crate::log(format!(
                "sound: cue={name} state={} path={path} queued_flag={queued_flag} q_before={q_before} q_after={q_after} played={played} reason={reason} route={route} created={created} pause_flag=0x{latch:02x} loading_flag={loading} create_gate={create} alloc_gate={alloc} sound={sound:#010x} set={set:#010x} loading_scene={scene}{detail}",
                state_name(state)
            ));
        }
    }
}

unsafe extern "C-unwind" fn fiber_main() {
    loop {
        let base = GAME_BASE.load(Ordering::Acquire);
        let play_addr = PLAY_FN.load(Ordering::Acquire);
        let wait_addr = SCRIPT_WAIT.load(Ordering::Acquire);
        if base == 0 || play_addr == 0 || wait_addr == 0 {
            return;
        }
        let tick_start = std::time::Instant::now();
        crate::soft_body::diagnostics();
        FIBER_LAST_TICK_MS.store(GetTickCount64(), Ordering::Release);
        if FE_HOOK_STATE.load(Ordering::Acquire) != FE_HOOK_ON
            || CURRENT_STATE.load(Ordering::Acquire) != AUDIO_STATE_LOADING
        {
            drain_pending(base, play_addr, "vicehook");
        }
        for (i, tab) in crate::tabs::TABS.iter().enumerate() {
            let mod_start = std::time::Instant::now();
            tab.tick(base);
            crate::core::perf::record_fiber_mod(
                i,
                tab.id(),
                mod_start.elapsed().as_micros() as u64,
            );
        }
        crate::core::perf::record_fiber_total(tick_start.elapsed().as_micros() as u64);
        let wait_fn: ScriptWaitFn = core::mem::transmute(wait_addr);
        wait_fn(0);
    }
}

type FeUpdateFn = unsafe extern "win64" fn(usize, u32);

unsafe extern "win64" fn hooked_fe_update(g_fe: usize, time_ms: u32) {
    loading_pcm::tick();
    let tramp = FE_HOOK_TRAMP.load(Ordering::Acquire);
    if tramp != 0 {
        let orig: FeUpdateFn = core::mem::transmute(tramp);
        orig(g_fe, time_ms);
    }
    if FE_HOOK_STATE.load(Ordering::Acquire) != FE_HOOK_ON {
        return;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    let play_addr = PLAY_FN.load(Ordering::Acquire);
    if base == 0 || play_addr == 0 {
        return;
    }
    if g_fe != 0 {
        let paused_byte = core::ptr::read_volatile(g_fe.wrapping_add(OFF_FE_PAUSED) as *const u8);
        let paused = paused_byte != 0;
        let now = GetTickCount64();
        let fiber_ms = FIBER_LAST_TICK_MS.load(Ordering::Acquire);
        let fiber_active = fiber_ms != 0 && now.saturating_sub(fiber_ms) <= FIBER_ACTIVE_MS;
        let loading = core::ptr::read_volatile((base + RVA_LOADING) as *const u32);
        let observed = observed_state(paused, loading != 0, fiber_ms != 0, fiber_active);
        if CURRENT_STATE.swap(observed, Ordering::AcqRel) != observed {
            CUE_LOG_COUNT.store(0, Ordering::Release);
        }
        observe_state(observed, paused_byte, fiber_active, loading);
    }
    if STATE.load(Ordering::Acquire) == STATE_READY {
        sample_loading_handle(base);
        drain_pending(base, play_addr, "audio_update");
    }
}

fn observe_state(observed: u8, pause_flag: u8, fiber_active: bool, loading: u32) {
    if observed == AUDIO_STATE_UNKNOWN {
        return;
    }
    let candidate = CANDIDATE_STATE.load(Ordering::Acquire);
    if observed != candidate {
        CANDIDATE_STATE.store(observed, Ordering::Release);
        CANDIDATE_COUNT.store(1, Ordering::Release);
        return;
    }
    let count = CANDIDATE_COUNT.fetch_add(1, Ordering::AcqRel).saturating_add(1);
    if count < STATE_STABLE_CALLS {
        return;
    }
    if LOGGED_STATE.swap(observed, Ordering::AcqRel) == observed {
        return;
    }
    let path = if FE_HOOK_STATE.load(Ordering::Acquire) == FE_HOOK_ON {
        "audio_update"
    } else {
        "vicehook"
    };
    crate::log(format!(
        "sound: path={path} state={} result=ok pause_flag=0x{pause_flag:02x} fiber_active={} loading_flag={loading}",
        state_name(observed),
        u8::from(fiber_active)
    ));
}

fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut u8> {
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

fn patched_update_qword(orig: [u8; 8], rel32: [u8; 4]) -> [u8; 8] {
    let mut patched = orig;
    patched[0] = 0xE9;
    patched[1..5].copy_from_slice(&rel32);
    patched
}

unsafe fn install_fe_update_hook(base: usize, image_size: usize) -> std::result::Result<(), String> {
    match FE_HOOK_STATE.load(Ordering::Acquire) {
        FE_HOOK_ON => return Ok(()),
        FE_HOOK_FAILED => return Err("already failed".into()),
        _ => {}
    }
    if RVA_FE_UPDATE + 8 > image_size {
        FE_HOOK_STATE.store(FE_HOOK_FAILED, Ordering::Release);
        return Err("image smaller than Update RVA".into());
    }
    let addr = base + RVA_FE_UPDATE;
    let mut actual = [0u8; 8];
    if !safe_read_bytes(addr, &mut actual) {
        FE_HOOK_STATE.store(FE_HOOK_FAILED, Ordering::Release);
        return Err("cannot read Update prologue".into());
    }
    if actual[..FE_UPDATE_VERIFY.len()] != FE_UPDATE_VERIFY {
        FE_HOOK_STATE.store(FE_HOOK_FAILED, Ordering::Release);
        return Err(format!(
            "Update prologue mismatch at {addr:#x} (found {:02x?})",
            &actual[..FE_UPDATE_VERIFY.len()]
        ));
    }
    let Some(page) = alloc_near_page(base, image_size) else {
        FE_HOOK_STATE.store(FE_HOOK_FAILED, Ordering::Release);
        return Err("no near page for Update relay".into());
    };

    // [0x00] relay: jmp qword ptr [rip+0]; dq hooked_fe_update
    let mut relay = [0u8; 14];
    relay[0..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    relay[6..14].copy_from_slice(&(hooked_fe_update as *const () as u64).to_le_bytes());
    core::ptr::copy_nonoverlapping(relay.as_ptr(), page, relay.len());

    // [0x20] trampoline: replaced 5 prologue bytes; jmp qword ptr [rip+0]; dq addr+5
    let tramp = page.add(0x20);
    let mut tb = [0u8; 19];
    tb[..FE_UPDATE_VERIFY.len()].copy_from_slice(&actual[..FE_UPDATE_VERIFY.len()]);
    tb[5..11].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    tb[11..19].copy_from_slice(&((addr + 5) as u64).to_le_bytes());
    core::ptr::copy_nonoverlapping(tb.as_ptr(), tramp, tb.len());

    let mut old_prot = 0u32;
    if VirtualProtect(page as *mut c_void, 0x1000, PAGE_EXECUTE_READ, &mut old_prot) == 0 {
        FE_HOOK_STATE.store(FE_HOOK_FAILED, Ordering::Release);
        return Err("VirtualProtect(RX) failed for Update relay".into());
    }
    FlushInstructionCache(
        GetCurrentProcess().0 as *mut c_void,
        page as *const c_void,
        0x40,
    );

    let diff = (page as i64) - ((addr + 5) as i64);
    let Ok(rel) = i32::try_from(diff) else {
        FE_HOOK_STATE.store(FE_HOOK_FAILED, Ordering::Release);
        return Err("Update relay out of rel32 reach".into());
    };
    let patched = patched_update_qword(actual, rel.to_le_bytes());
    let mut ignored = 0u32;
    if VirtualProtect(addr as *mut c_void, 8, PAGE_EXECUTE_READWRITE, &mut ignored) == 0 {
        FE_HOOK_STATE.store(FE_HOOK_FAILED, Ordering::Release);
        return Err("VirtualProtect(RWX) failed for Update".into());
    }
    FE_HOOK_TRAMP.store(tramp as usize, Ordering::Release);
    core::ptr::write_unaligned(addr as *mut u64, u64::from_le_bytes(patched));
    let mut restored_prot = 0u32;
    let _ = VirtualProtect(addr as *mut c_void, 8, ignored, &mut restored_prot);
    FlushInstructionCache(
        GetCurrentProcess().0 as *mut c_void,
        addr as *const c_void,
        8,
    );
    FE_HOOK_STATE.store(FE_HOOK_ON, Ordering::Release);
    Ok(())
}

/// Attempts to attach to ViceHook.dll and register one script fiber for the process.
/// Retries on subsequent menu openings until it succeeds or hits a definitive mismatch.
pub unsafe fn init(module: usize) {
    if STATE.load(Ordering::Acquire) != STATE_UNINIT {
        return;
    }
    let Ok(vh) = GetModuleHandleW(w!("ViceHook.dll")) else {
        if !LOGGED_WAITING.swap(true, Ordering::AcqRel) {
            log("sound: ViceHook.dll not loaded; staying silent");
        }
        return;
    };
    let (Some(get_base_p), Some(register_p), Some(wait_p)) = (
        GetProcAddress(vh, s!("getGameBase")),
        GetProcAddress(vh, s!("scriptRegister")),
        GetProcAddress(vh, s!("scriptWait")),
    ) else {
        STATE.store(STATE_DISABLED, Ordering::Release);
        log("sound: ViceHook.dll missing exports; staying silent");
        return;
    };
    let get_base: GetGameBaseFn = std::mem::transmute(get_base_p);
    let register: ScriptRegisterFn = std::mem::transmute(register_p);
    let base = get_base() as usize;
    if base == 0 {
        if !LOGGED_WAITING.swap(true, Ordering::AcqRel) {
            log("sound: ViceHook game base not ready yet; staying silent");
        }
        return;
    }
    // Shared native-availability gate for every tab/module that probes
    // nativeExists in init_fiber: do not let them latch "unavailable" before
    // ViceHook has finished binding its native table. Non-blocking bounded
    // retry across calls (outer UI loop / open session retry every frame).
    match GetProcAddress(vh, s!("nativeExists")) {
        Some(exists_p) => {
            let exists_fn: NativeExistsFn = unsafe { std::mem::transmute(exists_p) };
            let ready = unsafe { exists_fn(NATIVE_PROBE_HASH) != 0 };
            let now = unsafe { GetTickCount64() };
            let (outcome, attempts, waited_ms) = {
                let mut gate = NATIVE_GATE.lock().unwrap_or_else(|e| e.into_inner());
                let outcome = gate.probe(ready, now);
                (outcome, gate.attempts(), gate.waited_ms(now))
            };
            match outcome {
                GateOutcome::Waiting => return,
                GateOutcome::Ready => log(format!(
                    "sound: native availability hash=0x{NATIVE_PROBE_HASH:016X} attempts={attempts} waited_ms={waited_ms} result=ready"
                )),
                GateOutcome::Timeout => log(format!(
                    "sound: native availability hash=0x{NATIVE_PROBE_HASH:016X} attempts={attempts} waited_ms={waited_ms} result=timeout (initializing anyway; features may report unavailable)"
                )),
            }
        }
        None => log("sound: native availability result=unsupported (nativeExists export missing; continuing)"),
    }
    let image_size = match verify_game_image(base) {
        Ok(sz) => sz,
        Err(reason) => {
            STATE.store(STATE_DISABLED, Ordering::Release);
            log(format!(
                "sound: preflight failed (base=0x{base:x}, {reason}); staying silent"
            ));
            return;
        }
    };
    GAME_BASE.store(base, Ordering::Release);
    PLAY_FN.store(base + RVA_PLAY, Ordering::Release);
    SCRIPT_WAIT.store(wait_p as usize, Ordering::Release);
    if STATE
        .compare_exchange(
            STATE_UNINIT,
            STATE_READY,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
    {
        crate::tabs::init_fiber(vh, base, image_size);
        register(module as *mut c_void, fiber_main);
        log(format!(
            "sound: preflight ok (base=0x{base:x}, prologue=ok, fiber=registered)"
        ));
        match install_fe_update_hook(base, image_size) {
            Ok(()) => log("sound: hook path=audio_update result=installed"),
            Err(reason) => log(format!(
                "sound: hook path=audio_update result=failed reason={reason}; using vicehook fiber only"
            )),
        }
    }
}

fn queue_pending(sound: u32, set: u32, meta: u32, cue: u8) {
    if sound == 0 || set == 0 || STATE.load(Ordering::Acquire) != STATE_READY {
        return;
    }
    let packed = ((set as u64) << 32) | (sound as u64);
    PENDING_CUE.store(cue, Ordering::Relaxed);
    PENDING_META.store(meta, Ordering::Relaxed);
    PENDING.store(packed, Ordering::Release);
}

/// Queues a sound pair for the ViceHook script fiber (latest wins, never calls game code).
pub fn play(sound: u32, set: u32) {
    queue_pending(sound, set, 0, CUE_ID_NONE);
}

/// Queues a tagged sound pair (used by Sound Test logging).
pub fn play_tagged(sound: u32, set: u32, meta: u32) {
    queue_pending(sound, set, meta, CUE_ID_NONE);
}

pub fn play_cue(cue: Cue) {
    if let Some((sound, set)) = cue_sound(cue) {
        // The pause latch can still be set during loading. Sample the
        // actual flag here and choose exactly one route before enqueueing.
        if !unsafe { loading_pcm::submit(cue, sound, set) } {
            queue_pending(sound, set, 0, cue_id(cue));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_gate_waits_for_scan_settle_after_probe_and_stays_bounded() {
        assert!(NATIVE_GATE_SETTLE_MS >= 150);
        let mut gate = NativeGate::new();
        assert_eq!(gate.probe(false, 100), GateOutcome::Waiting);
        assert_eq!(gate.attempts(), 1);
        assert_eq!(gate.probe(false, 116), GateOutcome::Waiting);
        assert_eq!(gate.attempts(), 2);
        // First successful probe only starts the settle window.
        assert_eq!(gate.probe(true, 132), GateOutcome::Waiting);
        assert_eq!(gate.attempts(), 3);
        assert_eq!(gate.probe(true, 200), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, 331), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, 332), GateOutcome::Ready);
        assert_eq!(gate.attempts(), 6);
        assert_eq!(gate.waited_ms(332), 232);
        // First probe ready (e.g. base already old): still waits the settle
        // interval before tabs/init_fiber run.
        let mut gate = NativeGate::new();
        assert_eq!(gate.probe(true, 500), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, 699), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, 700), GateOutcome::Ready);
        assert_eq!(gate.attempts(), 3);
        assert_eq!(gate.waited_ms(700), 200);
        // A missing probe resets the settle window; returning true must still
        // wait a full interval.
        let mut gate = NativeGate::new();
        assert_eq!(gate.probe(true, 0), GateOutcome::Waiting);
        assert_eq!(gate.probe(false, 100), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, 150), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, 349), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, 350), GateOutcome::Ready);
        // Bounded by attempt count even if never ready.
        let mut gate = NativeGate::new();
        for i in 0..NATIVE_GATE_MAX_ATTEMPTS - 1 {
            assert_eq!(gate.probe(false, 1000 + i as u64), GateOutcome::Waiting);
        }
        assert_eq!(
            gate.probe(false, 1000 + NATIVE_GATE_MAX_ATTEMPTS as u64),
            GateOutcome::Timeout
        );
        // Bounded by elapsed time.
        let mut gate = NativeGate::new();
        assert_eq!(gate.probe(false, 0), GateOutcome::Waiting);
        assert_eq!(gate.probe(false, NATIVE_GATE_MAX_WAIT_MS - 1), GateOutcome::Waiting);
        assert_eq!(gate.probe(false, NATIVE_GATE_MAX_WAIT_MS), GateOutcome::Timeout);
        // A late first ready still times out at the overall wait bound if its
        // settle window cannot complete inside it.
        let mut gate = NativeGate::new();
        assert_eq!(gate.probe(false, 0), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, NATIVE_GATE_MAX_WAIT_MS - 100), GateOutcome::Waiting);
        assert_eq!(gate.probe(true, NATIVE_GATE_MAX_WAIT_MS), GateOutcome::Timeout);
    }

    #[test]
    fn state_classification_covers_paused_loading_and_ingame() {
        assert_eq!(classify_state(true, false), AUDIO_STATE_PAUSED);
        assert_eq!(classify_state(true, true), AUDIO_STATE_PAUSED);
        assert_eq!(classify_state(false, true), AUDIO_STATE_INGAME);
        assert_eq!(classify_state(false, false), AUDIO_STATE_LOADING);
        assert_eq!(state_name(AUDIO_STATE_PAUSED), "paused");
        assert_eq!(state_name(AUDIO_STATE_LOADING), "loading");
        assert_eq!(state_name(AUDIO_STATE_INGAME), "ingame");
        assert_eq!(state_name(AUDIO_STATE_UNKNOWN), "unknown");
    }

    #[test]
    fn update_patch_keeps_remaining_prologue_bytes() {
        let orig = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
        let patched = patched_update_qword(orig, [0x78, 0x56, 0x34, 0x12]);
        assert_eq!(patched, [0xE9, 0x78, 0x56, 0x34, 0x12, 0x57, 0x55, 0x53]);
        assert_eq!(&FE_UPDATE_VERIFY, &orig[..5]);
    }

    #[test]
    fn cue_labels_cover_every_cue() {
        for (cue, name) in [
            (Cue::Open, "open"),
            (Cue::Close, "close"),
            (Cue::Navigate, "navigate"),
            (Cue::Change, "change"),
            (Cue::Slider, "slider"),
            (Cue::TabPrev, "tab_prev"),
            (Cue::TabNext, "tab_next"),
            (Cue::Select, "select"),
            (Cue::Confirm, "confirm"),
            (Cue::Back, "back"),
            (Cue::Toggle, "toggle"),
            (Cue::Error, "error"),
        ] {
            let id = cue_id(cue);
            assert_ne!(id, CUE_ID_NONE);
            assert_eq!(cue_label(id), name);
        }
        assert_eq!(cue_label(CUE_ID_NONE), "play");
        assert_eq!(cue_sound(Cue::Error), CUE_ERROR);
    }

    fn find_sandbox_row(label: &str) -> Option<(usize, usize, usize)> {
        let fake = Menu::fake();
        let ti = crate::tabs::TABS
            .iter()
            .position(|t| t.id() == "sandbox")?;
        let tab = crate::tabs::TABS[ti];
        for local in 0..tab.pages().len() {
            let n = tab.count(&fake, local);
            for row in 0..n {
                if tab.row_view(&fake, local, row).label == label {
                    return Some((crate::tabs::global_page(ti, local), row, n));
                }
            }
        }
        None
    }

    #[test]
    fn action_whose_effect_is_outside_state_still_cues_once() {
        let mut m = Menu::fake();
        m.page = crate::tabs::player::RANDOMIZE_RESET_PAGE;
        let row = (0..m.count())
            .find(|&r| m.index(r) == crate::tabs::player::PHYSIQUE_APPLY)
            .expect("Apply Body Shape row");
        m.row = row;
        m.top = 0;
        let view = m.row_view(row);
        assert!(!view.read_only && view.available);
        assert!(matches!(view.widget, crate::core::tab::Widget::Action { .. }));
        let before = m.clone();
        assert!(!m.press(ENTER));
        assert!(before.tabs == m.tabs, "action effect is outside Menu state");
        assert_eq!(
            decide_cue(ENTER, 113, &before, &m, false),
            Some(Cue::Confirm)
        );
    }

    #[test]
    fn sandbox_action_rows_stop_all_and_delete_everything_cue() {
        for label in ["Stop All Toys", "Delete Everything Sandbox Spawned"] {
            let (page, row, _) = find_sandbox_row(label).unwrap_or_else(|| panic!("{label}"));
            let mut m = Menu::fake();
            m.page = page;
            m.row = row;
            m.top = 0;
            let view = m.row_view(row);
            assert!(
                matches!(view.widget, crate::core::tab::Widget::Action { .. }),
                "{label}: {:?}",
                view.widget
            );
            // Even with identical snapshots (no State change at all) the action row cues.
            let before = m.clone();
            assert_eq!(
                decide_cue(ENTER, 113, &before, &m, false),
                Some(Cue::Confirm),
                "{label}"
            );
            // And with the Sandbox revision bump from a real activation it is still one cue.
            let mut after = m.clone();
            after.tabs.sandbox.rev = after.tabs.sandbox.rev.wrapping_add(1);
            assert_eq!(
                decide_cue(ENTER, 113, &before, &after, false),
                Some(Cue::Confirm),
                "{label} state+row"
            );
            assert_eq!(
                decide_cue(crate::keys::LEFT, 113, &before, &after, false),
                Some(Cue::Change),
                "{label} Sandbox revision bump cues once"
            );
            // LEFT on an action row queues nothing in the real engine and stays silent.
            let mut left = m.clone();
            assert!(!left.press(crate::keys::LEFT));
            assert_eq!(
                decide_cue(crate::keys::LEFT, 113, &before, &left, false),
                None,
                "{label} left"
            );
        }
    }

    #[test]
    fn header_and_read_only_info_rows_are_silent() {
        use crate::core::tab::{RowView, Widget};
        for key in [ENTER, crate::keys::LEFT, crate::keys::RIGHT] {
            assert_eq!(row_cue(&RowView::new("Health", Widget::Plain, true), key), None);
            assert_eq!(row_cue(&RowView::new("Hint", Widget::EmptyHint, true), key), None);
            assert_eq!(
                row_cue(
                    &RowView::new("Armour", Widget::Choice { text: "125 / 150".into() }, true)
                        .read_only(),
                    key
                ),
                None
            );
        }
        // Real read-only Armour info row on Player > Health.
        let mut m = Menu::fake();
        m.page = crate::tabs::player::HEALTH_PAGE;
        let row = (0..m.count())
            .find(|&r| m.index(r) == crate::tabs::player::ARMOUR_INFO)
            .expect("Armour row");
        m.row = row;
        let view = m.row_view(row);
        assert!(view.read_only, "Armour info row is read-only");
        for key in [ENTER, crate::keys::LEFT, crate::keys::RIGHT] {
            let before = m.clone();
            let _ = m.press(key);
            assert!(before.tabs == m.tabs, "read-only row must not change state");
            assert_eq!(
                decide_cue(key, 113, &before, &m, false),
                None,
                "key {key}"
            );
        }
        // Search text field on keyboard is Widget::Plain; empty Enter does nothing.
        let mut m = Menu::fake();
        m.page = crate::tabs::SEARCH_BASE;
        m.row = 0;
        let before = m.clone();
        assert!(!m.press(ENTER));
        assert_eq!(decide_cue(ENTER, 113, &before, &m, false), None);
    }

    #[test]
    fn state_change_and_row_kind_yield_exactly_one_cue() {
        // Player switch changes State and its Switch widget -> still one Change cue.
        let mut m = Menu::fake();
        m.page = crate::tabs::player::HEALTH_PAGE;
        m.row = 0;
        let before = m.clone();
        assert!(!m.press(ENTER));
        assert!(before.tabs != m.tabs);
        assert_eq!(
            decide_cue(ENTER, 113, &before, &m, false),
            Some(Cue::Toggle)
        );
        let cue = decide_cue(ENTER, 113, &before, &m, false);
        assert!(cue.is_some());
    }

    #[test]
    fn text_input_typing_and_picker_cue() {
        let mut m = Menu::fake();
        m.row = m.home_index("Search");
        let before = m.clone();
        assert!(!m.press(ENTER));
        assert_eq!(
            decide_cue(ENTER, 113, &before, &m, false),
            Some(Cue::Select)
        );
        let before = m.clone();
        assert!(m.type_key(b'R' as u32));
        assert_eq!(
            decide_cue(b'R' as u32, 113, &before, &m, false),
            Some(Cue::Change)
        );
        let before = m.clone();
        assert!(m.type_key(crate::keys::BACK));
        assert_eq!(
            decide_cue(crate::keys::BACK, 113, &before, &m, false),
            Some(Cue::Change)
        );
        // Controller letter picker is a Choice row.
        let mut m = Menu::fake();
        m.using_pad = true;
        m.page = crate::tabs::SEARCH_BASE;
        m.row = 0;
        let before = m.clone();
        assert!(!m.press(crate::keys::RIGHT));
        assert_eq!(
            decide_cue(crate::keys::RIGHT, 113, &before, &m, false),
            Some(Cue::Change)
        );
    }

    #[test]
    fn keybind_capture_start_conflict_cancel_and_delete_cue() {
        let token = crate::menu::Fav::Row(crate::tabs::player::PLAYER_INVINCIBLE)
            .encode()
            .unwrap();
        let mut m = Menu::fake();
        m.load_binds(vec![(token, "key:G".into())]);
        m.page = crate::tabs::settings::BINDS_PAGE;
        m.row = crate::core::binds::FIXED_ROWS;
        // Enter starts capture.
        let before = m.clone();
        assert!(!m.press(ENTER));
        assert!(m.binds.capture.is_some());
        assert_eq!(
            decide_cue(ENTER, 113, &before, &m, false),
            Some(Cue::Change)
        );
        // Reserved toggle key -> prompt + Error cue.
        let before = m.clone();
        assert!(!m.press(113));
        assert!(m.binds.capture.is_some());
        assert_eq!(
            decide_cue(113, 113, &before, &m, false),
            Some(Cue::Error)
        );
        // Esc cancels capture -> Back.
        let before = m.clone();
        assert!(!m.press(crate::keys::ESC));
        assert!(m.binds.capture.is_none());
        assert_eq!(
            decide_cue(crate::keys::ESC, 113, &before, &m, false),
            Some(Cue::Back)
        );
        // Delete removes the binding row -> Change.
        let before = m.clone();
        assert!(!m.press(crate::keys::DELETE));
        assert!(m.binds.rows.is_empty());
        assert_eq!(
            decide_cue(crate::keys::DELETE, 113, &before, &m, false),
            Some(Cue::Change)
        );
    }

    #[test]
    fn settings_reset_arm_and_preset_choice_cue() {
        let mut m = Menu::fake();
        m.page = crate::tabs::settings::SETTINGS_PAGE;
        m.row = 6; // Reset to Defaults (row 3 is Remember Options since task 121)
        assert_eq!(m.row_view(m.row).label, "Reset to Defaults");
        let before = m.clone();
        assert!(!m.press(ENTER));
        assert_eq!(
            decide_cue(ENTER, 113, &before, &m, false),
            Some(Cue::Confirm)
        );
        let mut m = Menu::fake();
        m.tabs.settings.presets = vec![crate::tabs::settings::presets::PresetInfo {
            id: 1,
            name: "Preset 1".into(),
            keys: 0,
        }];
        m.page = crate::tabs::settings::PRESETS_PAGE;
        m.row = 1;
        let before = m.clone();
        assert!(!m.press(crate::keys::RIGHT));
        assert_eq!(
            decide_cue(crate::keys::RIGHT, 113, &before, &m, false),
            Some(Cue::Change)
        );
    }

    #[test]
    fn weapon_menu_cue_pairs_match_documented_game_events() {
        const FRONTEND: u32 = 0xc39b8368;
        const WEAPON: u32 = 0xf42f04db;
        const SHOP: u32 = 0xfd94c5aa;
        assert_eq!(CUE_OPEN, Some((0x9d8cddc8, FRONTEND)));
        assert_eq!(CUE_CLOSE, Some((0x2505a370, FRONTEND)));
        assert_eq!(CUE_NAVIGATE, Some((0xdcc558bb, WEAPON))); // NAV_UP
        assert_eq!(CUE_CHANGE, Some((0x4c3fe1e7, WEAPON))); // NAV_RIGHT
        assert_eq!(CUE_SLIDER, CUE_CHANGE);
        assert_eq!(CUE_TAB_PREV, Some((0x94c04065, WEAPON))); // BUMPER_LEFT
        assert_eq!(CUE_TAB_NEXT, Some((0xbe530fa2, WEAPON))); // BUMPER_RIGHT
        assert_eq!(CUE_SELECT, Some((0x5dafdc72, WEAPON))); // ACCEPT
        assert_eq!(CUE_CONFIRM, Some((0x45021b6f, SHOP))); // SELECT
        assert_eq!(CUE_BACK, Some((0x37418674, WEAPON))); // BACK
        assert_eq!(CUE_TOGGLE, Some((0x457a03e0, WEAPON))); // TOGGLE_STATS
        assert_eq!(CUE_ERROR, Some((0x44de791c, WEAPON))); // NAV_ERROR
        for cue in [
            Cue::Open, Cue::Close, Cue::Navigate, Cue::Change, Cue::Slider,
            Cue::TabPrev, Cue::TabNext, Cue::Select, Cue::Confirm, Cue::Back,
            Cue::Toggle, Cue::Error,
        ] {
            assert_eq!(cue_sound(cue), match cue {
                Cue::Open => CUE_OPEN,
                Cue::Close => CUE_CLOSE,
                Cue::Navigate => CUE_NAVIGATE,
                Cue::Change => CUE_CHANGE,
                Cue::Slider => CUE_SLIDER,
                Cue::TabPrev => CUE_TAB_PREV,
                Cue::TabNext => CUE_TAB_NEXT,
                Cue::Select => CUE_SELECT,
                Cue::Confirm => CUE_CONFIRM,
                Cue::Back => CUE_BACK,
                Cue::Toggle => CUE_TOGGLE,
                Cue::Error => CUE_ERROR,
            });
        }
    }

    #[test]
    fn row_kind_cues_cover_toggle_confirm_slider_and_error() {
        use crate::core::tab::{RowView, Widget};
        let on = RowView::new("On", Widget::Switch { on: true }, true);
        assert_eq!(row_cue(&on, ENTER), Some(Cue::Toggle));
        assert_eq!(row_cue(&on, LEFT), Some(Cue::Toggle));
        assert_eq!(row_cue(&on, RIGHT), None);
        let off = RowView::new("Off", Widget::Switch { on: false }, true);
        assert_eq!(row_cue(&off, ENTER), Some(Cue::Toggle));
        assert_eq!(row_cue(&off, LEFT), None);
        assert_eq!(row_cue(&off, RIGHT), Some(Cue::Toggle));
        let unavailable_switch = RowView::new("Off", Widget::Switch { on: false }, false);
        for key in [ENTER, LEFT, RIGHT] {
            assert_eq!(row_cue(&unavailable_switch, key), Some(Cue::Error));
        }
        let action = RowView::new("Apply", Widget::Action { verb: "Apply" }, true);
        assert_eq!(row_cue(&action, ENTER), Some(Cue::Confirm));
        assert_eq!(row_cue(&action, LEFT), None);
        assert_eq!(row_cue(&action, RIGHT), None);
        let unavailable_action = RowView::new("Apply", Widget::Action { verb: "Apply" }, false);
        assert_eq!(row_cue(&unavailable_action, ENTER), Some(Cue::Error));
        let slider = RowView::new("FOV", Widget::Slider {
            fraction: 0.5, text: "70".into(), show_handle: true,
        }, true);
        assert_eq!(row_cue(&slider, ENTER), None);
        assert_eq!(row_cue(&slider, LEFT), Some(Cue::Error));
        assert_eq!(row_cue(&slider, RIGHT), Some(Cue::Error));
        let unavailable_slider = RowView::new("FOV", Widget::Slider {
            fraction: 0.5, text: "70".into(), show_handle: true,
        }, false);
        for key in [ENTER, LEFT, RIGHT] {
            assert_eq!(row_cue(&unavailable_slider, key), Some(Cue::Error));
        }
        let choice = RowView::new("Scale", Widget::Choice { text: "Standard".into() }, true);
        for key in [ENTER, LEFT, RIGHT] {
            assert_eq!(row_cue(&choice, key), Some(Cue::Change));
        }
        let unavailable_choice = RowView::new("Scale", Widget::Choice { text: "Standard".into() }, false);
        for key in [ENTER, LEFT, RIGHT] {
            assert_eq!(row_cue(&unavailable_choice, key), Some(Cue::Error));
        }
    }

    #[test]
    fn switch_toggle_directions_and_slider_step_cues() {
        let mut m = Menu::fake();
        m.page = crate::tabs::player::HEALTH_PAGE;
        m.row = 0;
        let before = m.clone();
        assert!(!m.press(ENTER));
        assert_eq!(decide_cue(ENTER, 113, &before, &m, false), Some(Cue::Toggle));
        // Already on: LEFT turns it off (Toggle), RIGHT is a no-op (silent).
        let before = m.clone();
        assert!(!m.press(RIGHT));
        assert_eq!(decide_cue(RIGHT, 113, &before, &m, false), None);
        let before = m.clone();
        assert!(!m.press(LEFT));
        assert_eq!(decide_cue(LEFT, 113, &before, &m, false), Some(Cue::Toggle));
        // Already off: LEFT is a no-op, RIGHT turns it on.
        let before = m.clone();
        assert!(!m.press(LEFT));
        assert_eq!(decide_cue(LEFT, 113, &before, &m, false), None);
        let before = m.clone();
        assert!(!m.press(RIGHT));
        assert_eq!(decide_cue(RIGHT, 113, &before, &m, false), Some(Cue::Toggle));

        // Find a real slider in any tab whose RIGHT press changes State.
        let mut found = false;
        'tabs: for (ti, tab) in crate::tabs::TABS.iter().enumerate() {
            for local in 0..tab.pages().len() {
                let page = crate::tabs::global_page(ti, local);
                let n = tab.count(&m, local);
                for row in 0..n {
                    m.page = page;
                    m.row = row;
                    m.top = 0;
                    let view = m.row_view(row);
                    if !matches!(view.widget, crate::core::tab::Widget::Slider { .. })
                        || !view.available || view.read_only
                    {
                        continue;
                    }
                    let before = m.clone();
                    assert!(!m.press(crate::keys::RIGHT));
                    if crate::tabs::changed(&before, &m)
                        && decide_cue(crate::keys::RIGHT, 113, &before, &m, false)
                            == Some(Cue::Slider)
                    {
                        found = true;
                        break 'tabs;
                    }
                }
            }
        }
        assert!(found, "expected at least one slider row that changes on RIGHT");
    }

    #[test]
    fn workbench_tab_switch_uses_bumper_cues() {
        use crate::tabs::weapons::{bench, bench_design_mode, bench_page_global};
        let mut m = Menu::fake();
        let weapon = crate::weapons::data::WEAPONS
            .iter()
            .position(|w| w.hash == 0x298D4E30)
            .unwrap();
        m.page = crate::tabs::weapons::WEAPONS_PAGE;
        bench::start(&mut m, weapon);
        let work = bench_page_global(bench::WORK);
        assert_eq!(m.page, work);
        assert!(!bench_design_mode(&m));
        // LB/RB switch Components <-> Design in place with bumper cues.
        let before = m.clone();
        assert!(!m.press(crate::keys::TAB_NEXT));
        assert_eq!(m.page, work);
        assert!(bench_design_mode(&m));
        assert_eq!(
            decide_cue(crate::keys::TAB_NEXT, 113, &before, &m, false),
            Some(Cue::TabNext)
        );
        let before = m.clone();
        assert!(!m.press(crate::keys::TAB_PREV));
        assert_eq!(m.page, work);
        assert!(!bench_design_mode(&m));
        assert_eq!(
            decide_cue(crate::keys::TAB_PREV, 113, &before, &m, false),
            Some(Cue::TabPrev)
        );
        // Keyboard alternates used on workbench rows: K forward, F backward.
        let before = m.clone();
        assert!(!m.press(crate::keys::BIND));
        assert_eq!(m.page, work);
        assert!(bench_design_mode(&m));
        assert_eq!(
            decide_cue(crate::keys::BIND, 113, &before, &m, false),
            Some(Cue::TabNext)
        );
        let before = m.clone();
        assert!(!m.press(crate::keys::FAV));
        assert_eq!(m.page, work);
        assert!(!bench_design_mode(&m));
        assert_eq!(
            decide_cue(crate::keys::FAV, 113, &before, &m, false),
            Some(Cue::TabPrev)
        );
        // Single-tab Armory/Models/Presets pages stay put and cue nothing.
        for page in [
            bench_page_global(bench::PICK),
            bench_page_global(bench::MODELS),
            bench_page_global(bench::SAVED),
        ] {
            m.page = page;
            m.row = 0;
            m.top = 0;
            for key in [
                crate::keys::TAB_NEXT,
                crate::keys::TAB_PREV,
                crate::keys::BIND,
                crate::keys::FAV,
            ] {
                let before = m.clone();
                assert!(!m.press(key));
                assert_eq!(m.page, page);
                assert_eq!(m.row, 0);
                assert_eq!(decide_cue(key, 113, &before, &m, false), None);
            }
        }
    }

    #[test]
    fn weapon_summary_card_switch_cues_change_once_per_real_change() {
        use crate::tabs::weapons::{bench, bench_page_global, bench_set_category, bench_summary_weapons};
        let mut m = Menu::fake();
        let rifles = crate::weapons::data::CATEGORIES
            .iter()
            .position(|c| c.name == "Rifles")
            .unwrap();
        bench_set_category(&mut m, rifles);
        m.page = bench_page_global(bench::MODELS);
        m.row = 0;
        m.top = 0;
        let cards = bench_summary_weapons(&m).len();
        assert!(cards >= 3, "expected several rifle cards, got {cards}");

        // Initial open / unchanged press stays silent.
        let opened = m.clone();
        assert_eq!(decide_cue(RIGHT, 113, &opened, &m, false), None);
        assert_eq!(decide_cue(LEFT, 113, &opened, &m, false), None);
        assert_eq!(m.row, 0);

        // Real right switch: one horizontal cycle cue, no repeated/duplicate cue.
        let before = m.clone();
        assert!(!m.press(RIGHT));
        assert_eq!(m.row, 1);
        assert!(before.tabs == m.tabs, "card switch is row selection only");
        assert_eq!(before.row, 0);
        assert_eq!(m.row, 1);
        let cue = decide_cue(RIGHT, 113, &before, &m, false);
        assert_eq!(cue, Some(Cue::Change));
        assert_eq!(cue.and_then(cue_sound), CUE_CHANGE);

        // Real left switch back to the first card also cues exactly once.
        let before = m.clone();
        assert!(!m.press(LEFT));
        assert_eq!(m.row, 0);
        assert_eq!(decide_cue(LEFT, 113, &before, &m, false), Some(Cue::Change));

        // Left wraps from the first card to the last: a real card change.
        let before = m.clone();
        assert!(!m.press(LEFT));
        assert_eq!(m.row, cards - 1);
        assert_eq!(decide_cue(LEFT, 113, &before, &m, false), Some(Cue::Change));
        // Right wraps back to the first card: a real card change.
        let before = m.clone();
        assert!(!m.press(RIGHT));
        assert_eq!(m.row, 0);
        assert_eq!(decide_cue(RIGHT, 113, &before, &m, false), Some(Cue::Change));

        // Non-summary page: Left/Right on a link row is a silent no-op.
        let mut pick = Menu::fake();
        pick.page = bench_page_global(bench::PICK);
        pick.row = 0;
        pick.top = 0;
        let before = pick.clone();
        assert!(!pick.press(RIGHT));
        assert_eq!(pick.row, 0);
        assert_eq!(decide_cue(RIGHT, 113, &before, &pick, false), None);

        // Empty/single-entry boundary: cycling does not change the card -> silent.
        let mut empty = Menu::fake();
        empty.live = true;
        empty.page = bench_page_global(bench::MODELS);
        empty.row = 0;
        empty.top = 0;
        assert!(bench_summary_weapons(&empty).is_empty());
        let before = empty.clone();
        assert!(!empty.press(RIGHT));
        assert_eq!(empty.row, 0);
        assert_eq!(decide_cue(RIGHT, 113, &before, &empty, false), None);
        let before = empty.clone();
        assert!(!empty.press(LEFT));
        assert_eq!(empty.row, 0);
        assert_eq!(decide_cue(LEFT, 113, &before, &empty, false), None);
    }

    #[test]
    fn preset_rename_typing_commit_cancel_and_error_cues() {
        use crate::tabs::settings::presets::{PresetInfo, Rename};
        let mut before = Menu::fake();
        before.tabs.settings.presets = vec![PresetInfo {
            id: 1,
            name: "Preset 1".into(),
            keys: 0,
        }];
        before.tabs.settings.preset_renaming = Some(Rename { id: 1, text: "x".into() });
        // Editing changes the buffer while the editor stays open -> Change.
        // (Live printable-key typing is covered in tabs::settings::presets tests,
        // where the thread-local text-input flag is set.)
        let mut typed = before.clone();
        typed.tabs.settings.preset_renaming = Some(Rename { id: 1, text: "xy".into() });
        assert_eq!(decide_cue(RIGHT, 113, &before, &typed, false), Some(Cue::Change));
        // Cancel ends the edit unchanged -> Back.
        let mut after = before.clone();
        after.tabs.settings.preset_renaming = None;
        assert_eq!(decide_cue(crate::keys::ESC, 113, &before, &after, false), Some(Cue::Back));
        assert_eq!(decide_cue(crate::keys::BACK, 113, &before, &after, false), Some(Cue::Back));
        // Commit with no rename applied -> Error.
        assert_eq!(decide_cue(ENTER, 113, &before, &after, false), Some(Cue::Error));
        // Successful commit -> Confirm.
        after.tabs.settings.presets[0].name = "Renamed".into();
        assert_eq!(decide_cue(ENTER, 113, &before, &after, false), Some(Cue::Confirm));
    }

    #[test]
    fn bound_row_fire_cues_by_target_widget() {
        use crate::core::binds::Input;
        let token = crate::menu::Fav::Row(crate::tabs::player::PLAYER_INVINCIBLE)
            .encode()
            .unwrap();
        let mut m = Menu::fake();
        m.load_binds(vec![(token.clone(), "key:G".into())]);
        m.page = crate::tabs::player::HEALTH_PAGE;
        m.row = 0;
        let before = m.clone();
        assert!(m.fire(Input::Key(b'G' as u32), true));
        assert_eq!(
            decide_bound_cue(&before, &m, true, Input::Key(b'G' as u32)),
            Some(Cue::Toggle)
        );
        assert_eq!(
            decide_bound_cue(&before, &m, false, Input::Key(b'G' as u32)),
            None
        );
        // Mouse side button (VK5 = X1) bound to the same row.
        let mut m2 = Menu::fake();
        m2.load_binds(vec![(token, "key:VK5".into())]);
        m2.page = crate::tabs::player::HEALTH_PAGE;
        m2.row = 0;
        let before = m2.clone();
        assert!(m2.fire(Input::Key(5), true));
        assert_eq!(
            decide_bound_cue(&before, &m2, true, Input::Key(5)),
            Some(Cue::Toggle)
        );
    }
}
