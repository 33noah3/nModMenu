//! Animation playback engine running on the ViceHook script fiber.
//!
//! Uses verified GTA VI build 1.0.2.1 script natives:
//! - `REQUEST_ANIM_DICT` (`0xCDE06B4B579D5D52`, RVA `0x04469DE0`)
//! - `HAS_ANIM_DICT_LOADED` (`0xFF64BF35D8009017`, RVA `0x04469400`)
//! - `DOES_ANIM_DICT_EXIST` (`0xF280EAF2AC80BB34`, RVA `0x04468BB0`)
//! - `REMOVE_ANIM_DICT` (`0xAC5CC2B9B89CEBAF`, RVA `0x04469C50`)
//! - `PLAY_ENTITY_SCRIPTED_ANIM` (`0xB818030E885E113A`, RVA `0x044C15B0`)
//! - `STOP_ANIM_TASK` (`0x2BF15FF56800C95E`, RVA `0x044C41A0`)
//! - `IS_ENTITY_PLAYING_ANIM` (`0x593B6EB7211B62A3`, RVA `0x03C0E3E0`)
//! - `CLEAR_PED_TASKS` (`0xE9500D321E10C3ED`, RVA `0x044BD630`)
//! - `CLEAR_PED_SECONDARY_TASK` (`0x06DF28F8E8931309`, RVA `0x044BD4D0`)
//! - `IS_CONTROL_PRESSED` (`0x6A8DA5B50C5DE432`, RVA `0x04BCF600`)
//! - `GET_CONTROL_NORMAL` (`0xACD84A9C13C36472`, RVA `0x04BCA980`)

use super::catalog::{self, AnimEntry};
use crate::log;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
use windows::{
    Win32::{Foundation::HMODULE, System::LibraryLoader::*},
    core::{PCWSTR, s},
};

type Entity = [u64; 2];

// Verified GTA VI build 1.0.2.1 script native hashes.
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_REQUEST_ANIM_DICT: u64 = 0xCDE0_6B4B_579D_5D52;
const NAT_HAS_ANIM_DICT_LOADED: u64 = 0xFF64_BF35_D800_9017;
const NAT_DOES_ANIM_DICT_EXIST: u64 = 0xF280_EAF2_AC80_BB34;
const NAT_REMOVE_ANIM_DICT: u64 = 0xAC5C_C2B9_B89C_EBAF;
const NAT_PLAY_ENTITY_SCRIPTED_ANIM: u64 = 0xB818_030E_885E_113A;
const NAT_STOP_ANIM_TASK: u64 = 0x2BF1_5FF5_6800_C95E;
const NAT_IS_ENTITY_PLAYING_ANIM: u64 = 0x593B_6EB7_211B_62A3;
const NAT_CLEAR_PED_TASKS: u64 = 0xE950_0D32_1E10_C3ED;
const NAT_CLEAR_PED_SECONDARY_TASK: u64 = 0x06DF_28F8_E893_1309;
const NAT_IS_CONTROL_PRESSED: u64 = 0x6A8D_A5B5_0C5D_E432;
const NAT_GET_CONTROL_NORMAL: u64 = 0xACD8_4A9C_13C3_6472;

// Verified GTA VI INPUT_* joaat hashes (confirmed in game_scarlett_master.exe).
const INPUT_MOVE_LR: u32 = 0x4D8F_B4C1;
const INPUT_MOVE_UD: u32 = 0xFDA8_3190;
const INPUT_MOVE_UP_ONLY: u32 = 0x8FD0_15D8;
const INPUT_MOVE_DOWN_ONLY: u32 = 0xD277_82E3;
const INPUT_MOVE_LEFT_ONLY: u32 = 0x7065_027D;
const INPUT_MOVE_RIGHT_ONLY: u32 = 0xB4E4_65B4;
const INPUT_SPRINT: u32 = 0x8FFC_75D6;
const INPUT_JUMP: u32 = 0xD9D0_E1C0;
const INPUT_ENTER: u32 = 0xCEFD_9220;

// Scripted animation flags verified in CTaskScriptedAnimation (0x044F2930 / 0x04A4E870).
pub const AF_LOOPING: u64 = 1 << 0;
pub const AF_UPPERBODY: u64 = 1 << 4;
pub const AF_ENABLE_PLAYER_CONTROL: u64 = 1 << 5;
pub const TASK_FLAG_SECONDARY: u64 = 1 << 0;

pub const MOVE_AXIS_DEADZONE: f32 = 0.25;
pub const AUTO_STOP_GRACE: Duration = Duration::from_millis(300);
const LOAD_TIMEOUT: Duration = Duration::from_millis(3000);
const PLAY_CHECK_GRACE: Duration = Duration::from_millis(500);
const PLAY_CHECK_INTERVAL: Duration = Duration::from_millis(250);
const BLEND_IN_DELTA: f32 = 2.0;
const BLEND_OUT_DELTA: f32 = -2.0;
const STOP_BLEND_OUT_DELTA: f32 = -4.0;
const NONE_IDX: usize = usize::MAX;

/// Game-side movement input snapshot read from PAD natives.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct MoveInput {
    pub move_lr: f32,
    pub move_ud: f32,
    pub move_key: bool,
    pub sprint: bool,
    pub jump: bool,
    pub enter_vehicle: bool,
}

/// Pure decision function for auto-stopping our animation when the player moves.
///
/// Only stops animations we started (`is_our_anim_playing == true`), never touches
/// Upper Body Only animations (which are intended to play while walking), waits
/// past `AUTO_STOP_GRACE` so trigger key release does not cancel immediately, and
/// ignores input while the menu overlay is open.
pub fn auto_stop_reason(
    stop_when_moving: bool,
    is_our_anim_playing: bool,
    upper_body: bool,
    menu_open: bool,
    elapsed: Duration,
    input: MoveInput,
) -> Option<&'static str> {
    if !stop_when_moving || !is_our_anim_playing || upper_body || menu_open {
        return None;
    }
    if elapsed < AUTO_STOP_GRACE {
        return None;
    }
    if input.move_key
        || (input.move_lr.is_finite() && input.move_lr.abs() > MOVE_AXIS_DEADZONE)
        || (input.move_ud.is_finite() && input.move_ud.abs() > MOVE_AXIS_DEADZONE)
    {
        return Some("move");
    }
    if input.sprint {
        return Some("sprint");
    }
    if input.jump {
        return Some("jump");
    }
    if input.enter_vehicle {
        return Some("enter_vehicle");
    }
    None
}

/// Exact 144-byte (`0x90`) parameter block passed by pointer to
/// `PLAY_ENTITY_SCRIPTED_ANIM` (`0xB818030E885E113A`).
///
/// Field offsets verified against `game_scarlett_master.exe` `0x044F2930`
/// (which advances `rdi = args + 8` and reads `task_flags` at `args + 0x40`)
/// and `CTaskScriptedAnimation` constructor `0x04A4E870`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ScriptedAnimArgs {
    pub header: u64,          // +0x00
    pub dict_hash: u32,       // +0x08 (rdi + 0x00)
    pub clip_hash: u32,       // +0x0C (rdi + 0x04)
    pub phase: f32,           // +0x10 (rdi + 0x08)
    pub rate: f32,            // +0x14 (rdi + 0x0C)
    pub weight: f32,          // +0x18 (rdi + 0x10)
    pub filter_hash: u32,     // +0x1C (rdi + 0x14)
    pub blend_in_delta: f32,  // +0x20 (rdi + 0x18)
    pub blend_out_delta: f32, // +0x24 (rdi + 0x1C)
    pub duration_ms: i32,     // +0x28 (rdi + 0x20)
    pub _pad1: [u32; 2],      // +0x2C (rdi + 0x24)
    pub extra_flags: u32,     // +0x34 (rdi + 0x2C)
    pub anim_flags: u64,      // +0x38 (rdi + 0x30)
    pub task_flags: u64,      // +0x40 (rdi + 0x38)
    pub ik_flags: u64,        // +0x48 (rdi + 0x40)
    pub mover_blend_out: f32, // +0x50 (rdi + 0x48)
    pub _pad2: u32,           // +0x54 (rdi + 0x4C)
    pub _tail: [u64; 7],      // +0x58..0x90 (pos/rot/order, zeroed)
}

impl ScriptedAnimArgs {
    pub fn build(dict_hash: u32, clip_hash: u32, loop_on: bool, upper_body: bool) -> Self {
        let (anim_flags, task_flags) = compute_play_flags(loop_on, upper_body);
        Self {
            header: 0,
            dict_hash,
            clip_hash,
            phase: 0.0,
            rate: 1.0,
            weight: 1.0,
            filter_hash: 0,
            blend_in_delta: BLEND_IN_DELTA,
            blend_out_delta: BLEND_OUT_DELTA,
            duration_ms: -1,
            _pad1: [0; 2],
            extra_flags: 0,
            anim_flags,
            task_flags,
            ik_flags: 0,
            mover_blend_out: BLEND_OUT_DELTA,
            _pad2: 0,
            _tail: [0; 7],
        }
    }
}

pub fn compute_play_flags(loop_on: bool, upper_body: bool) -> (u64, u64) {
    let mut anim_flags = 0u64;
    if loop_on {
        anim_flags |= AF_LOOPING;
    }
    let task_flags = if upper_body {
        anim_flags |= AF_UPPERBODY | AF_ENABLE_PLAYER_CONTROL;
        TASK_FLAG_SECONDARY
    } else {
        0
    };
    (anim_flags, task_flags)
}

struct Api {
    init: unsafe extern "C-unwind" fn(u64),
    push: unsafe extern "C-unwind" fn(u64),
    call: unsafe extern "C-unwind" fn() -> *const u64,
    exists: unsafe extern "C-unwind" fn(u64) -> u8,
}

static API: OnceLock<Api> = OnceLock::new();
static PENDING: Mutex<Option<Command>> = Mutex::new(None);
static RUNTIME: Mutex<Runtime> = Mutex::new(Runtime::new());
static ACTIVE_INDEX: AtomicUsize = AtomicUsize::new(NONE_IDX);
static STOP_WHEN_MOVING: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy, Debug)]
enum Command {
    Play {
        idx: usize,
        loop_on: bool,
        upper_body: bool,
    },
    Stop {
        reason: &'static str,
    },
}

#[derive(Clone, Copy, Debug)]
struct PlayingInfo {
    idx: usize,
    dict_hash: u32,
    clip_hash: u32,
    loop_on: bool,
    upper_body: bool,
    started_at: Instant,
    last_check: Instant,
}

#[derive(Clone, Copy, Debug)]
struct LoadingInfo {
    idx: usize,
    dict_hash: u32,
    clip_hash: u32,
    loop_on: bool,
    upper_body: bool,
    requested_at: Instant,
}

struct Runtime {
    loading: Option<LoadingInfo>,
    playing: Option<PlayingInfo>,
    loaded_dict: Option<u32>,
}

impl Runtime {
    const fn new() -> Self {
        Self {
            loading: None,
            playing: None,
            loaded_dict: None,
        }
    }
}

pub fn request_play(idx: usize, loop_on: bool, upper_body: bool) {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = Some(Command::Play {
            idx,
            loop_on,
            upper_body,
        });
    }
}

pub fn request_stop_with_reason(reason: &'static str) {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = Some(Command::Stop { reason });
    }
}

pub fn set_stop_when_moving(enabled: bool) {
    STOP_WHEN_MOVING.store(enabled, Ordering::Release);
}

pub(super) fn stop_when_moving_enabled() -> bool {
    STOP_WHEN_MOVING.load(Ordering::Acquire)
}

/// Clears animation runtime tracking and releases any held anim dictionary when
/// switching to a ped scenario (the scenario engine clears ped tasks itself).
pub(super) fn clear_state_for_scenario() {
    if let Ok(mut slot) = PENDING.lock() {
        *slot = None;
    }
    ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);
    if let Ok(mut rt) = RUNTIME.try_lock() {
        rt.playing = None;
        if let Some(l) = rt.loading.take()
            && rt.loaded_dict != Some(l.dict_hash)
        {
            let _ = call(NAT_REMOVE_ANIM_DICT, &[l.dict_hash as u64]);
        }
        release_dict(&mut rt, None);
    }
}

pub fn active_index() -> Option<usize> {
    let v = ACTIVE_INDEX.load(Ordering::Acquire);
    (v != NONE_IDX).then_some(v)
}

pub fn available() -> bool {
    API.get().is_some()
        && has(NAT_PLAYER_PED_ID)
        && has(NAT_REQUEST_ANIM_DICT)
        && has(NAT_HAS_ANIM_DICT_LOADED)
        && has(NAT_PLAY_ENTITY_SCRIPTED_ANIM)
}

pub fn init(vh: HMODULE) {
    unsafe {
        macro_rules! export {
            ($name:literal, $ty:ty) => {
                GetProcAddress(vh, s!($name)).map(|f| std::mem::transmute::<_, $ty>(f))
            };
        }
        let (Some(init), Some(push), Some(call), Some(exists)) = (
            export!("nativeInit", unsafe extern "C-unwind" fn(u64)),
            export!("nativePush64", unsafe extern "C-unwind" fn(u64)),
            export!("nativeCall", unsafe extern "C-unwind" fn() -> *const u64),
            export!("nativeExists", unsafe extern "C-unwind" fn(u64) -> u8),
        ) else {
            log("animations: ViceHook native exports unavailable");
            return;
        };
        if API.set(Api { init, push, call, exists }).is_err() {
            return;
        }
        let mut module = HMODULE::default();
        let mut unload_ok = false;
        if let Some(register) = export!(
            "unloadHandlerRegister",
            unsafe extern "C" fn(HMODULE, extern "C" fn())
        ) && GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(unload as *const () as *const u16),
            &mut module,
        )
        .is_ok()
        {
            register(module, unload);
            unload_ok = true;
        }
        let n_req = has(NAT_REQUEST_ANIM_DICT);
        let n_has = has(NAT_HAS_ANIM_DICT_LOADED);
        let n_exist = has(NAT_DOES_ANIM_DICT_EXIST);
        let n_rem = has(NAT_REMOVE_ANIM_DICT);
        let n_play = has(NAT_PLAY_ENTITY_SCRIPTED_ANIM);
        let n_stop = has(NAT_STOP_ANIM_TASK);
        let n_is = has(NAT_IS_ENTITY_PLAYING_ANIM);
        let n_clear = has(NAT_CLEAR_PED_TASKS);
        let n_clear_sec = has(NAT_CLEAR_PED_SECONDARY_TASK);
        let n_ctrl_pressed = has(NAT_IS_CONTROL_PRESSED);
        let n_ctrl_normal = has(NAT_GET_CONTROL_NORMAL);
        log(format!(
            "animations: init catalog={} subs={} req={n_req} has={n_has} exist={n_exist} rem={n_rem} play={n_play} stop={n_stop} is_playing={n_is} clear={n_clear} clear_sec={n_clear_sec} ctrl_pressed={n_ctrl_pressed} ctrl_normal={n_ctrl_normal} unload={unload_ok}",
            catalog::catalog().entries.len(),
            catalog::SUBCATEGORY_COUNT,
        ));
    }
}

extern "C" fn unload() {
    if let Ok(mut rt) = RUNTIME.try_lock() {
        stop_inner(&mut rt, "unload");
    }
}

fn has(h: u64) -> bool {
    API.get().is_some_and(|a| unsafe { (a.exists)(h) != 0 })
}

fn call(h: u64, args: &[u64]) -> Option<Entity> {
    let api = API.get()?;
    if unsafe { (api.exists)(h) == 0 } {
        return None;
    }
    unsafe {
        (api.init)(h);
        for &a in args {
            (api.push)(a);
        }
        let p = (api.call)();
        if p.is_null() {
            return None;
        }
        Some([p.read_unaligned(), p.add(1).read_unaligned()])
    }
}

fn call_bool(h: u64, args: &[u64]) -> Option<bool> {
    Some((call(h, args)?[0] & 0xFF) != 0)
}

fn call_f32(h: u64, args: &[u64]) -> Option<f32> {
    Some(f32::from_bits(call(h, args)?[0] as u32))
}

fn control_pressed(control: u32) -> bool {
    call_bool(NAT_IS_CONTROL_PRESSED, &[0, control as u64]).unwrap_or(false)
}

fn control_normal(control: u32) -> f32 {
    call_f32(NAT_GET_CONTROL_NORMAL, &[0, control as u64]).unwrap_or(0.0)
}

pub(super) fn sample_move_input() -> MoveInput {
    MoveInput {
        move_lr: control_normal(INPUT_MOVE_LR),
        move_ud: control_normal(INPUT_MOVE_UD),
        move_key: control_pressed(INPUT_MOVE_UP_ONLY)
            || control_pressed(INPUT_MOVE_DOWN_ONLY)
            || control_pressed(INPUT_MOVE_LEFT_ONLY)
            || control_pressed(INPUT_MOVE_RIGHT_ONLY),
        sprint: control_pressed(INPUT_SPRINT),
        jump: control_pressed(INPUT_JUMP),
        enter_vehicle: control_pressed(INPUT_ENTER),
    }
}

fn player_ped() -> Option<Entity> {
    let ent = call(NAT_PLAYER_PED_ID, &[])?;
    (ent[0] != 0 || ent[1] != 0).then_some(ent)
}

fn release_dict(rt: &mut Runtime, keep: Option<u32>) {
    if let Some(prev) = rt.loaded_dict
        && keep != Some(prev)
    {
        let _ = call(NAT_REMOVE_ANIM_DICT, &[prev as u64]);
        rt.loaded_dict = None;
    }
}

fn stop_inner(rt: &mut Runtime, reason: &str) {
    let prev_info = rt.playing.take();
    let prev_loading = rt.loading.take();
    ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);

    let (dict_str, clip_str, dict_hash, clip_hash, was_upper) = if let Some(p) = prev_info {
        let e = catalog::catalog().get(p.idx);
        (
            e.map(|e| e.dict.as_str()).unwrap_or("-"),
            e.map(|e| e.clip.as_str()).unwrap_or("-"),
            Some(p.dict_hash),
            Some(p.clip_hash),
            p.upper_body,
        )
    } else if let Some(l) = prev_loading {
        let e = catalog::catalog().get(l.idx);
        (
            e.map(|e| e.dict.as_str()).unwrap_or("-"),
            e.map(|e| e.clip.as_str()).unwrap_or("-"),
            Some(l.dict_hash),
            Some(l.clip_hash),
            l.upper_body,
        )
    } else {
        ("-", "-", None, None, false)
    };

    let mut result = "no_ped";
    if let Some(ped) = player_ped() {
        if let (Some(dh), Some(ch)) = (dict_hash, clip_hash) {
            let _ = call(
                NAT_STOP_ANIM_TASK,
                &[
                    ped[0],
                    ped[1],
                    dh as u64,
                    ch as u64,
                    STOP_BLEND_OUT_DELTA.to_bits() as u64,
                ],
            );
        }
        if was_upper {
            let _ = call(NAT_CLEAR_PED_SECONDARY_TASK, &[ped[0], ped[1]]);
        } else {
            let _ = call(NAT_CLEAR_PED_SECONDARY_TASK, &[ped[0], ped[1]]);
            let _ = call(NAT_CLEAR_PED_TASKS, &[ped[0], ped[1], 1, 0]);
        }
        result = "ok";
    }

    if let Some(l) = prev_loading
        && rt.loaded_dict != Some(l.dict_hash)
    {
        let _ = call(NAT_REMOVE_ANIM_DICT, &[l.dict_hash as u64]);
    }
    release_dict(rt, None);

    log(format!(
        "animations: action=stop reason={reason} dict={dict_str} clip={clip_str} loaded_ms=0 result={result}"
    ));
}

fn start_loading(rt: &mut Runtime, idx: usize, entry: &AnimEntry, loop_on: bool, upper_body: bool) {
    if let Some(old) = rt.loading.take()
        && old.dict_hash != entry.dict_hash
        && rt.loaded_dict != Some(old.dict_hash)
    {
        let _ = call(NAT_REMOVE_ANIM_DICT, &[old.dict_hash as u64]);
    }

    if has(NAT_DOES_ANIM_DICT_EXIST)
        && call_bool(NAT_DOES_ANIM_DICT_EXIST, &[entry.dict_hash as u64]) == Some(false)
    {
        log(format!(
            "animations: action=play dict={} clip={} loop={loop_on} upper={upper_body} loaded_ms=0 result=missing_dict",
            entry.dict, entry.clip
        ));
        return;
    }

    let _ = call(NAT_REQUEST_ANIM_DICT, &[entry.dict_hash as u64]);
    rt.loading = Some(LoadingInfo {
        idx,
        dict_hash: entry.dict_hash,
        clip_hash: entry.clip_hash,
        loop_on,
        upper_body,
        requested_at: Instant::now(),
    });
}

fn finish_play(rt: &mut Runtime, req: LoadingInfo) {
    let Some(entry) = catalog::catalog().get(req.idx) else {
        return;
    };
    let loaded_ms = req.requested_at.elapsed().as_millis();
    let Some(ped) = player_ped() else {
        let _ = call(NAT_REMOVE_ANIM_DICT, &[req.dict_hash as u64]);
        log(format!(
            "animations: action=play dict={} clip={} loop={} upper={} loaded_ms={loaded_ms} result=no_ped",
            entry.dict, entry.clip, req.loop_on, req.upper_body
        ));
        return;
    };

    if super::scenarios::take_was_active_for_animation() {
        let _ = call(NAT_CLEAR_PED_TASKS, &[ped[0], ped[1], 1, 0]);
    }
    if let Some(prev) = rt.playing.take() {
        let _ = call(
            NAT_STOP_ANIM_TASK,
            &[
                ped[0],
                ped[1],
                prev.dict_hash as u64,
                prev.clip_hash as u64,
                STOP_BLEND_OUT_DELTA.to_bits() as u64,
            ],
        );
    }
    release_dict(rt, Some(req.dict_hash));
    rt.loaded_dict = Some(req.dict_hash);

    let args = ScriptedAnimArgs::build(req.dict_hash, req.clip_hash, req.loop_on, req.upper_body);
    let play_ok = call(
        NAT_PLAY_ENTITY_SCRIPTED_ANIM,
        &[ped[0], ped[1], (&args as *const ScriptedAnimArgs) as u64],
    )
    .is_some();

    let playing_now = call_bool(
        NAT_IS_ENTITY_PLAYING_ANIM,
        &[ped[0], ped[1], req.dict_hash as u64, req.clip_hash as u64, 3],
    );

    if play_ok {
        let now = Instant::now();
        rt.playing = Some(PlayingInfo {
            idx: req.idx,
            dict_hash: req.dict_hash,
            clip_hash: req.clip_hash,
            loop_on: req.loop_on,
            upper_body: req.upper_body,
            started_at: now,
            last_check: now,
        });
        ACTIVE_INDEX.store(req.idx, Ordering::Release);
    } else {
        release_dict(rt, None);
        ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);
    }

    let result = if play_ok { "ok" } else { "play_failed" };
    log(format!(
        "animations: action=play dict={} clip={} loop={} upper={} loaded_ms={loaded_ms} playing={playing_now:?} result={result}",
        entry.dict, entry.clip, req.loop_on, req.upper_body
    ));
}

pub fn tick() {
    if API.get().is_none() {
        return;
    }
    let cmd = PENDING.lock().ok().and_then(|mut s| s.take());
    let Ok(mut rt) = RUNTIME.lock() else {
        return;
    };

    if let Some(cmd) = cmd {
        match cmd {
            Command::Stop { reason } => stop_inner(&mut rt, reason),
            Command::Play {
                idx,
                loop_on,
                upper_body,
            } => {
                if let Some(entry) = catalog::catalog().get(idx) {
                    start_loading(&mut rt, idx, entry, loop_on, upper_body);
                }
            }
        }
    }

    // Advance pending dictionary streaming load.
    if let Some(req) = rt.loading {
        if call_bool(NAT_HAS_ANIM_DICT_LOADED, &[req.dict_hash as u64]) == Some(true) {
            rt.loading = None;
            finish_play(&mut rt, req);
        } else if req.requested_at.elapsed() >= LOAD_TIMEOUT {
            rt.loading = None;
            let loaded_ms = req.requested_at.elapsed().as_millis();
            if rt.loaded_dict != Some(req.dict_hash) {
                let _ = call(NAT_REMOVE_ANIM_DICT, &[req.dict_hash as u64]);
            }
            if let Some(entry) = catalog::catalog().get(req.idx) {
                log(format!(
                    "animations: action=play dict={} clip={} loop={} upper={} loaded_ms={loaded_ms} result=timeout",
                    entry.dict, entry.clip, req.loop_on, req.upper_body
                ));
            }
        } else {
            let _ = call(NAT_REQUEST_ANIM_DICT, &[req.dict_hash as u64]);
        }
    }

    // Auto-stop full-body animation when the player moves by game input.
    if let Some(p) = rt.playing {
        let stop_enabled = STOP_WHEN_MOVING.load(Ordering::Acquire);
        let menu_open = crate::hook::OPEN.load(Ordering::Acquire);
        if stop_enabled && !p.upper_body && !menu_open && p.started_at.elapsed() >= AUTO_STOP_GRACE {
            let input = sample_move_input();
            if let Some(reason) = auto_stop_reason(
                stop_enabled,
                true,
                p.upper_body,
                menu_open,
                p.started_at.elapsed(),
                input,
            ) {
                stop_inner(&mut rt, reason);
                return;
            }
        }
    }

    // Release dictionary cleanly once a non-looping clip finishes naturally.
    if let Some(mut p) = rt.playing
        && !p.loop_on
        && p.started_at.elapsed() >= PLAY_CHECK_GRACE
        && p.last_check.elapsed() >= PLAY_CHECK_INTERVAL
    {
        p.last_check = Instant::now();
        rt.playing = Some(p);
        if let Some(ped) = player_ped()
            && call_bool(
                NAT_IS_ENTITY_PLAYING_ANIM,
                &[ped[0], ped[1], p.dict_hash as u64, p.clip_hash as u64, 3],
            ) == Some(false)
        {
            rt.playing = None;
            ACTIVE_INDEX.store(NONE_IDX, Ordering::Release);
            release_dict(&mut rt, None);
        }
    }
}
