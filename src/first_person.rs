//! First Person: the game's own hidden first-person view (build 1.0.2.1).
//!
//! Approach per Kerosene (MIT; orientation only): the game ships a first-person
//! view but exposes no control for it. The camera component (vtable RVA
//! 0x65B7D70) has its per-frame update (slot 5, RVA 0x42240E0) call the
//! view-mode switch (RVA 0xAA00F0) once, at RVA 0x4224457. The component
//! keeps the view mode as 32-bit ints: `+0x98` current mode (0 third person,
//! 2 first person), `+0x9C` previous mode, `+0xA4` one-shot override (-1 none)
//! and `+0xA8` requested mode (-1 none). Writing `+0xA8 = 2` while First Person
//! is on lets the game's own switch do the camera, head hiding, aiming and
//! controls; asking for `0` returns to third person.
//!
//! Safety:
//! - Nothing is read or written until First Person is switched on (or a FOV
//!   slider is set while the game is already in first-person view).
//! - The build stamp, SizeOfImage, service accessor, switch prologue, call
//!   site, FOV focal-read/store bytes and vtable slots are checked against the
//!   file image (`rva` mapped through the PE section table) before anything is
//!   used. The lens FOV override patches only the 5-byte frame-FOV store in
//!   the task FOV slot with a near JMP to a verified trampoline; the original
//!   5 bytes are restored and read back on every inactive transition and on
//!   unload.
//! - The component pointer is found by walking the game's read-only service
//!   registry table with ReadProcessMemory (layout verified from the service
//!   accessor at RVA 0x5073C20, service id 0x2B95EA5E). The pointer is only
//!   accepted when its vtable equals the camera component vtable (RVA
//!   0x65B7D70); it is looked up again when the game replaces it.
//! - All component memory access goes through Read/WriteProcessMemory and
//!   every write is read back. A failed access switches First Person off for
//!   the session and logs the reason.
//! - VODKA and LMB have their own built-in first-person view on F7 (a camera
//!   selector hook that holds the view mode `+0x98` at 2); Kerosene may also
//!   hold `+0xA8 = 2`. If the camera is already in first person while this
//!   module has not requested it, the view is left alone, reported as paused
//!   and only taken over once the other view is released.
//!
//! Turning off (or pausing in Freecam / a vehicle) requests third person,
//! waits for the switch, then puts the game's own `+0xA8` value back. The
//! feature is paused while Freecam is active and, unless "In Vehicles" is on,
//! while the player is in a vehicle (detected on the ViceHook script fiber).
//!
//! First-person FOV: the gameplay camera manager at `[base+0x99FECE8]` (vtable
//! `0x65B6020`, service accessor `0x5073C10`) points at its active camera task
//! from `+0x910`. Normal third-person tasks store a camera profile pointer at
//! `+0x2C0` whose base FOV (degrees) is at `+0x50`. The lens-based first-person
//! tasks (vtables RVA `0x65B5F10` on foot, `0x65B60B0` / `0x63D96D0`
//! first-person/freecam) embed the shared lens subobject (ctor RVA `0x1B448B0`)
//! at `+0x3620` (0x65B5F10) or `+0x4950` (0x65B60B0 / 0x63D96D0); their focal
//! length (mm) is at lens+`0x20` (`task+0x3640` or `task+0x4970`). The lens
//! module update (`0x306B30`) refreshes the focal and clamp bounds from its
//! property bindings every frame before `0x306FD0` recomputes lens+`0x20`, so
//! external writes to those fields were overwritten before the task read them
//! (FOV v2 live failure). Instead v3 hooks the 5-byte frame-FOV store in the
//! task FOV slot with a near JMP to a trampoline: 0x0420C5EB in slot 25
//! (`0x65B5F10` -> RVA `0x420C260`), 0x00FBCED2 in slot 32
//! (`0x65B60B0` -> `0xFBCC20`) and 0x03223178 in slot 32 (`0x63D96D0` ->
//! `0x3222D50`). While enabled the trampoline replaces xmm0 with the smoothed
//! target, executes the original store at task+0x70 and `task+0x74=0.05f`, then
//! jumps back; the game still computes pose/aim math from the untouched lens
//! and copies the frame FOV through its normal frame pipeline. While the camera
//! is actually in first person (`+0x98 == 2`) the worker smoothly drives that
//! FOV and restores the original 5 bytes when pausing, off, or Game (0).
//! Third-person keeps its own untouched FOV.

use std::ffi::{OsString, c_void};
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::FileExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};

use windows::core::w;

// ---------------------------------------------------------------------------
// Verified build 1.0.2.1 facts (checked against the file image before use)
// ---------------------------------------------------------------------------

const IMAGE_SIZE: u32 = 0x0b06_d000;
const BUILD_STAMP: u32 = 0x6af7_83d4;
const MIN_GAME_IMAGE_SIZE: u32 = 0x0abc_e3a0;

/// `mov rcx,rsi; call rel32 -> switch; mov rcx,rsi` starts three bytes before the call.
const RVA_CALL_SIG: usize = 0x0422_4454;
const CALL_SIG: [u8; 11] = [
    0x48, 0x89, 0xF1, 0xE8, 0x94, 0xBC, 0x87, 0xFC, 0x48, 0x89, 0xF1,
];
const RVA_CALL_SITE: usize = 0x0422_4457;
#[cfg(test)]
const ORIG_CALL_REL32: i32 = 0xfc87_bc94u32 as i32;

/// The view-mode switch: `push rsi/rdi/rbx; sub rsp,20h; mov rsi,rcx; mov ecx,[rcx+0A4h]; mov ebx,[rsi+0A8h]`.
const RVA_SWITCH: usize = 0x00aa_00f0;
const SWITCH_SIG: [u8; 22] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x8B, 0x89, 0xA4, 0x00, 0x00, 0x00,
    0x8B, 0x9E, 0xA8, 0x00, 0x00, 0x00,
];
/// `cmp dword [rsi+98h], 2` inside the switch.
const RVA_SWITCH_CMP: usize = 0x00aa_0131;
const SWITCH_CMP_SIG: [u8; 7] = [0x83, 0xBE, 0x98, 0x00, 0x00, 0x00, 0x02];

/// The read-only service accessor that returns the live camera component
/// (no arguments, returns rax = pointer or 0). Verified signature: sub rsp,28h;
/// call presence-check; test al,al; je ...; add rsp,28h; jmp lookup.
const RVA_SERVICE_ACCESSOR: usize = 0x0507_3c20;
const ACCESSOR_SIG: [u8; 27] = [
    0x48, 0x83, 0xEC, 0x28, 0xE8, 0xA7, 0x00, 0x00, 0x00, 0x84, 0xC0, 0x74, 0x09, 0x48, 0x83,
    0xC4, 0x28, 0xE9, 0x0A, 0x00, 0x00, 0x00, 0x31, 0xC0, 0x48, 0x83, 0xC4,
];
/// `cmp dword ptr [r8+r11], 0x2b95ea5e` inside the accessor lookup: the
/// service id of the camera component.
const RVA_ACCESSOR_ID_CMP: usize = 0x0507_3c9c;
const ACCESSOR_ID_SIG: [u8; 8] = [0x43, 0x81, 0x3C, 0x18, 0x5E, 0xEA, 0x95, 0x2B];
/// The registry header the accessor reads: `mov edx,[rip+disp]` (bucket count)
/// and `mov rax,[rip+disp]` (table pointer).
const RVA_LOOKUP_GLOBALS: usize = 0x0507_3c49;
const LOOKUP_GLOBALS_SIG: [u8; 13] = [
    0x8B, 0x15, 0x69, 0x00, 0xB1, 0x05, 0x48, 0x8B, 0x05, 0x6A, 0x00, 0xB1, 0x05,
];
/// `imul rcx,rcx,0x110; add rax,rcx; mov rax,[r9+rax+0x18]; ret`: bucket
/// stride 0x110, value at bucket + slot*0x10 + 0x18.
const RVA_LOOKUP_VALUE: usize = 0x0507_3cc0;
const LOOKUP_VALUE_SIG: [u8; 16] = [
    0x48, 0x69, 0xC9, 0x10, 0x01, 0x00, 0x00, 0x48, 0x01, 0xC8, 0x49, 0x8B, 0x44, 0x01, 0x18, 0xC3,
];
/// Registry globals (`.data` BSS) and layout read by the accessor above.
const RVA_REG_COUNT: usize = 0x0ab8_3cb8;
const RVA_REG_TABLE: usize = 0x0ab8_3cc0;
const REG_SERVICE_ID: u32 = 0x2b95_ea5e;
const REG_TAG: u8 = (REG_SERVICE_ID & 0x7f) as u8;
const REG_HASH_START: u32 = REG_SERVICE_ID >> 7;
const REG_STRIDE: usize = 0x110;
const REG_ENTRIES_OFF: usize = 0x10;
const REG_VALUE_OFF: usize = 0x18;
const REG_SLOTS: usize = 16;

const RVA_VTABLE: usize = 0x065b_7d70;
const RVA_UPDATE: usize = 0x0422_40e0;
const VTABLE_UPDATE_SLOT: usize = 5;

// Camera manager and active task layout (build 1.0.2.1). The gameplay
// camera service object at [base+0x99FECE8] has vtable 0x65B6020; its active
// camera task pointer is at +0x910. The first-person task update calls its
// task vtable slots 24/25 (0x2603C0 -> slot 24, 0xD3C130 -> slot 25) and
// copies the task frame (task+0x20, FOV at task+0x70) into the manager frame.
// For 0x65B5F10 slot 25 (0x420C260) reads lens focal at task+0x3640 and
// converts it to frame FOV via 2*atan(12/f)*180/pi (helper 0xFBCF70). For
// 0x65B60B0/0x63D96D0 slot 32 (0xFBCC20 / 0x3222D50, called from frame copy
// 0x187DEB0) does the same from task+0x4970 and writes task+0x70. The lens
// fields are refreshed by property bindings inside lens update 0x306B30 before
// 0x306FD0 reads them, so v3 hooks the task storage instruction instead of
// writing lens fields. The task update calls the registered kind-1 modules first:
// lens vtable slot 3 (RVA 0x306B30) runs 0x306FD0 (RVA 0x306FD0) and
// recomputes lens+0x20 every frame from the requested value at lens+0xE3C,
// clamped to the focal bounds at lens+0x30 (min) / lens+0x34 (max) and scaled
// by lens+0xE44, then 0x306F60 adds lens+0xE48. Writing lens+0x20 directly is
// therefore overwritten before every read. Driving both bounds
// (min = max = target focal) and zeroing the additive term at lens+0xE48 makes
// the game's own clamp produce the requested focal regardless of the
// per-frame requested/zoom values. The game converts focal with
// 2*atan(12/f)*180/pi (helper RVA 0xFBCF70) and writes the frame FOV (degrees,
// clamped 1..130) at task+0x70 (frame at task+0x20).
const RVA_CAMERA_DIRECTOR_GLOBAL: usize = 0x099f_ece8;
const RVA_CAMERA_DIRECTOR_VTABLE: usize = 0x065b_6020;
const OFF_DIR_ACTIVE_TASK: usize = 0x910;
const OFF_DIR_SECOND_TASK: usize = 0x928;
const OFF_TASK_CONFIG: usize = 0x2c0;
const OFF_CONFIG_FOV: usize = 0x50;
const OFF_TASK_FOCAL_BASE: usize = 0x4970;
const OFF_TASK_FOCAL_GAMEPLAY: usize = 0x3640;
const OFF_TASK_LENS_GAMEPLAY: usize = 0x3620;
const OFF_TASK_LENS_BASE: usize = 0x4950;
const OFF_LENS_FOCAL: usize = 0x20;
const OFF_LENS_BOUNDS_MIN: usize = 0x30;
const OFF_LENS_BOUNDS_MAX: usize = 0x34;
const OFF_LENS_FOCAL_OFFSET: usize = 0xe48;
const OFF_TASK_FRAME_FOV: usize = 0x70;
const RVA_CAMERA_FIRST_PERSON_VTABLE_BASE: usize = 0x065b_60b0;
const RVA_CAMERA_FIRST_PERSON_VTABLE_DERIVED: usize = 0x063d_96d0;
const RVA_CAMERA_FIRST_PERSON_VTABLE_AUX: usize = 0x063d_95c0;
const RVA_CAMERA_FIRST_PERSON_VTABLE_GAMEPLAY: usize = 0x065b_5f10;
const FOV_FOCAL_HALF_SENSOR_MM: f64 = 12.0;

// First-person lens FOV hook (build 1.0.2.1). The lens subobject's focal and
// bounds fields are refreshed every frame by the lens property bindings inside
// the lens update (0x306B30 -> property containers 0x306CC0/0x306E20/0xED5560
// call binding helpers such as 0x300670/0x4F58E00 before 0x306FD0 reads them),
// so writing those fields from another thread is overwritten again before the
// task reads its focal (v2 live failure). Instead v3 hooks the 5-byte frame-FOV
// store instruction in the task's FOV slot with a near JMP to a trampoline in
// a verified near page: the trampoline optionally replaces xmm0 with the
// smoothed target, executes the original store at [rsi+0x70], re-writes
// [rsi+0x74]=0.05f and jumps back to the original code. No other game code is
// changed; the original 5 bytes are restored on every inactive transition and
// on unload.
const RVA_FOV_GP_FN: usize = 0x0420_c260;
const RVA_FOV_BASE_FN: usize = 0x00fb_cc20;
const RVA_FOV_DERIVED_FN: usize = 0x0322_2d50;
const RVA_FOV_GP_FOCAL_READ: usize = 0x0420_c599;
const FOV_GP_FOCAL_READ_SIG: [u8; 8] = [0xC5, 0xFA, 0x10, 0x86, 0x40, 0x36, 0x00, 0x00];
const RVA_FOV_GP_STORE: usize = 0x0420_c5eb;
const RVA_FOV_GP_STORE_RESUME: usize = 0x0420_c5f7;
const FOV_FRAME_STORE_SIG: [u8; 12] = [
    0xC5, 0xFA, 0x11, 0x46, 0x70, 0xC7, 0x46, 0x74, 0xCD, 0xCC, 0x4C, 0x3D,
];
const FOV_STORE_ORIG5: [u8; 5] = [0xC5, 0xFA, 0x11, 0x46, 0x70];
const FOV_STORE_FOLLOW7: [u8; 7] = [0xC7, 0x46, 0x74, 0xCD, 0xCC, 0x4C, 0x3D];
const RVA_FOV_BASE_FOCAL_READ: usize = 0x00fb_cead;
const FOV_BASE_FOCAL_READ_SIG: [u8; 8] = [0xC5, 0xFA, 0x10, 0x86, 0x70, 0x49, 0x00, 0x00];
const RVA_FOV_BASE_STORE: usize = 0x00fb_ced2;
const RVA_FOV_BASE_STORE_RESUME: usize = 0x00fb_cede;
const RVA_FOV_DERIVED_FOCAL_READ: usize = 0x0322_314b;
const FOV_DERIVED_FOCAL_READ_SIG: [u8; 8] = [0xC5, 0xFA, 0x10, 0x86, 0x70, 0x49, 0x00, 0x00];
const RVA_FOV_DERIVED_STORE: usize = 0x0322_3178;
const RVA_FOV_DERIVED_STORE_RESUME: usize = 0x0322_3184;
const FOV_HOOK_GP_SLOT: usize = 25;
const FOV_HOOK_BASE_SLOT: usize = 32;
const FOV_HOOK_PAGE_SIZE: usize = 0x1000;
const FOV_HOOK_TRAMPOLINE_GP_OFF: usize = 0x040;
const FOV_HOOK_TRAMPOLINE_BASE_OFF: usize = 0x080;
const FOV_HOOK_TRAMPOLINE_DERIVED_OFF: usize = 0x0C0;
const FOV_HOOK_TRAMPOLINE_LEN: usize = 55;
const FOV_HOOK_DATA_ENABLED_OFF: usize = 0x00;
const FOV_HOOK_DATA_TARGET_OFF: usize = 0x04;
const FOV_HOOK_DATA_HITS_OFF: usize = 0x08;
const FOV_HOOK_DATA_TASK_OFF: usize = 0x10;
const FOV_HOOK_DATA_ORIG_FRAME_OFF: usize = 0x18;
const OFF_DIR_FRAME_FOV: usize = 0x70;
const OFF_DIR_FINAL_FOV: usize = 0x1d0;
const FOV_APPLY_TOLERANCE_DEG: f32 = 0.05;
const FOV_NOT_APPLIED_TIMEOUT_MS: u64 = 500;
const FOV_HOOK_GRACE_MS: u64 = 250;

// First-person FOV setting (0 = game default, no override).
pub const FOV_MIN: f64 = 40.0;
pub const FOV_MAX: f64 = 100.0;
const FOV_RATE_DEG_PER_S: f64 = 45.0;

const OFF_MODE: usize = 0x98;
const OFF_PREV: usize = 0x9c;
const OFF_OVERRIDE: usize = 0xa4;
const OFF_REQUEST: usize = 0xa8;
const MODE_THIRD: i32 = 0;
const MODE_FIRST: i32 = 2;
const REQUEST_NONE: i32 = -1;

// Script native hashes (GTA VI build 1.0.2.1).
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const NAT_IS_PED_IN_ANY_VEHICLE: u64 = 0xE2DA_35F4_6685_4298;

// ---------------------------------------------------------------------------
// Win32 bindings (self-contained like the other service modules)
// ---------------------------------------------------------------------------

const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;

#[repr(C)]
struct ModuleEntry32W {
    dw_size: u32,
    th32_module_id: u32,
    th32_process_id: u32,
    glblcnt_usage: u32,
    proccnt_usage: u32,
    mod_base_addr: *mut u8,
    mod_base_size: u32,
    h_module: *mut c_void,
    sz_module: [u16; 256],
    sz_exe_path: [u16; 260],
}

#[repr(C)]
struct Mbi {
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

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_FREE: u32 = 0x10000;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_READWRITE: u32 = 0x04;

type ThreadStart = unsafe extern "system" fn(*mut c_void) -> u32;

#[allow(clashing_extern_declarations)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn ReadProcessMemory(
        process: *mut c_void,
        base_address: *const c_void,
        buffer: *mut c_void,
        size: usize,
        bytes_read: *mut usize,
    ) -> i32;
    fn WriteProcessMemory(
        process: isize,
        address: usize,
        data: *const u8,
        size: usize,
        written: *mut usize,
    ) -> i32;
    fn GetTickCount64() -> u64;
    fn GetModuleFileNameW(module: *mut c_void, filename: *mut u16, size: u32) -> u32;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Module32FirstW(snapshot: *mut c_void, entry: *mut ModuleEntry32W) -> i32;
    fn Module32NextW(snapshot: *mut c_void, entry: *mut ModuleEntry32W) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn CreateThread(
        attributes: *mut c_void,
        stack_size: usize,
        start: ThreadStart,
        parameter: *mut c_void,
        flags: u32,
        thread_id: *mut u32,
    ) -> *mut c_void;
    fn VirtualAlloc(address: *mut c_void, size: usize, alloc_type: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(
        address: *mut c_void,
        size: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn VirtualQuery(address: *const c_void, buffer: *mut Mbi, length: usize) -> usize;
    fn FlushInstructionCache(process: *mut c_void, base: *const c_void, size: usize) -> i32;
    fn Sleep(ms: u32);
}

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub in_vehicles: bool,
    pub foot_fov: f32,
    pub vehicle_fov: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            in_vehicles: false,
            foot_fov: 0.0,
            vehicle_fov: 0.0,
        }
    }
}

pub const DEFAULT_INI_CONTENT: &str = "\
[FirstPerson]\r\n\
; First Person configuration — edit and save; read when the game starts or the DLL loads.\r\n\
; Start with the game's own first-person view active (true/false; default false)\r\n\
Enabled = false\r\n\
; Stay in first person while driving or riding (true/false; default false)\r\n\
InVehicles = false\r\n\
; First-person field of view in degrees (40-100, step 1; 0 = game default)\r\n\
FootFov = 0\r\n\
; First-person field of view while driving or riding (40-100, step 1; 0 = game default)\r\n\
VehicleFov = 0\r\n";

/// Clamp a `[FirstPerson]` FOV setting: 0 means "game default" (no override),
/// positive values round to whole degrees inside 40..=100.
pub fn clamp_fov_setting(v: f64) -> Option<f64> {
    if !v.is_finite() {
        return None;
    }
    if v <= 0.0 {
        return Some(0.0);
    }
    Some(v.round().clamp(FOV_MIN, FOV_MAX))
}

fn parse_fov(val: &str) -> Option<f32> {
    let raw = val.trim().parse::<f64>().ok()?;
    clamp_fov_setting(raw).map(|v| v as f32)
}

fn parse_bool(val: &str) -> Option<bool> {
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn strip_inline_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if (b == b';' || b == b'#') && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return s[..i].trim();
        }
    }
    s.trim()
}

/// Pure `[FirstPerson]` parser returning `(Config, warnings)`. Never panics.
pub fn parse_ini(text: &str) -> (Config, Vec<String>) {
    let mut cfg = Config::default();
    let mut warnings = Vec::new();
    let clean = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (idx, raw_line) in clean.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once('=') else {
            warnings.push(format!(
                "line {line_no}: malformed entry '{line}' (expected Key = Value)"
            ));
            continue;
        };
        let key = raw_key.trim();
        let val = strip_inline_comment(raw_val);
        match key.to_ascii_lowercase().as_str() {
            "enabled" => match parse_bool(val) {
                Some(b) => cfg.enabled = b,
                None => warnings.push(format!(
                    "line {line_no}: invalid Enabled '{val}' (expected true/false) — using default (false)"
                )),
            },
            "invehicles" => match parse_bool(val) {
                Some(b) => cfg.in_vehicles = b,
                None => warnings.push(format!(
                    "line {line_no}: invalid InVehicles '{val}' (expected true/false) — using default (false)"
                )),
            },
            "footfov" => match parse_fov(val) {
                Some(v) => cfg.foot_fov = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid FootFov '{val}' (expected 0 for game default or 40-100) - using default (0)"
                )),
            },
            "vehiclefov" => match parse_fov(val) {
                Some(v) => cfg.vehicle_fov = v,
                None => warnings.push(format!(
                    "line {line_no}: invalid VehicleFov '{val}' (expected 0 for game default or 40-100) - using default (0)"
                )),
            },
            _ => warnings.push(format!("line {line_no}: unknown key '{key}' (ignored)")),
        }
    }
    (cfg, warnings)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ViewStatus {
    Off = 0,
    FindingCamera = 1,
    FirstPerson = 2,
    Switching = 3,
    PausedFreecam = 4,
    PausedVehicle = 5,
    PausedOther = 6,
    Unavailable = 7,
}

impl ViewStatus {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::FindingCamera,
            2 => Self::FirstPerson,
            3 => Self::Switching,
            4 => Self::PausedFreecam,
            5 => Self::PausedVehicle,
            6 => Self::PausedOther,
            7 => Self::Unavailable,
            _ => Self::Off,
        }
    }

    /// English source string shown in the Player > First Person status row.
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "View: Off",
            Self::FindingCamera => "View: Finding camera…",
            Self::FirstPerson => "View: First person",
            Self::Switching => "View: Switching…",
            Self::PausedFreecam => "View: Paused (freecam)",
            Self::PausedVehicle => "View: Paused (vehicle)",
            Self::PausedOther => "View: Paused (other first person)",
            Self::Unavailable => "View: Unavailable",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub supported: bool,
    pub faulted: bool,
    pub enabled: bool,
    pub freecam: bool,
    pub in_vehicle: bool,
    pub in_vehicles_setting: bool,
    pub vehicle_detection: bool,
    pub component: bool,
    pub applied: bool,
    pub restoring: bool,
    pub other_active: bool,
    pub mode: i32,
}

/// What the camera should do right now: apply first person or pause for a reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Apply,
    PauseFreecam,
    PauseVehicle,
    Off,
    Unavailable,
}

pub fn pause_plan(
    supported: bool,
    faulted: bool,
    enabled: bool,
    freecam: bool,
    in_vehicle: bool,
    in_vehicles_setting: bool,
) -> Plan {
    if !supported || faulted {
        return Plan::Unavailable;
    }
    if !enabled {
        return Plan::Off;
    }
    if freecam {
        return Plan::PauseFreecam;
    }
    if in_vehicle && !in_vehicles_setting {
        return Plan::PauseVehicle;
    }
    Plan::Apply
}

/// The game's own `+0xA8` value is put back; never put back "first person".
pub fn restore_target(saved_request: i32) -> i32 {
    if saved_request >= 0 && saved_request != MODE_FIRST {
        saved_request
    } else {
        MODE_THIRD
    }
}

/// True when the view is already first person but not because of us: the
/// VODKA/LMB F7 selector hook holds `+0x98` at 2, or another tool (Kerosene)
/// requests `+0xA8 = 2`. We leave that view alone until it is released.
pub fn other_holds_first_person(applied: bool, restoring: bool, mode: i32, request: i32) -> bool {
    !applied && !restoring && (mode == MODE_FIRST || request == MODE_FIRST)
}

/// What the status row should show for the current state.
pub fn classify(s: &Snapshot) -> ViewStatus {
    if !s.supported || s.faulted {
        return ViewStatus::Unavailable;
    }
    if !s.enabled {
        return ViewStatus::Off;
    }
    if s.freecam {
        return ViewStatus::PausedFreecam;
    }
    if s.in_vehicle && !s.in_vehicles_setting {
        return ViewStatus::PausedVehicle;
    }
    if s.applied {
        return if s.mode == MODE_FIRST {
            ViewStatus::FirstPerson
        } else {
            ViewStatus::Switching
        };
    }
    if s.other_active {
        return ViewStatus::PausedOther;
    }
    if s.restoring {
        return ViewStatus::Switching;
    }
    if s.component {
        ViewStatus::Switching
    } else {
        ViewStatus::FindingCamera
    }
}

// -- PE file-image helpers (pure, unit tested) ------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub vaddr: u32,
    pub vsize: u32,
    pub raw_ptr: u32,
    pub raw_size: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeInfo {
    pub timestamp: u32,
    pub size_of_image: u32,
    pub image_base: u64,
    pub sections: Vec<Section>,
}

pub fn parse_pe_headers(header: &[u8]) -> Result<PeInfo, String> {
    if header.len() < 0x100 || &header[0..2] != b"MZ" {
        return Err("not_mz".into());
    }
    let e = u32::from_le_bytes([header[0x3c], header[0x3d], header[0x3e], header[0x3f]]) as usize;
    if e < 0x40 || e + 24 > header.len() || &header[e..e + 4] != b"PE\0\0" {
        return Err("not_pe".into());
    }
    let machine = u16::from_le_bytes([header[e + 4], header[e + 5]]);
    let nsec = u16::from_le_bytes([header[e + 6], header[e + 7]]) as usize;
    let timestamp = u32::from_le_bytes([header[e + 8], header[e + 9], header[e + 10], header[e + 11]]);
    let opt_size = u16::from_le_bytes([header[e + 20], header[e + 21]]) as usize;
    let opt = e + 24;
    if machine != 0x8664 || opt + 16 > header.len() || header[opt] != 0x0b || header[opt + 1] != 0x02 {
        return Err("not_pe32plus_amd64".into());
    }
    let size_of_image = u32::from_le_bytes([header[opt + 0x38], header[opt + 0x39], header[opt + 0x3a], header[opt + 0x3b]]);
    let image_base = u64::from_le_bytes(header[opt + 0x18..opt + 0x20].try_into().map_err(|_| "bad_image_base".to_string())?);
    let sec_at = opt + opt_size;
    let sec_end = sec_at
        .checked_add(nsec.checked_mul(40).ok_or("too_many_sections")?)
        .ok_or("section_overflow")?;
    if nsec == 0 || sec_end > header.len() {
        return Err("section_table_truncated".into());
    }
    let mut sections = Vec::with_capacity(nsec);
    for i in 0..nsec {
        let o = sec_at + i * 40;
        sections.push(Section {
            vsize: u32::from_le_bytes([header[o + 8], header[o + 9], header[o + 10], header[o + 11]]),
            vaddr: u32::from_le_bytes([header[o + 12], header[o + 13], header[o + 14], header[o + 15]]),
            raw_size: u32::from_le_bytes([header[o + 16], header[o + 17], header[o + 18], header[o + 19]]),
            raw_ptr: u32::from_le_bytes([header[o + 20], header[o + 21], header[o + 22], header[o + 23]]),
        });
    }
    Ok(PeInfo {
        timestamp,
        size_of_image,
        image_base,
        sections,
    })
}

pub fn rva_to_file(sections: &[Section], rva: usize, len: usize) -> Option<u64> {
    for s in sections {
        let start = s.vaddr as usize;
        let span = s.vsize.max(s.raw_size) as usize;
        let end = start.checked_add(span)?;
        if rva >= start && rva < end {
            let delta = rva - start;
            let file_off = s.raw_ptr as u64 + delta as u64;
            if delta + len > s.raw_size as usize {
                return None;
            }
            return Some(file_off);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

static ENABLED: AtomicBool = AtomicBool::new(false);
static IN_VEHICLES: AtomicBool = AtomicBool::new(false);
static FOV_FOOT: AtomicU32 = AtomicU32::new(0);
static FOV_VEHICLE: AtomicU32 = AtomicU32::new(0);
static READY: AtomicBool = AtomicBool::new(false);
static FAULTED: AtomicBool = AtomicBool::new(false);
/// 0 = unknown (treated as available), 1 = ViceHook natives ready, 2 = unavailable.
static VEHICLE_STATE: AtomicU8 = AtomicU8::new(0);

static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static IN_VEHICLE: AtomicBool = AtomicBool::new(false);
static STATUS: AtomicU8 = AtomicU8::new(ViewStatus::Off as u8);

static COMP: AtomicUsize = AtomicUsize::new(0);
static APPLIED: AtomicBool = AtomicBool::new(false);
static RESTORING: AtomicBool = AtomicBool::new(false);
static HAVE_SAVED: AtomicBool = AtomicBool::new(false);
static SAVED_REQ: AtomicU32 = AtomicU32::new(REQUEST_NONE as u32);
static RESTORE_DEADLINE: AtomicU64 = AtomicU64::new(0);
static OTHER_ACTIVE: AtomicBool = AtomicBool::new(false);
static WARNED_WAIT: AtomicBool = AtomicBool::new(false);
static VIEW_MODE_COMP: AtomicUsize = AtomicUsize::new(0);

static NATIVES_OK: AtomicBool = AtomicBool::new(false);
static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);
static NAT_FRAME: AtomicU32 = AtomicU32::new(0);

static FOV_HOOK_PAGE: AtomicUsize = AtomicUsize::new(0);
static FOV_PATCHED_SITE: AtomicUsize = AtomicUsize::new(0);

fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

fn set_status(s: ViewStatus) {
    STATUS.store(s as u8, Ordering::Release);
}

pub fn status_label() -> &'static str {
    ViewStatus::from_u8(STATUS.load(Ordering::Acquire)).label()
}

/// True only after the file image verified and no memory fault disabled the feature.
pub fn is_ready() -> bool {
    READY.load(Ordering::Acquire) && !FAULTED.load(Ordering::Acquire)
}

/// True when the game's camera component is currently in first-person view
/// (`+0x98 == 2`) or ModMenu's First Person feature is applied/held. Reads the
/// component through the verified read-only service registry lookup and caches
/// only the pointer; never writes or patches anything. Body Size camera scaling
/// uses this to release the scripted follow camera in first person.
pub fn first_person_view_active(base: usize) -> bool {
    if APPLIED.load(Ordering::Acquire) || OTHER_ACTIVE.load(Ordering::Acquire) {
        return true;
    }
    let cached = VIEW_MODE_COMP.load(Ordering::Acquire);
    let comp = if cached != 0 && is_component(base, cached) {
        cached
    } else {
        let found = lookup_component(base);
        if found != 0 {
            VIEW_MODE_COMP.store(found, Ordering::Release);
        }
        found
    };
    comp != 0 && read_i32(comp + OFF_MODE) == Some(MODE_FIRST)
}

fn bit(on: bool) -> f64 {
    if on { 1.0 } else { 0.0 }
}

fn switch_value(v: f64) -> Option<bool> {
    if v == 0.0 {
        Some(false)
    } else if v == 1.0 {
        Some(true)
    } else {
        None
    }
}

fn fov_setting(bits: u32) -> f64 {
    f32::from_bits(bits) as f64
}

fn fov_label(v: f64) -> String {
    if v <= 0.0 {
        "game".to_string()
    } else {
        format!("{v:.0}")
    }
}

pub fn menu_get(key: &str) -> Option<f64> {
    match key {
        "Enabled" => Some(bit(ENABLED.load(Ordering::Acquire))),
        "InVehicles" => (VEHICLE_STATE.load(Ordering::Acquire) != 2)
            .then(|| bit(IN_VEHICLES.load(Ordering::Acquire))),
        "FootFov" => Some(fov_setting(FOV_FOOT.load(Ordering::Acquire))),
        "VehicleFov" => (VEHICLE_STATE.load(Ordering::Acquire) != 2)
            .then(|| fov_setting(FOV_VEHICLE.load(Ordering::Acquire))),
        "ResetFov" => Some(0.0),
        "Status" => Some(0.0),
        _ => None,
    }
}

fn log_setting(key: &str, on: Option<bool>, result: &str, readback: &str) {
    let value = match on {
        Some(b) => if b { "1" } else { "0" },
        None => "rejected",
    };
    crate::log(format!(
        "first_person: setting {key} value={value} path=ModMenu.ini [FirstPerson] result={result} readback={readback}"
    ));
}

pub fn menu_set(key: &str, value: f64) -> bool {
    if !value.is_finite() {
        return false;
    }
    match key {
        "Enabled" => {
            let Some(on) = switch_value(value) else {
                return false;
            };
            ENABLED.store(on, Ordering::Release);
            log_setting(
                key,
                Some(on),
                "ok",
                &if ENABLED.load(Ordering::Acquire) { "1" } else { "0" },
            );
            true
        }
        "InVehicles" => {
            let Some(on) = switch_value(value) else {
                return false;
            };
            if VEHICLE_STATE.load(Ordering::Acquire) == 2 {
                log_setting(key, None, "unavailable", "vehicle_detection_unavailable");
                return false;
            }
            IN_VEHICLES.store(on, Ordering::Release);
            log_setting(
                key,
                Some(on),
                "ok",
                &if IN_VEHICLES.load(Ordering::Acquire) { "1" } else { "0" },
            );
            true
        }
        "FootFov" | "VehicleFov" => {
            if key == "VehicleFov" && VEHICLE_STATE.load(Ordering::Acquire) == 2 {
                crate::log(format!(
                    "first_person: setting {key} value=rejected path=ModMenu.ini [FirstPerson] result=unavailable readback=vehicle_detection_unavailable"
                ));
                return false;
            }
            let Some(v) = clamp_fov_setting(value) else {
                return false;
            };
            let bits = (v as f32).to_bits();
            let slot = if key == "FootFov" { &FOV_FOOT } else { &FOV_VEHICLE };
            slot.store(bits, Ordering::Release);
            let readback = fov_setting(slot.load(Ordering::Acquire));
            crate::log(format!(
                "first_person: setting {key} value={} path=ModMenu.ini [FirstPerson] result={} readback={}",
                fov_label(v),
                if readback == v { "ok" } else { "readback_mismatch" },
                fov_label(readback),
            ));
            if v == 0.0
                && fov_setting(FOV_FOOT.load(Ordering::Acquire)) <= 0.0
                && fov_setting(FOV_VEHICLE.load(Ordering::Acquire)) <= 0.0
            {
                let _ = fov_restore_now();
            }
            true
        }
        _ => false,
    }
}

/// Reset FOV action: sets both persisted FOV settings back to Game (0) even
/// when vehicle detection is unavailable, and immediately restores any active
/// camera FOV override instead of waiting for the next worker tick.
pub fn reset_fov() -> bool {
    FOV_FOOT.store(0, Ordering::Release);
    FOV_VEHICLE.store(0, Ordering::Release);
    let foot_rb = fov_setting(FOV_FOOT.load(Ordering::Acquire));
    let veh_rb = fov_setting(FOV_VEHICLE.load(Ordering::Acquire));
    crate::log(format!(
        "first_person: setting FootFov value=game path=ModMenu.ini [FirstPerson] result={} readback={}",
        if foot_rb == 0.0 { "ok" } else { "readback_mismatch" },
        fov_label(foot_rb),
    ));
    crate::log(format!(
        "first_person: setting VehicleFov value=game path=ModMenu.ini [FirstPerson] result={} readback={}",
        if veh_rb == 0.0 { "ok" } else { "readback_mismatch" },
        fov_label(veh_rb),
    ));
    let restored = fov_restore_now();
    crate::log(format!(
        "first_person: fov reset foot_fov=game vehicle_fov=game restored={restored} result=ok readback=game"
    ));
    true
}

// ---------------------------------------------------------------------------
// Guarded game-memory helpers
// ---------------------------------------------------------------------------

fn safe_read(addr: usize, out: &mut [u8]) -> bool {
    if addr < 0x1_0000 || addr.checked_add(out.len()).is_none() || out.is_empty() {
        return false;
    }
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut read,
        )
    };
    ok != 0 && read == out.len()
}

fn safe_read_usize(addr: usize) -> Option<usize> {
    if addr < 0x1_0000 || (addr & 3) != 0 {
        return None;
    }
    let mut b = [0u8; 8];
    safe_read(addr, &mut b).then(|| u64::from_le_bytes(b) as usize)
}

fn read_i32(addr: usize) -> Option<i32> {
    if addr < 0x1_0000 || (addr & 3) != 0 {
        return None;
    }
    let mut b = [0u8; 4];
    safe_read(addr, &mut b).then(|| i32::from_le_bytes(b))
}

fn read_u32(addr: usize) -> Option<u32> {
    if addr < 0x1_0000 || (addr & 3) != 0 {
        return None;
    }
    let mut b = [0u8; 4];
    safe_read(addr, &mut b).then(|| u32::from_le_bytes(b))
}

fn read_u64(addr: usize) -> Option<u64> {
    if addr < 0x1_0000 || (addr & 7) != 0 {
        return None;
    }
    let mut b = [0u8; 8];
    safe_read(addr, &mut b).then(|| u64::from_le_bytes(b))
}

fn write_i32(addr: usize, value: i32) -> bool {
    if addr < 0x1_0000 || (addr & 3) != 0 {
        return false;
    }
    let bytes = value.to_le_bytes();
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess() as isize,
            addr,
            bytes.as_ptr(),
            4,
            &mut written,
        )
    };
    ok != 0 && written == 4 && read_i32(addr) == Some(value)
}

fn read_f32(addr: usize) -> Option<f32> {
    read_u32(addr).map(f32::from_bits)
}

fn write_f32(addr: usize, value: f32) -> bool {
    if addr < 0x1_0000 || (addr & 3) != 0 || !value.is_finite() {
        return false;
    }
    let bytes = value.to_le_bytes();
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess() as isize,
            addr,
            bytes.as_ptr(),
            4,
            &mut written,
        )
    };
    ok != 0
        && written == 4
        && read_f32(addr).is_some_and(|rb| rb.to_bits() == value.to_bits())
}

fn is_component(base: usize, comp: usize) -> bool {
    comp >= 0x1_0000
        && comp.checked_add(8).is_some()
        && safe_read_usize(comp) == Some(base.wrapping_add(RVA_VTABLE))
}

/// Finds the live camera component through the game's read-only service
/// registry (the table the no-argument accessor at RVA 0x5073C20 walks) using
/// ReadProcessMemory only. Nothing in the game is executed, patched or
/// redirected; a stale/inconsistent read simply returns 0 and is retried on
/// the next tick. The pointer is accepted only when its vtable equals the
/// camera component vtable (RVA 0x65B7D70).
fn lookup_component(base: usize) -> usize {
    let Some(count) = read_u32(base.wrapping_add(RVA_REG_COUNT)) else {
        return 0;
    };
    if count == 0 {
        return 0;
    }
    let Some(table) = read_u64(base.wrapping_add(RVA_REG_TABLE)).map(|v| v as usize) else {
        return 0;
    };
    if table < 0x1_0000 || (table & 7) != 0 || table >= 0x0000_8000_0000_0000 {
        return 0;
    }
    let mask = count.wrapping_sub(1);
    let probes = (count as usize).min(4096);
    let mut bucket = [0u8; REG_STRIDE];
    for probe in 0..probes {
        let idx = REG_HASH_START.wrapping_add(probe as u32) & mask;
        let Some(offset) = (idx as u64).checked_mul(REG_STRIDE as u64) else {
            return 0;
        };
        let Some(addr) = (table as u64).checked_add(offset).map(|v| v as usize) else {
            return 0;
        };
        if addr < 0x1_0000 || !safe_read(addr, &mut bucket) {
            return 0;
        }
        for slot in 0..REG_SLOTS {
            // Control byte at bucket+slot holds the 7-bit hash tag (id & 0x7f);
            // erased slots carry a different tag and are skipped like the game does.
            if bucket[slot] != REG_TAG {
                continue;
            }
            let off = REG_ENTRIES_OFF + slot * 0x10;
            let key = u32::from_le_bytes([
                bucket[off],
                bucket[off + 1],
                bucket[off + 2],
                bucket[off + 3],
            ]);
            if key != REG_SERVICE_ID {
                continue;
            }
            let voff = REG_VALUE_OFF + slot * 0x10;
            let value = u64::from_le_bytes([
                bucket[voff],
                bucket[voff + 1],
                bucket[voff + 2],
                bucket[voff + 3],
                bucket[voff + 4],
                bucket[voff + 5],
                bucket[voff + 6],
                bucket[voff + 7],
            ]) as usize;
            if value >= 0x1_0000
                && value.checked_add(8).is_some()
                && is_component(base, value)
            {
                return value;
            }
            return 0;
        }
    }
    0
}

fn find_game_module() -> Option<usize> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0) };
    if snap.is_null() || snap == (-1isize as *mut c_void) {
        return None;
    }
    let mut me: ModuleEntry32W = unsafe { std::mem::zeroed() };
    me.dw_size = std::mem::size_of::<ModuleEntry32W>() as u32;
    let mut found = None;
    if unsafe { Module32FirstW(snap, &mut me) } != 0 {
        loop {
            let base = me.mod_base_addr as usize;
            if base != 0
                && me.mod_base_size >= MIN_GAME_IMAGE_SIZE
                && check_mapped_pe(base).is_some()
            {
                found = Some(base);
                break;
            }
            if unsafe { Module32NextW(snap, &mut me) } == 0 {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    found
}

/// Minimal in-memory PE header sanity check of a loaded module (headers only, no code).
fn check_mapped_pe(base: usize) -> Option<()> {
    let mut dos = [0u8; 0x40];
    if !safe_read(base, &mut dos) || &dos[0..2] != b"MZ" {
        return None;
    }
    let e = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]) as usize;
    if e < 0x40 || e > 0x1000 {
        return None;
    }
    let mut nt = [0u8; 0x60];
    if !safe_read(base + e, &mut nt) || &nt[0..4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes([nt[4], nt[5]]);
    let magic = u16::from_le_bytes([nt[0x18], nt[0x19]]);
    let size_of_image = u32::from_le_bytes([nt[0x50], nt[0x51], nt[0x52], nt[0x53]]);
    (machine == 0x8664 && magic == 0x020b && size_of_image >= MIN_GAME_IMAGE_SIZE).then_some(())
}

// ---------------------------------------------------------------------------
// File-image verification
// ---------------------------------------------------------------------------

fn read_file_at(file: &File, off: u64, out: &mut [u8]) -> bool {
    file.seek_read(out, off).ok() == Some(out.len())
}

struct ImageFacts {
    timestamp: u32,
    size_of_image: u32,
}

fn verify_file_image(base: usize) -> Result<ImageFacts, String> {
    let mut path = [0u16; 4096];
    let len = unsafe { GetModuleFileNameW(base as *mut c_void, path.as_mut_ptr(), path.len() as u32) } as usize;
    if len == 0 || len >= path.len() {
        return Err("module_path_unavailable".into());
    }
    let os = OsString::from_wide(&path[..len]);
    let file = File::open(os).map_err(|_| "file_open_failed".to_string())?;
    let mut header = [0u8; 0x1000];
    if !read_file_at(&file, 0, &mut header) {
        return Err("header_read_failed".into());
    }
    let pe = parse_pe_headers(&header).map_err(|e| format!("pe:{e}"))?;
    if pe.timestamp != BUILD_STAMP {
        return Err(format!("build_stamp_mismatch:0x{:08x}", pe.timestamp));
    }
    // Darner and Tequila Native append sections to the game's file; the checks below still pin the build.
    if pe.size_of_image < IMAGE_SIZE {
        return Err(format!("image_size_mismatch:0x{:x}", pe.size_of_image));
    }
    let mut buf = [0u8; 32];
    let mut check = |rva: usize, expected: &[u8], name: &str| -> Result<(), String> {
        let off = rva_to_file(&pe.sections, rva, expected.len())
            .ok_or_else(|| format!("{name}:rva_unmapped"))?;
        if !read_file_at(&file, off, &mut buf[..expected.len()]) {
            return Err(format!("{name}:read_failed"));
        }
        if &buf[..expected.len()] != expected {
            return Err(format!("{name}:bytes_mismatch"));
        }
        Ok(())
    };
    check(RVA_CALL_SIG, &CALL_SIG, "call_site")?;
    check(RVA_SWITCH, &SWITCH_SIG, "view_mode_switch")?;
    check(RVA_SWITCH_CMP, &SWITCH_CMP_SIG, "view_mode_compare")?;
    check(RVA_SERVICE_ACCESSOR, &ACCESSOR_SIG, "service_accessor")?;
    check(RVA_ACCESSOR_ID_CMP, &ACCESSOR_ID_SIG, "service_accessor_id")?;
    check(RVA_LOOKUP_GLOBALS, &LOOKUP_GLOBALS_SIG, "registry_globals")?;
    check(RVA_LOOKUP_VALUE, &LOOKUP_VALUE_SIG, "registry_layout")?;
    // First-person FOV hook dependencies: verified focal reads and frame FOV
    // stores for the three lens task classes (used to validate the task frame
    // layout and the relay assumptions; no game code bytes are patched).
    check(RVA_FOV_GP_FOCAL_READ, &FOV_GP_FOCAL_READ_SIG, "fov_gp_focal_read")?;
    check(RVA_FOV_GP_STORE, &FOV_FRAME_STORE_SIG, "fov_gp_store")?;
    check(RVA_FOV_BASE_FOCAL_READ, &FOV_BASE_FOCAL_READ_SIG, "fov_base_focal_read")?;
    check(RVA_FOV_BASE_STORE, &FOV_FRAME_STORE_SIG, "fov_base_store")?;
    check(RVA_FOV_DERIVED_FOCAL_READ, &FOV_DERIVED_FOCAL_READ_SIG, "fov_derived_focal_read")?;
    check(RVA_FOV_DERIVED_STORE, &FOV_FRAME_STORE_SIG, "fov_derived_store")?;
    // vtable slot 5 points at the camera component's per-frame update.
    let vt_rva = RVA_VTABLE + VTABLE_UPDATE_SLOT * 8;
    let vt_off = rva_to_file(&pe.sections, vt_rva, 8).ok_or("vtable:rva_unmapped".to_string())?;
    let mut slot = [0u8; 8];
    if !read_file_at(&file, vt_off, &mut slot) {
        return Err("vtable:read_failed".into());
    }
    let actual = u64::from_le_bytes(slot);
    let expected = pe.image_base.wrapping_add(RVA_UPDATE as u64);
    if actual != expected {
        return Err(format!(
            "vtable_slot_mismatch:0x{actual:x}:expected:0x{expected:x}"
        ));
    }
    let expect_vtable_slot = |vtable_rva: usize, slot: usize, fn_rva: usize, name: &str| -> Result<(), String> {
        let rva = vtable_rva
            .checked_add(slot.checked_mul(8).ok_or_else(|| format!("{name}:slot_overflow"))?)
            .ok_or_else(|| format!("{name}:slot_overflow"))?;
        let off = rva_to_file(&pe.sections, rva, 8).ok_or_else(|| format!("{name}:rva_unmapped"))?;
        let mut bytes = [0u8; 8];
        if !read_file_at(&file, off, &mut bytes) {
            return Err(format!("{name}:read_failed"));
        }
        let actual = u64::from_le_bytes(bytes);
        let expected = pe.image_base.wrapping_add(fn_rva as u64);
        if actual != expected {
            return Err(format!(
                "{name}:slot_mismatch:0x{actual:x}:expected:0x{expected:x}"
            ));
        }
        Ok(())
    };
    expect_vtable_slot(
        RVA_CAMERA_FIRST_PERSON_VTABLE_GAMEPLAY,
        FOV_HOOK_GP_SLOT,
        RVA_FOV_GP_FN,
        "fov_vtable_gp",
    )?;
    expect_vtable_slot(
        RVA_CAMERA_FIRST_PERSON_VTABLE_BASE,
        FOV_HOOK_BASE_SLOT,
        RVA_FOV_BASE_FN,
        "fov_vtable_base",
    )?;
    expect_vtable_slot(
        RVA_CAMERA_FIRST_PERSON_VTABLE_DERIVED,
        FOV_HOOK_BASE_SLOT,
        RVA_FOV_DERIVED_FN,
        "fov_vtable_derived",
    )?;
    Ok(ImageFacts {
        timestamp: pe.timestamp,
        size_of_image: pe.size_of_image,
    })
}

// ---------------------------------------------------------------------------
// Startup / config / worker
// ---------------------------------------------------------------------------

fn config_path() -> Option<std::path::PathBuf> {
    crate::DIR.get().map(|dir| dir.join("ModMenu.ini"))
}

/// Re-reads `[FirstPerson]` even when Remember Options is OFF (explicit preset load).
pub fn reload() {
    load_config(false);
}

fn load_config(feature_gate: bool) -> Config {
    let Some(ini_path) = config_path() else {
        crate::log("first_person: config path unavailable; using defaults".to_string());
        return Config::default();
    };
    let ensure = if feature_gate {
        crate::ini::ensure_feature_section
    } else {
        crate::ini::ensure_section
    };
    let (cfg, warnings) = match ensure(
        &ini_path,
        "FirstPerson",
        None,
        DEFAULT_INI_CONTENT,
        &[],
    ) {
        Ok((body, source)) => {
            if source == crate::ini::SectionSource::Defaulted {
                crate::log(format!(
                    "first_person: config added default [FirstPerson] to {}",
                    ini_path.display()
                ));
            }
            parse_ini(&body)
        }
        Err(e) => {
            crate::log(format!(
                "first_person: config read failed path={} error={e}; using defaults",
                ini_path.display()
            ));
            (Config::default(), Vec::new())
        }
    };
    for w in &warnings {
        crate::log(format!("first_person: config {w}"));
    }
    ENABLED.store(cfg.enabled, Ordering::Release);
    IN_VEHICLES.store(cfg.in_vehicles, Ordering::Release);
    FOV_FOOT.store(cfg.foot_fov.to_bits(), Ordering::Release);
    FOV_VEHICLE.store(cfg.vehicle_fov.to_bits(), Ordering::Release);
    crate::log(format!(
        "first_person: config loaded path={} Enabled={} InVehicles={} FootFov={} VehicleFov={} result=ok readback=enabled:{} in_vehicles:{} foot_fov:{} vehicle_fov:{}",
        ini_path.display(),
        u8::from(cfg.enabled),
        u8::from(cfg.in_vehicles),
        fov_label(cfg.foot_fov as f64),
        fov_label(cfg.vehicle_fov as f64),
        u8::from(ENABLED.load(Ordering::Acquire)),
        u8::from(IN_VEHICLES.load(Ordering::Acquire)),
        fov_label(fov_setting(FOV_FOOT.load(Ordering::Acquire))),
        fov_label(fov_setting(FOV_VEHICLE.load(Ordering::Acquire))),
    ));
    cfg
}

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

fn host_exe_name() -> String {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return "unknown".into();
    }
    let path = String::from_utf16_lossy(&buf[..len]);
    path.rsplit(['\\', '/']).next().unwrap_or("unknown").to_string()
}

fn resolve_natives() {
    if NATIVES_OK.load(Ordering::Acquire) {
        return;
    }
    let vh = unsafe { GetModuleHandleW(w!("ViceHook.dll").as_ptr()) };
    if vh.is_null() {
        if VEHICLE_STATE.swap(2, Ordering::AcqRel) != 2 {
            crate::log("first_person: In Vehicles unavailable path=ViceHook natives reason=ViceHook.dll_not_loaded result=unavailable".to_string());
        }
        return;
    }
    let init = unsafe { GetProcAddress(vh, c"nativeInit".as_ptr().cast()) } as usize;
    let push = unsafe { GetProcAddress(vh, c"nativePush64".as_ptr().cast()) } as usize;
    let call = unsafe { GetProcAddress(vh, c"nativeCall".as_ptr().cast()) } as usize;
    let exists = unsafe { GetProcAddress(vh, c"nativeExists".as_ptr().cast()) } as usize;
    if init == 0 || push == 0 || call == 0 || exists == 0 {
        if VEHICLE_STATE.swap(2, Ordering::AcqRel) != 2 {
            crate::log("first_person: In Vehicles unavailable path=ViceHook natives reason=missing_exports result=unavailable".to_string());
        }
        return;
    }
    let exists_fn: NativeExistsFn = unsafe { std::mem::transmute(exists) };
    let have_ped = unsafe { exists_fn(NAT_PLAYER_PED_ID) } != 0;
    let have_veh = unsafe { exists_fn(NAT_IS_PED_IN_ANY_VEHICLE) } != 0;
    if !have_ped || !have_veh {
        if VEHICLE_STATE.swap(2, Ordering::AcqRel) != 2 {
            crate::log(format!(
                "first_person: In Vehicles unavailable path=ViceHook natives reason=missing_hash ped={have_ped} in_any_vehicle={have_veh} result=unavailable"
            ));
        }
        return;
    }
    NAT_INIT.store(init, Ordering::Release);
    NAT_PUSH.store(push, Ordering::Release);
    NAT_CALL.store(call, Ordering::Release);
    NAT_EXISTS.store(exists, Ordering::Release);
    NATIVES_OK.store(true, Ordering::Release);
    if VEHICLE_STATE.swap(1, Ordering::AcqRel) != 1 {
        crate::log("first_person: vehicle detection available path=ViceHook natives result=ok readback=PLAYER_PED_ID,IS_PED_IN_ANY_VEHICLE".to_string());
    }
}

fn call_native(hash: u64, args: &[u64]) -> Option<[u64; 2]> {
    let init_addr = NAT_INIT.load(Ordering::Acquire);
    let push_addr = NAT_PUSH.load(Ordering::Acquire);
    let call_addr = NAT_CALL.load(Ordering::Acquire);
    if init_addr == 0 || push_addr == 0 || call_addr == 0 {
        return None;
    }
    let init_fn: NativeInitFn = unsafe { std::mem::transmute(init_addr) };
    let push_fn: NativePush64Fn = unsafe { std::mem::transmute(push_addr) };
    let call_fn: NativeCallFn = unsafe { std::mem::transmute(call_addr) };
    unsafe {
        init_fn(hash);
        for &arg in args {
            push_fn(arg);
        }
        let ret = call_fn();
        if ret.is_null() {
            return None;
        }
        Some([*ret, *ret.add(1)])
    }
}

/// Runs once per game frame inside ViceHook's script fiber. Only refreshes the
/// vehicle flag; the camera state machine runs on this module's worker thread.
pub fn fiber_tick(_base: usize) {
    if !READY.load(Ordering::Acquire) || !NATIVES_OK.load(Ordering::Acquire) {
        return;
    }
    let frame = NAT_FRAME.fetch_add(1, Ordering::Relaxed);
    if frame % 6 != 0 {
        return;
    }
    let in_vehicle = match call_native(NAT_PLAYER_PED_ID, &[]) {
        Some(ped) if ped[0] != 0 => call_native(NAT_IS_PED_IN_ANY_VEHICLE, &[ped[0], ped[1], 0, 0, 0])
            .is_some_and(|r| (r[0] as u8) != 0),
        _ => false,
    };
    IN_VEHICLE.store(in_vehicle, Ordering::Release);
}

pub unsafe fn start(hmodule: *mut c_void) {
    let thread = unsafe {
        CreateThread(
            std::ptr::null_mut(),
            0,
            worker_main,
            hmodule,
            0,
            std::ptr::null_mut(),
        )
    };
    if !thread.is_null() {
        unsafe {
            CloseHandle(thread);
        }
    }
}

unsafe extern "system" fn worker_main(param: *mut c_void) -> u32 {
    let _ = std::panic::catch_unwind(|| startup(param as usize));
    0
}

fn startup(module: usize) {
    crate::init_dir(module);
    let _cfg = load_config(true);

    // Wait up to 60 s for game_scarlett_master.exe to be mapped.
    let mut base = 0usize;
    for _ in 0..3000 {
        if let Some(b) = find_game_module() {
            base = b;
            break;
        }
        unsafe { Sleep(20) };
    }
    if base == 0 {
        set_status(ViewStatus::Unavailable);
        crate::log("first_person: unavailable path=game_module reason=timeout_waiting_for_image result=unavailable".to_string());
        return;
    }
    match verify_file_image(base) {
        Ok(facts) => {
            let stamp = facts.timestamp;
            let size_of_image = facts.size_of_image;
            GAME_BASE.store(base, Ordering::Release);
            READY.store(true, Ordering::Release);
            resolve_natives();
            crate::log(format!(
                "first_person: available path=file_image base=0x{base:x} size=0x{size_of_image:x} stamp=0x{stamp:08x} accessor=0x{:x} switch=0x{:x} vtable=0x{:x} code_patch=none host={} result=ok readback=signatures_ok",
                RVA_SERVICE_ACCESSOR, RVA_SWITCH, RVA_VTABLE, host_exe_name()
            ));
            crate::log(format!(
                "first_person: code_patch path=call_site@0x{RVA_CALL_SITE:x} result=not_used readback=no_game_code_modified (component pointer read through the service registry table verified from accessor 0x{RVA_SERVICE_ACCESSOR:x}; read-only ReadProcessMemory lookup)"
            ));
        }
        Err(reason) => {
            set_status(ViewStatus::Unavailable);
            crate::log(format!(
                "first_person: unavailable path=file_image base=0x{base:x} reason={reason} result=unavailable"
            ));
            return;
        }
    }

    let mut retry = 0u32;
    loop {
        if VEHICLE_STATE.load(Ordering::Acquire) != 1 && retry % 125 == 0 {
            resolve_natives();
        }
        retry = retry.wrapping_add(1);
        engine_tick(base);
        unsafe { Sleep(16) };
    }
}

// ---------------------------------------------------------------------------
// Camera state machine
// ---------------------------------------------------------------------------

fn saved_request() -> i32 {
    SAVED_REQ.load(Ordering::Acquire) as i32
}

fn store_saved(v: i32) {
    SAVED_REQ.store(v as u32, Ordering::Release);
}

fn clear_ownership() {
    APPLIED.store(false, Ordering::Release);
    RESTORING.store(false, Ordering::Release);
    HAVE_SAVED.store(false, Ordering::Release);
    COMP.store(0, Ordering::Release);
}

fn fault(reason: &str) {
    if FAULTED.swap(true, Ordering::AcqRel) {
        return;
    }
    ENABLED.store(false, Ordering::Release);
    APPLIED.store(false, Ordering::Release);
    RESTORING.store(false, Ordering::Release);
    HAVE_SAVED.store(false, Ordering::Release);
    COMP.store(0, Ordering::Release);
    OTHER_ACTIVE.store(false, Ordering::Release);
    set_status(ViewStatus::Unavailable);
    crate::log(format!(
        "first_person: fault path={reason} result=unavailable switched_off_for_session"
    ));
}

fn adopt(base: usize, comp: usize) -> usize {
    let _ = base;
    let old = COMP.swap(comp, Ordering::AcqRel);
    APPLIED.store(false, Ordering::Release);
    RESTORING.store(false, Ordering::Release);
    HAVE_SAVED.store(false, Ordering::Release);
    OTHER_ACTIVE.store(false, Ordering::Release);
    let mode = read_i32(comp + OFF_MODE).unwrap_or(-1);
    let prev = read_i32(comp + OFF_PREV).unwrap_or(-1);
    let ovr = read_i32(comp + OFF_OVERRIDE).unwrap_or(-1);
    let req = read_i32(comp + OFF_REQUEST).unwrap_or(-1);
    if old != 0 && old != comp {
        crate::log(format!(
            "first_person: camera component replaced old=0x{old:x} new=0x{comp:x} path=service_accessor@0x{RVA_SERVICE_ACCESSOR:x} result=found readback=vtable:ok mode={mode} prev={prev} override={ovr} request={req}"
        ));
    } else {
        crate::log(format!(
            "first_person: camera component comp=0x{comp:x} path=service_accessor@0x{RVA_SERVICE_ACCESSOR:x} result=found readback=vtable:ok mode={mode} prev={prev} override={ovr} request={req}"
        ));
    }
    comp
}

/// Returns the live camera component from the game's read-only service
/// accessor; accepts it only while its vtable matches the camera component.
/// Nothing is patched: the accessor is the game's own no-argument registry
/// lookup (same pointer VODKA/LMB's selector hook uses for `+0x98`).
fn component_step(base: usize) -> usize {
    let comp = COMP.load(Ordering::Acquire);
    if comp != 0 && is_component(base, comp) {
        return comp;
    }
    let found = lookup_component(base);
    if found == 0 {
        if !WARNED_WAIT.swap(true, Ordering::AcqRel) {
            crate::log(format!(
                "first_person: camera component path=service_accessor@0x{RVA_SERVICE_ACCESSOR:x} result=not_ready readback=no_valid_component (loading, cutscene or camera not created yet); still waiting"
            ));
        }
        return 0;
    }
    WARNED_WAIT.store(false, Ordering::Release);
    adopt(base, found)
}

fn put_back(base: usize, now: u64, reason: &str) {
    if !APPLIED.swap(false, Ordering::AcqRel) {
        return;
    }
    let comp = COMP.load(Ordering::Acquire);
    if comp == 0 || !is_component(base, comp) {
        HAVE_SAVED.store(false, Ordering::Release);
        RESTORING.store(false, Ordering::Release);
        return;
    }
    let Some(cur) = read_i32(comp + OFF_REQUEST) else {
        fault("read_request");
        return;
    };
    let saved = saved_request();
    if cur != MODE_FIRST {
        // The game changed the request itself: leave it and forget the saved value.
        HAVE_SAVED.store(false, Ordering::Release);
        RESTORING.store(false, Ordering::Release);
        crate::log(format!(
            "first_person: view value=off reason={reason} path=comp+0x{OFF_REQUEST:x} result=left_game_request comp=0x{comp:x} saved={saved} readback=request:{cur}"
        ));
        return;
    }
    let to = restore_target(saved);
    if !write_i32(comp + OFF_REQUEST, to) {
        fault("write_restore_request");
        return;
    }
    let restoring = to != saved;
    RESTORING.store(restoring, Ordering::Release);
    RESTORE_DEADLINE.store(now.saturating_add(2000), Ordering::Release);
    if !restoring {
        HAVE_SAVED.store(false, Ordering::Release);
    }
    crate::log(format!(
        "first_person: view value=off reason={reason} path=comp+0x{OFF_REQUEST:x} result=requested_{} comp=0x{comp:x} saved={saved} request={to} readback=request:{} restoring={restoring}",
        if to == MODE_FIRST { "first" } else { "third" },
        read_i32(comp + OFF_REQUEST).unwrap_or(-1)
    ));
}

fn finish_restore(base: usize, now: u64) {
    if !RESTORING.load(Ordering::Acquire) {
        return;
    }
    let comp = COMP.load(Ordering::Acquire);
    if comp == 0 || !is_component(base, comp) {
        RESTORING.store(false, Ordering::Release);
        HAVE_SAVED.store(false, Ordering::Release);
        return;
    }
    let Some(mode) = read_i32(comp + OFF_MODE) else {
        fault("read_mode");
        return;
    };
    let Some(req) = read_i32(comp + OFF_REQUEST) else {
        fault("read_request");
        return;
    };
    if mode == MODE_FIRST && now < RESTORE_DEADLINE.load(Ordering::Acquire) {
        return;
    }
    let saved = saved_request();
    if req == MODE_THIRD {
        if !write_i32(comp + OFF_REQUEST, saved) {
            fault("write_saved_request");
            return;
        }
        let held = mode == MODE_FIRST;
        crate::log(format!(
            "first_person: view restore path=comp+0x{OFF_REQUEST:x} comp=0x{comp:x} result={} saved={saved} readback=request:{} mode:{mode}",
            if held { "saved_while_view_held_by_other" } else { "ok" },
            read_i32(comp + OFF_REQUEST).unwrap_or(-1)
        ));
    } else {
        crate::log(format!(
            "first_person: view restore path=comp+0x{OFF_REQUEST:x} comp=0x{comp:x} result=request_changed saved={saved} readback=request:{req} mode:{mode}"
        ));
    }
    RESTORING.store(false, Ordering::Release);
    HAVE_SAVED.store(false, Ordering::Release);
}

fn apply_first_person(base: usize) {
    let comp = component_step(base);
    if comp == 0 {
        return;
    }
    let (Some(mode), Some(ovr), Some(req)) = (
        read_i32(comp + OFF_MODE),
        read_i32(comp + OFF_OVERRIDE),
        read_i32(comp + OFF_REQUEST),
    ) else {
        fault("read_camera_fields");
        return;
    };
    let applied = APPLIED.load(Ordering::Acquire);
    if !applied && RESTORING.load(Ordering::Acquire) {
        // Re-enabled while a restore was still waiting for the switch.
        RESTORING.store(false, Ordering::Release);
    }
    if other_holds_first_person(applied, false, mode, req) {
        if !OTHER_ACTIVE.swap(true, Ordering::AcqRel) {
            crate::log(format!(
                "first_person: view value=on path=view_mode_switch@0x{RVA_SWITCH:x} result=paused_other readback=mode:{mode} request:{req} override:{ovr} (another first-person view is holding it, e.g. VODKA/LMB F7 or Kerosene; left alone)"
            ));
        }
        return;
    }
    if OTHER_ACTIVE.swap(false, Ordering::AcqRel) {
        crate::log("first_person: other first-person view released; taking over".to_string());
    }
    if !applied && !HAVE_SAVED.load(Ordering::Acquire) {
        store_saved(req);
        HAVE_SAVED.store(true, Ordering::Release);
    }
    if req != MODE_FIRST {
        if !write_i32(comp + OFF_REQUEST, MODE_FIRST) {
            fault("write_request");
            return;
        }
    }
    APPLIED.store(true, Ordering::Release);
    if !applied {
        let mode_after = read_i32(comp + OFF_MODE).unwrap_or(mode);
        let req_after = read_i32(comp + OFF_REQUEST).unwrap_or(-1);
        crate::log(format!(
            "first_person: view value=on path=comp+0x{OFF_REQUEST:x} comp=0x{comp:x} result=applied saved={} request={MODE_FIRST} readback=request:{req_after} mode:{mode_after} mode_before:{mode} override:{ovr}",
            saved_request()
        ));
    }
}

// ---------------------------------------------------------------------------
// First-person FOV override (task frame-FOV hook + profile fallback)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FovKind {
    ProfileFov,
    LensHook,
    FrameFov,
}

/// Which class-specific FOV source an active camera task uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FovClass {
    LensHook { lens_offset: usize, hook_slot: usize },
    FrameFov,
    ProfileFov,
}

/// Vtable-based class selection (pure, unit tested):
/// - 0x65B5F10: live on-foot first-person gameplay task, lens at +0x3620; its
///   FOV is produced in task vtable slot 25 (RVA 0x420C260), frame FOV +0x70.
/// - 0x65B60B0 / 0x63D96D0: first-person/freecam lens tasks, lens at +0x4950
///   (0x63D96D0 derives from 0x65B60B0 and inherits that layout); their FOV is
///   produced in task vtable slot 32 (0xFBCC20 / 0x3222D50), frame FOV +0x70.
/// - 0x63D95C0: auxiliary camera rig whose frame FOV at +0x70 is written.
/// - all other camera tasks: profile base FOV at [task+0x2C0]+0x50.
fn fov_class_for_vtable(vtable_rva: usize) -> FovClass {
    match vtable_rva {
        RVA_CAMERA_FIRST_PERSON_VTABLE_GAMEPLAY => FovClass::LensHook {
            lens_offset: OFF_TASK_LENS_GAMEPLAY,
            hook_slot: FOV_HOOK_GP_SLOT,
        },
        RVA_CAMERA_FIRST_PERSON_VTABLE_BASE | RVA_CAMERA_FIRST_PERSON_VTABLE_DERIVED => {
            FovClass::LensHook {
                lens_offset: OFF_TASK_LENS_BASE,
                hook_slot: FOV_HOOK_BASE_SLOT,
            }
        }
        RVA_CAMERA_FIRST_PERSON_VTABLE_AUX => FovClass::FrameFov,
        _ => FovClass::ProfileFov,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LensClampOffsets {
    focal: usize,
    bounds_min: usize,
    bounds_max: usize,
    focal_offset: usize,
}

/// Diagnostic field offsets inside a lens task for the shared lens subobject
/// (pure, unit tested). These fields are refreshed every frame by the game's
/// lens property bindings before 0x306FD0 reads the requested focal, so they
/// are logged as raw evidence but are not written by the override.
fn lens_clamp_offsets(lens_offset: usize) -> LensClampOffsets {
    LensClampOffsets {
        focal: lens_offset.wrapping_add(OFF_LENS_FOCAL),
        bounds_min: lens_offset.wrapping_add(OFF_LENS_BOUNDS_MIN),
        bounds_max: lens_offset.wrapping_add(OFF_LENS_BOUNDS_MAX),
        focal_offset: lens_offset.wrapping_add(OFF_LENS_FOCAL_OFFSET),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FovSite {
    vtable_rva: usize,
    slot: usize,
    store_rva: usize,
    resume_rva: usize,
    trampoline_off: usize,
}

const FOV_SITES: [FovSite; 3] = [
    FovSite {
        vtable_rva: RVA_CAMERA_FIRST_PERSON_VTABLE_GAMEPLAY,
        slot: FOV_HOOK_GP_SLOT,
        store_rva: RVA_FOV_GP_STORE,
        resume_rva: RVA_FOV_GP_STORE_RESUME,
        trampoline_off: FOV_HOOK_TRAMPOLINE_GP_OFF,
    },
    FovSite {
        vtable_rva: RVA_CAMERA_FIRST_PERSON_VTABLE_BASE,
        slot: FOV_HOOK_BASE_SLOT,
        store_rva: RVA_FOV_BASE_STORE,
        resume_rva: RVA_FOV_BASE_STORE_RESUME,
        trampoline_off: FOV_HOOK_TRAMPOLINE_BASE_OFF,
    },
    FovSite {
        vtable_rva: RVA_CAMERA_FIRST_PERSON_VTABLE_DERIVED,
        slot: FOV_HOOK_BASE_SLOT,
        store_rva: RVA_FOV_DERIVED_STORE,
        resume_rva: RVA_FOV_DERIVED_STORE_RESUME,
        trampoline_off: FOV_HOOK_TRAMPOLINE_DERIVED_OFF,
    },
];

fn fov_site_for_vtable(vtable_rva: usize) -> Option<FovSite> {
    FOV_SITES
        .iter()
        .copied()
        .find(|site| site.vtable_rva == vtable_rva)
}

fn fov_hook_original_fn_rva(vtable_rva: usize) -> Option<usize> {
    match vtable_rva {
        RVA_CAMERA_FIRST_PERSON_VTABLE_GAMEPLAY => Some(RVA_FOV_GP_FN),
        RVA_CAMERA_FIRST_PERSON_VTABLE_BASE => Some(RVA_FOV_BASE_FN),
        RVA_CAMERA_FIRST_PERSON_VTABLE_DERIVED => Some(RVA_FOV_DERIVED_FN),
        _ => None,
    }
}

fn rel32(from_end: usize, to: usize) -> Option<[u8; 4]> {
    let diff = to as i64 - from_end as i64;
    i32::try_from(diff).ok().map(i32::to_le_bytes)
}

/// 5-byte near JMP (E9 rel32) to the near trampoline page (pure, tested).
fn near_jmp_bytes(site: usize, target: usize) -> Option<[u8; 5]> {
    let rel = rel32(site.checked_add(5)?, target)?;
    let mut out = [0u8; 5];
    out[0] = 0xE9;
    out[1..5].copy_from_slice(&rel);
    Some(out)
}

/// Restore bookkeeping (pure, tested): only restore the site this entry
/// actually patched, and only when a patch is currently recorded.
fn patch_restore_needed(patched_site: usize, entry_site: usize) -> bool {
    patched_site != 0 && patched_site == entry_site
}

fn frame_baseline_or_none(frame: f32) -> Option<f32> {
    (frame.is_finite() && (1.0..=130.0).contains(&frame)).then_some(frame)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HookHoldDecision {
    Active,
    HoldGrace,
    Restore,
}

/// Pure lifecycle policy (unit tested): a transient loss of the first-person
/// active flag (scope/aim camera-mode transitions, lens FOV changes) must not
/// tear down the installed store hook. Only an explicit Game(0)/Reset target
/// or sustained inactivity beyond the grace window restores the site.
fn hook_hold_decision(
    active: bool,
    target_is_game: bool,
    entries_present: bool,
    inactive_elapsed_ms: u64,
) -> HookHoldDecision {
    if target_is_game {
        return HookHoldDecision::Restore;
    }
    if active {
        return HookHoldDecision::Active;
    }
    if entries_present && inactive_elapsed_ms < FOV_HOOK_GRACE_MS {
        HookHoldDecision::HoldGrace
    } else {
        HookHoldDecision::Restore
    }
}

/// Applied detection (pure, unit tested): the patch must actually be installed
/// and the trampoline must have executed at least once for this target, and
/// the task's live frame FOV (+0x70) must match the requested target within a
/// tight tolerance. A frame FOV that stays at the ~54 degree game default for
/// a requested 40/85 degree target is NOT applied.
fn fov_apply_matches(
    target_fov: f32,
    frame_fov: f32,
    patch_installed: bool,
    hook_hit: bool,
) -> bool {
    patch_installed
        && hook_hit
        && target_fov.is_finite()
        && frame_fov.is_finite()
        && (frame_fov - target_fov).abs() <= FOV_APPLY_TOLERANCE_DEG
}

/// Emits the position-independent-in-place trampoline for a frame-FOV store
/// hook. On entry rsi is the camera task and xmm0 is the game-computed
/// frame FOV in degrees. When the shared active flag is 1 it records the
/// original xmm0, task pointer and hit counter, loads the smoothed target into
/// xmm0, then executes the original [rsi+0x70] = xmm0, the original
/// [rsi+0x74] = 0.05f, and jumps back to the instruction after that store.
/// No GPR or stack is clobbered; only flags and xmm0 (intended) change.
fn emit_fov_store_trampoline(
    tramp_addr: usize,
    data_addr: usize,
    resume_addr: usize,
) -> Option<Vec<u8>> {
    let mut b = Vec::with_capacity(FOV_HOOK_TRAMPOLINE_LEN);
    // cmp dword ptr [rip+active], 1
    b.extend_from_slice(&[0x83, 0x3D]);
    b.extend_from_slice(&rel32(tramp_addr + 7, data_addr + FOV_HOOK_DATA_ENABLED_OFF)?);
    b.push(0x01);
    // jne skip (active block is 29 bytes)
    b.extend_from_slice(&[0x75, 0x1D]);
    // vmovss dword ptr [rip+orig_frame], xmm0
    b.extend_from_slice(&[0xC5, 0xFA, 0x11, 0x05]);
    b.extend_from_slice(&rel32(tramp_addr + 17, data_addr + FOV_HOOK_DATA_ORIG_FRAME_OFF)?);
    // mov qword ptr [rip+last_task], rsi
    b.extend_from_slice(&[0x48, 0x89, 0x35]);
    b.extend_from_slice(&rel32(tramp_addr + 24, data_addr + FOV_HOOK_DATA_TASK_OFF)?);
    // inc dword ptr [rip+hits]
    b.extend_from_slice(&[0xFF, 0x05]);
    b.extend_from_slice(&rel32(tramp_addr + 30, data_addr + FOV_HOOK_DATA_HITS_OFF)?);
    // vmovss xmm0, dword ptr [rip+target_fov]
    b.extend_from_slice(&[0xC5, 0xFA, 0x10, 0x05]);
    b.extend_from_slice(&rel32(tramp_addr + 38, data_addr + FOV_HOOK_DATA_TARGET_OFF)?);
    // skip: original store at [rsi+0x70] and the following [rsi+0x74] = 0.05f
    b.extend_from_slice(&[0xC5, 0xFA, 0x11, 0x46, 0x70]);
    b.extend_from_slice(&[0xC7, 0x46, 0x74, 0xCD, 0xCC, 0x4C, 0x3D]);
    // jmp rel32 resume
    b.push(0xE9);
    b.extend_from_slice(&rel32(tramp_addr + 55, resume_addr)?);
    debug_assert_eq!(b.len(), FOV_HOOK_TRAMPOLINE_LEN);
    Some(b)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct FovTarget {
    kind: FovKind,
    task: usize,
    task_vtable: usize,
    vtable_rva: usize,
    field: usize,
    max_field: usize,
    add_field: usize,
    focal_field: usize,
    profile: usize,
    hook_slot: usize,
    site_rva: usize,
    resume_rva: usize,
    trampoline: usize,
    baseline_frame_fov: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct FovEntry {
    kind: FovKind,
    task: usize,
    task_vtable: usize,
    vtable_rva: usize,
    field: usize,
    max_field: usize,
    add_field: usize,
    focal_field: usize,
    original: f32,
    original_max: f32,
    original_add: f32,
    written: f32,
    written_max: f32,
    written_add: f32,
    hook_slot: usize,
    site_rva: usize,
    resume_rva: usize,
    trampoline: usize,
    patch_installed: bool,
}

struct FovRuntime {
    entries: Vec<FovEntry>,
    active_key: Option<(FovKind, usize, usize)>,
    smoothed: f32,
    have_smoothed: bool,
    last_tick_ms: u64,
    settled_ms: u64,
    settled_bits: u32,
    last_target_bits: u32,
    apply_hits_base: u32,
    inactive_since_ms: u64,
    logged_grace: Option<usize>,
    logged_apply: Option<(usize, u32, FovKind)>,
    logged_not_applied: Option<(usize, u32)>,
    logged_failure: Option<(&'static str, u32)>,
    logged_restore_failure: Option<(&'static str, usize)>,
    logged_probe: Option<(usize, usize)>,
    logged_hook_install: Option<(usize, usize, usize)>,
}

impl FovRuntime {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
            active_key: None,
            smoothed: 0.0,
            have_smoothed: false,
            last_tick_ms: 0,
            settled_ms: 0,
            settled_bits: 0,
            last_target_bits: 0,
            apply_hits_base: 0,
            inactive_since_ms: 0,
            logged_grace: None,
            logged_apply: None,
            logged_not_applied: None,
            logged_failure: None,
            logged_restore_failure: None,
            logged_probe: None,
            logged_hook_install: None,
        }
    }

    fn clear_transient(&mut self) {
        self.active_key = None;
        self.have_smoothed = false;
        self.smoothed = 0.0;
        self.last_tick_ms = 0;
        self.settled_ms = 0;
        self.settled_bits = 0;
        self.last_target_bits = 0;
        self.apply_hits_base = 0;
        self.inactive_since_ms = 0;
        self.logged_grace = None;
        self.logged_apply = None;
        self.logged_probe = None;
        self.logged_not_applied = None;
        self.logged_hook_install = None;
    }
}

static FOV_RUNTIME: Mutex<FovRuntime> = Mutex::new(FovRuntime::new());

fn step_fov_smooth(current: f32, target: f32, dt_ms: u64) -> f32 {
    let dt = (dt_ms as f64 / 1000.0).clamp(0.0, 0.1);
    let max_step = (FOV_RATE_DEG_PER_S * dt) as f32;
    let diff = target - current;
    if diff.abs() <= max_step {
        target
    } else {
        current + diff.signum() * max_step
    }
}

/// The game's first-person/freecam camera converts its lens focal length (mm)
/// at `lens+0x20` (`task+0x3640` or `task+0x4970`) to vertical FOV degrees with
/// the helper at RVA `0xFBCF70`: `2*atan(12 / focal) * 180/pi`, clamped to
/// 1..130 (45 degrees for ~0).
pub fn fov_from_focal_mm(focal: f32) -> f32 {
    if !focal.is_finite() {
        return f32::NAN;
    }
    if focal.abs() <= 1.0e-6 {
        return 45.0;
    }
    let deg = (FOV_FOCAL_HALF_SENSOR_MM / focal as f64).atan() * (2.0 * 180.0 / std::f64::consts::PI);
    deg.clamp(1.0, 130.0) as f32
}

/// Inverse of [`fov_from_focal_mm`] for a FOV in the game's 1..130 range.
pub fn focal_mm_from_fov(fov_deg: f32) -> Option<f32> {
    if !fov_deg.is_finite() || !(1.0..=130.0).contains(&fov_deg) {
        return None;
    }
    let half = (fov_deg as f64 * 0.5).to_radians();
    let t = half.tan();
    if !t.is_finite() || t <= 0.0 {
        return None;
    }
    let focal = FOV_FOCAL_HALF_SENSOR_MM / t;
    (focal.is_finite() && focal > 0.0).then_some(focal as f32)
}

fn valid_fov_ptr(p: usize, align: usize) -> bool {
    p >= 0x1_0000 && p < 0x0000_8000_0000_0000 && (p & (align - 1)) == 0
}

fn fmt_f32_at(addr: usize) -> String {
    match read_u32(addr) {
        Some(bits) => format!("0x{bits:08x}({:.3})", f32::from_bits(bits) as f64),
        None => "unreadable".to_string(),
    }
}

fn fmt_vtable_rva(base: usize, vtable: usize) -> String {
    if vtable >= base && vtable < base.wrapping_add(IMAGE_SIZE as usize) {
        format!("rva=0x{:x}", vtable - base)
    } else {
        "outside_image".to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct HookDiag {
    enabled: i32,
    target_fov: f32,
    hits: u32,
    task: usize,
    orig_frame: f32,
}

fn fov_hook_page() -> Option<usize> {
    let page = FOV_HOOK_PAGE.load(Ordering::Acquire);
    (page != 0).then_some(page)
}

fn hook_diag() -> Option<HookDiag> {
    let data = fov_hook_page()?;
    Some(HookDiag {
        enabled: read_i32(data.wrapping_add(FOV_HOOK_DATA_ENABLED_OFF)).unwrap_or(-1),
        target_fov: read_f32(data.wrapping_add(FOV_HOOK_DATA_TARGET_OFF)).unwrap_or(f32::NAN),
        hits: read_u32(data.wrapping_add(FOV_HOOK_DATA_HITS_OFF)).unwrap_or(0),
        task: read_u64(data.wrapping_add(FOV_HOOK_DATA_TASK_OFF)).unwrap_or(0) as usize,
        orig_frame: read_f32(data.wrapping_add(FOV_HOOK_DATA_ORIG_FRAME_OFF)).unwrap_or(f32::NAN),
    })
}

fn hook_diag_string() -> String {
    let patched = FOV_PATCHED_SITE.load(Ordering::Acquire);
    match hook_diag() {
        Some(d) => format!(
            "hook_enabled={} hook_target={:.2} hook_hits={} hook_task=0x{:x} hook_orig_frame={:.2} hook_site_rva=0x{patched:x}",
            d.enabled, d.target_fov as f64, d.hits, d.task, d.orig_frame as f64
        ),
        None => format!("hook_enabled=-1 hook_target=0.00 hook_hits=0 hook_task=0x0 hook_orig_frame=nan hook_site_rva=0x{patched:x}"),
    }
}

fn hook_hits() -> u32 {
    hook_diag().map(|d| d.hits).unwrap_or(0)
}

fn hook_set_enabled(enabled: bool) -> bool {
    let Some(data) = fov_hook_page() else {
        return false;
    };
    write_i32(
        data.wrapping_add(FOV_HOOK_DATA_ENABLED_OFF),
        i32::from(enabled),
    )
}

fn hook_set_target(target_fov: f32) -> bool {
    let Some(data) = fov_hook_page() else {
        return false;
    };
    write_f32(data.wrapping_add(FOV_HOOK_DATA_TARGET_OFF), target_fov)
}

fn final_fov_1d0() -> Option<f32> {
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    let dir = read_u64(base.wrapping_add(RVA_CAMERA_DIRECTOR_GLOBAL))? as usize;
    if !valid_fov_ptr(dir, 8) {
        return None;
    }
    read_f32(dir.wrapping_add(OFF_DIR_FINAL_FOV))
}

fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut c_void> {
    const GRANULARITY: usize = 0x10000;
    const MAX_DIST: usize = 0x7000_0000;
    let try_range = |start: usize, end: usize| -> Option<*mut c_void> {
        let mut cur = (start.saturating_add(GRANULARITY - 1)) & !(GRANULARITY - 1);
        while cur < end {
            let mut mbi: Mbi = unsafe { std::mem::zeroed() };
            let got = unsafe {
                VirtualQuery(
                    cur as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<Mbi>(),
                )
            };
            if got == 0 || mbi.region_size == 0 {
                break;
            }
            let region_end = (mbi.base_address as usize).saturating_add(mbi.region_size);
            if mbi.state == MEM_FREE {
                let candidate = (cur.saturating_add(GRANULARITY - 1)) & !(GRANULARITY - 1);
                if candidate.saturating_add(FOV_HOOK_PAGE_SIZE) <= region_end && candidate < end {
                    let p = unsafe {
                        VirtualAlloc(
                            candidate as *mut c_void,
                            FOV_HOOK_PAGE_SIZE,
                            MEM_COMMIT | MEM_RESERVE,
                            PAGE_READWRITE,
                        )
                    };
                    if !p.is_null() {
                        return Some(p);
                    }
                }
            }
            cur = (region_end.saturating_add(GRANULARITY - 1)) & !(GRANULARITY - 1);
            if cur <= mbi.base_address as usize {
                break;
            }
        }
        None
    };
    try_range(
        near_base.saturating_add(image_size),
        near_base.saturating_add(MAX_DIST),
    )
    .or_else(|| {
        try_range(
            near_base.saturating_sub(MAX_DIST).max(0x1000_0000),
            near_base.saturating_sub(GRANULARITY),
        )
    })
}

fn ensure_fov_hook_page(base: usize) -> Result<usize, &'static str> {
    if let Some(page) = fov_hook_page() {
        return Ok(page);
    }
    let Some(page_ptr) = alloc_near_page(base, IMAGE_SIZE as usize) else {
        return Err("hook_page_alloc_failed");
    };
    let page = page_ptr as usize;
    let mut bytes = vec![0u8; FOV_HOOK_PAGE_SIZE];
    for site in FOV_SITES {
        let tramp = page.wrapping_add(site.trampoline_off);
        let Some(code) = emit_fov_store_trampoline(
            tramp,
            page,
            base.wrapping_add(site.resume_rva),
        ) else {
            return Err("hook_trampoline_jmp_range");
        };
        let end = site
            .trampoline_off
            .checked_add(code.len())
            .ok_or("hook_layout_overflow")?;
        let dst = bytes
            .get_mut(site.trampoline_off..end)
            .ok_or("hook_layout_overflow")?;
        dst.copy_from_slice(&code);
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), page_ptr as *mut u8, bytes.len());
    }
    let mut old_protect = 0u32;
    if unsafe {
        VirtualProtect(
            page_ptr,
            FOV_HOOK_PAGE_SIZE,
            PAGE_EXECUTE_READWRITE,
            &mut old_protect,
        )
    } == 0
    {
        return Err("hook_page_rwx_failed");
    }
    unsafe {
        FlushInstructionCache(
            GetCurrentProcess(),
            page_ptr as *const c_void,
            FOV_HOOK_PAGE_SIZE,
        );
    }
    FOV_HOOK_PAGE.store(page, Ordering::Release);
    crate::log(format!(
        "first_person: fov hook path=store5@0x{RVA_FOV_GP_STORE:x}/0x{RVA_FOV_BASE_STORE:x}/0x{RVA_FOV_DERIVED_STORE:x} page=0x{page:x} data=0x{page:x} trampolines=0x{:x}/0x{:x}/0x{:x} result=ready readback=rx_rw_verified",
        page.wrapping_add(FOV_HOOK_TRAMPOLINE_GP_OFF),
        page.wrapping_add(FOV_HOOK_TRAMPOLINE_BASE_OFF),
        page.wrapping_add(FOV_HOOK_TRAMPOLINE_DERIVED_OFF),
    ));
    Ok(page)
}

fn fov_patch_install(base: usize, site_rva: usize) -> Result<(), &'static str> {
    let Some(page) = fov_hook_page() else {
        return Err("hook_page_unavailable");
    };
    let Some(site) = FOV_SITES.iter().find(|site| site.store_rva == site_rva) else {
        return Err("hook_site_unknown");
    };
    let site_addr = base.wrapping_add(site.store_rva);
    let tramp = page.wrapping_add(site.trampoline_off);
    let mut live = [0u8; 12];
    if !safe_read(site_addr, &mut live) {
        return Err("site_unreadable");
    }
    if live[..5] != FOV_STORE_ORIG5 || live[5..12] != FOV_STORE_FOLLOW7 {
        return Err("site_bytes_mismatch");
    }
    let Some(jmp) = near_jmp_bytes(site_addr, tramp) else {
        return Err("tramp_out_of_range");
    };
    let mut old_protect = 0u32;
    if unsafe {
        VirtualProtect(
            site_addr as *mut c_void,
            5,
            PAGE_EXECUTE_READWRITE,
            &mut old_protect,
        )
    } == 0
    {
        return Err("site_rwx_failed");
    }
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess() as isize,
            site_addr,
            jmp.as_ptr(),
            5,
            &mut written,
        )
    };
    let mut ignored = 0u32;
    let _ = unsafe {
        VirtualProtect(
            site_addr as *mut c_void,
            5,
            old_protect,
            &mut ignored,
        )
    };
    unsafe {
        FlushInstructionCache(GetCurrentProcess(), site_addr as *const c_void, 5);
    }
    if ok == 0 || written != 5 {
        return Err("site_write_failed");
    }
    let mut readback = [0u8; 5];
    if !safe_read(site_addr, &mut readback) || readback != jmp {
        return Err("site_readback_mismatch");
    }
    FOV_PATCHED_SITE.store(site_rva, Ordering::Release);
    Ok(())
}

fn fov_patch_restore(site_rva: usize) -> Result<(), &'static str> {
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return Err("game_base_unavailable");
    }
    let Some(page) = fov_hook_page() else {
        return Err("hook_page_unavailable");
    };
    let Some(site) = FOV_SITES.iter().find(|site| site.store_rva == site_rva) else {
        return Err("hook_site_unknown");
    };
    let site_addr = base.wrapping_add(site_rva);
    let tramp = page.wrapping_add(site.trampoline_off);
    let Some(expected_jmp) = near_jmp_bytes(site_addr, tramp) else {
        return Err("tramp_out_of_range");
    };
    let mut current = [0u8; 5];
    if !safe_read(site_addr, &mut current) {
        return Err("site_unreadable");
    }
    if current == FOV_STORE_ORIG5 {
        FOV_PATCHED_SITE.store(0, Ordering::Release);
        return Ok(());
    }
    if current != expected_jmp {
        return Err("site_not_our_patch");
    }
    let mut old_protect = 0u32;
    if unsafe {
        VirtualProtect(
            site_addr as *mut c_void,
            5,
            PAGE_EXECUTE_READWRITE,
            &mut old_protect,
        )
    } == 0
    {
        return Err("site_rwx_failed");
    }
    let mut written = 0usize;
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess() as isize,
            site_addr,
            FOV_STORE_ORIG5.as_ptr(),
            5,
            &mut written,
        )
    };
    let mut ignored = 0u32;
    let _ = unsafe {
        VirtualProtect(
            site_addr as *mut c_void,
            5,
            old_protect,
            &mut ignored,
        )
    };
    unsafe {
        FlushInstructionCache(GetCurrentProcess(), site_addr as *const c_void, 5);
    }
    if ok == 0 || written != 5 {
        return Err("site_restore_write_failed");
    }
    let mut readback = [0u8; 5];
    if !safe_read(site_addr, &mut readback) || readback != FOV_STORE_ORIG5 {
        return Err("site_restore_readback_mismatch");
    }
    FOV_PATCHED_SITE.store(0, Ordering::Release);
    Ok(())
}

/// Raw candidate values for honest, rate-limited diagnosis of the live camera
/// task without attaching to or modifying any game state.
fn fov_probe(base: usize) -> String {
    let Some(dir) = read_u64(base.wrapping_add(RVA_CAMERA_DIRECTOR_GLOBAL)).map(|v| v as usize) else {
        return format!("probe base=0x{base:x} director=unreadable {}", hook_diag_string());
    };
    let dir_ok = valid_fov_ptr(dir, 8);
    let task = if dir_ok {
        read_u64(dir.wrapping_add(OFF_DIR_ACTIVE_TASK)).unwrap_or(0) as usize
    } else {
        0
    };
    let task_ok = valid_fov_ptr(task, 8);
    let task_vtable = if task_ok { read_u64(task).unwrap_or(0) as usize } else { 0 };
    let profile = if task_ok {
        read_u64(task.wrapping_add(OFF_TASK_CONFIG)).unwrap_or(0) as usize
    } else {
        0
    };
    let task2 = if dir_ok {
        read_u64(dir.wrapping_add(OFF_DIR_SECOND_TASK)).unwrap_or(0) as usize
    } else {
        0
    };
    let task2_ok = valid_fov_ptr(task2, 8);
    let task2_vtable = if task2_ok { read_u64(task2).unwrap_or(0) as usize } else { 0 };
    let f1 = |t: usize, off: usize| {
        if valid_fov_ptr(t, 4) {
            fmt_f32_at(t.wrapping_add(off))
        } else {
            "invalid_ptr".to_string()
        }
    };
    format!(
        "probe base=0x{base:x} director=0x{dir:x} task=0x{task:x} task_vtable=0x{task_vtable:x}({}) task_profile=0x{profile:x} profile_fov={} focal_3640={} bounds_min_3650={} bounds_max_3654={} lens_add_4468={} focal_4970={} frame_fov_70={} director_frame_fov_70={} final_fov_1d0={} task2=0x{task2:x} task2_vtable=0x{task2_vtable:x}({}) task2_focal_3640={} task2_focal_4970={} task2_frame_fov_70={} {}",
        fmt_vtable_rva(base, task_vtable),
        if valid_fov_ptr(profile, 4) {
            fmt_f32_at(profile.wrapping_add(OFF_CONFIG_FOV))
        } else {
            "invalid_ptr".to_string()
        },
        f1(task, OFF_TASK_FOCAL_GAMEPLAY),
        f1(task, OFF_TASK_LENS_GAMEPLAY + OFF_LENS_BOUNDS_MIN),
        f1(task, OFF_TASK_LENS_GAMEPLAY + OFF_LENS_BOUNDS_MAX),
        f1(task, OFF_TASK_LENS_GAMEPLAY + OFF_LENS_FOCAL_OFFSET),
        f1(task, OFF_TASK_FOCAL_BASE),
        f1(task, OFF_TASK_FRAME_FOV),
        f1(dir, OFF_DIR_FRAME_FOV),
        f1(dir, OFF_DIR_FINAL_FOV),
        fmt_vtable_rva(base, task2_vtable),
        f1(task2, OFF_TASK_FOCAL_GAMEPLAY),
        f1(task2, OFF_TASK_FOCAL_BASE),
        f1(task2, OFF_TASK_FRAME_FOV),
        hook_diag_string(),
    )
}

/// Resolves the active camera task's writable FOV source after verifying the
/// camera manager, active task and class-specific fields.
fn resolve_fov_target(base: usize) -> Result<FovTarget, &'static str> {
    let dir = read_u64(base.wrapping_add(RVA_CAMERA_DIRECTOR_GLOBAL))
        .ok_or("director_unreadable")? as usize;
    if !valid_fov_ptr(dir, 8) {
        return Err("director_invalid");
    }
    let vtable = read_u64(dir).ok_or("director_unreadable")? as usize;
    if vtable != base.wrapping_add(RVA_CAMERA_DIRECTOR_VTABLE) {
        return Err("director_vtable_mismatch");
    }
    let task = read_u64(dir.wrapping_add(OFF_DIR_ACTIVE_TASK))
        .ok_or("task_unreadable")? as usize;
    if !valid_fov_ptr(task, 8) {
        return Err("task_invalid");
    }
    let task_vtable = read_u64(task).ok_or("task_unreadable")? as usize;
    if task_vtable < base || task_vtable >= base.wrapping_add(IMAGE_SIZE as usize) {
        return Err("task_vtable_mismatch");
    }
    let vtable_rva = task_vtable - base;
    match fov_class_for_vtable(vtable_rva) {
        FovClass::LensHook {
            lens_offset,
            hook_slot,
        } => {
            let offs = lens_clamp_offsets(lens_offset);
            let focal_field = task.wrapping_add(offs.focal);
            let min_field = task.wrapping_add(offs.bounds_min);
            let max_field = task.wrapping_add(offs.bounds_max);
            let add_field = task.wrapping_add(offs.focal_offset);
            if !valid_fov_ptr(focal_field, 4)
                || !valid_fov_ptr(min_field, 4)
                || !valid_fov_ptr(max_field, 4)
                || !valid_fov_ptr(add_field, 4)
            {
                return Err("lens_field_invalid");
            }
            let frame_field = task.wrapping_add(OFF_TASK_FRAME_FOV);
            if !valid_fov_ptr(frame_field, 4) {
                return Err("frame_fov_invalid");
            }
            let frame = read_f32(frame_field).ok_or("frame_fov_unreadable")?;
            let baseline_frame_fov = frame_baseline_or_none(frame).unwrap_or(0.0);
            let original_fn_rva =
                fov_hook_original_fn_rva(vtable_rva).ok_or("hook_class_unknown")?;
            let site = fov_site_for_vtable(vtable_rva).ok_or("hook_site_unknown")?;
            let live_slot = read_u64(task_vtable.wrapping_add(hook_slot * 8))
                .ok_or("hook_slot_unreadable")?;
            if live_slot != base.wrapping_add(original_fn_rva) as u64 {
                return Err("hook_slot_mismatch");
            }
            ensure_fov_hook_page(base)?;
            let page = fov_hook_page().ok_or("hook_page_unavailable")?;
            let trampoline = page.wrapping_add(site.trampoline_off);
            Ok(FovTarget {
                kind: FovKind::LensHook,
                task,
                task_vtable,
                vtable_rva,
                field: min_field,
                max_field,
                add_field,
                focal_field,
                profile: 0,
                hook_slot,
                site_rva: site.store_rva,
                resume_rva: site.resume_rva,
                trampoline,
                baseline_frame_fov,
            })
        }
        FovClass::FrameFov => {
            // Camera-rig node whose frame FOV at +0x70 is copied from its
            // source frame and left untouched by its own pose update.
            let field = task.wrapping_add(OFF_TASK_FRAME_FOV);
            let fov = read_f32(field).ok_or("frame_fov_unreadable")?;
            if !fov.is_finite() || !(1.0..=130.0).contains(&fov) {
                return Err("frame_fov_out_of_range");
            }
            Ok(FovTarget {
                kind: FovKind::FrameFov,
                task,
                task_vtable,
                vtable_rva,
                field,
                max_field: 0,
                add_field: 0,
                focal_field: 0,
                profile: 0,
                hook_slot: 0,
                site_rva: 0,
                resume_rva: 0,
                trampoline: 0,
                baseline_frame_fov: fov,
            })
        }
        FovClass::ProfileFov => {
            let profile = read_u64(task.wrapping_add(OFF_TASK_CONFIG))
                .ok_or("config_unreadable")? as usize;
            if !valid_fov_ptr(profile, 4) {
                return Err("config_invalid");
            }
            let field = profile.wrapping_add(OFF_CONFIG_FOV);
            let fov = read_f32(field).ok_or("fov_unreadable")?;
            if !fov.is_finite() || !(1.0..=130.0).contains(&fov) {
                return Err("fov_out_of_range");
            }
            Ok(FovTarget {
                kind: FovKind::ProfileFov,
                task,
                task_vtable,
                vtable_rva,
                field,
                max_field: 0,
                add_field: 0,
                focal_field: 0,
                profile,
                hook_slot: 0,
                site_rva: 0,
                resume_rva: 0,
                trampoline: 0,
                baseline_frame_fov: fov,
            })
        }
    }
}

fn fov_path(
    kind: FovKind,
    task: usize,
    field: usize,
    max_field: usize,
    add_field: usize,
    focal_field: usize,
    hook_slot: usize,
) -> String {
    match kind {
        FovKind::ProfileFov => "cam_config+0x50".to_string(),
        FovKind::FrameFov => "first_person_frame+0x70".to_string(),
        FovKind::LensHook => format!(
            "first_person_lens_hook_slot{hook_slot}+0x70 lens_diag+0x{:x}/+0x{:x}/+0x{:x}/+0x{:x}",
            field.wrapping_sub(task),
            max_field.wrapping_sub(task),
            add_field.wrapping_sub(task),
            focal_field.wrapping_sub(task),
        ),
    }
}

fn entry_path(entry: &FovEntry) -> String {
    fov_path(
        entry.kind,
        entry.task,
        entry.field,
        entry.max_field,
        entry.add_field,
        entry.focal_field,
        entry.hook_slot,
    )
}

fn target_path(target: &FovTarget) -> String {
    fov_path(
        target.kind,
        target.task,
        target.field,
        target.max_field,
        target.add_field,
        target.focal_field,
        target.hook_slot,
    )
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_site_bytes(base: usize, site_rva: usize) -> [u8; 5] {
    let mut out = [0u8; 5];
    if base != 0 && site_rva != 0 {
        let _ = safe_read(base.wrapping_add(site_rva), &mut out);
    }
    out
}

fn log_fov_restored(entry: &FovEntry) {
    let rb = read_f32(entry.field).unwrap_or(f32::NAN);
    match entry.kind {
        FovKind::ProfileFov => crate::log(format!(
            "first_person: fov path=cam_config+0x50 task=0x{:x} field=0x{:x} vtable=0x{:x} value={:.2} result=restored readback={rb:.2}",
            entry.task, entry.field, entry.vtable_rva, entry.original as f64
        )),
        FovKind::FrameFov => crate::log(format!(
            "first_person: fov path=first_person_frame+0x70 task=0x{:x} field=0x{:x} vtable=0x{:x} value={:.2} result=restored readback={rb:.2}",
            entry.task, entry.field, entry.vtable_rva, entry.original as f64
        )),
        FovKind::LensHook => {
            let base = GAME_BASE.load(Ordering::Acquire);
            let current_bytes = read_site_bytes(base, entry.site_rva);
            let focal = read_f32(entry.focal_field).unwrap_or(f32::NAN);
            let frame = read_f32(entry.task.wrapping_add(OFF_TASK_FRAME_FOV)).unwrap_or(f32::NAN);
            let final_fov = final_fov_1d0().unwrap_or(f32::NAN);
            crate::log(format!(
                "first_person: fov path={} task=0x{:x} field=0x{:x} vtable=0x{:x} site_rva=0x{:x} resume_rva=0x{:x} trampoline=0x{:x} hook_slot={} original_bytes={} result=restored readback_bytes={} lens_focal={focal:.3} frame_fov={frame:.2} final_fov_1d0={final_fov:.2} {}",
                entry_path(entry),
                entry.task,
                entry.field,
                entry.vtable_rva,
                entry.site_rva,
                entry.resume_rva,
                entry.trampoline,
                entry.hook_slot,
                hex_bytes(&FOV_STORE_ORIG5),
                hex_bytes(&current_bytes),
                hook_diag_string(),
            ));
        }
    }
}

fn log_fov_applied(target: &FovTarget, target_fov: f32) {
    let rb = read_f32(target.field).unwrap_or(f32::NAN);
    match target.kind {
        FovKind::ProfileFov => crate::log(format!(
            "first_person: fov value={target_fov:.0} path=cam_config+0x50 task=0x{:x} field=0x{:x} vtable=0x{:x} result=applied readback={rb:.2}",
            target.task, target.field, target.vtable_rva
        )),
        FovKind::FrameFov => crate::log(format!(
            "first_person: fov value={target_fov:.0} path=first_person_frame+0x70 task=0x{:x} field=0x{:x} vtable=0x{:x} result=applied readback={rb:.2}",
            target.task, target.field, target.vtable_rva
        )),
        FovKind::LensHook => {
            let max_rb = read_f32(target.max_field).unwrap_or(f32::NAN);
            let add_rb = read_f32(target.add_field).unwrap_or(f32::NAN);
            let focal_rb = read_f32(target.focal_field).unwrap_or(f32::NAN);
            let frame = read_f32(target.task.wrapping_add(OFF_TASK_FRAME_FOV)).unwrap_or(f32::NAN);
            let final_frame = final_fov_1d0().unwrap_or(f32::NAN);
            let base = GAME_BASE.load(Ordering::Acquire);
            let site_bytes = read_site_bytes(base, target.site_rva);
            let clamp_focal = focal_mm_from_fov(target_fov).unwrap_or(f32::NAN);
            let focal_fov = fov_from_focal_mm(focal_rb);
            let hook = hook_diag();
            let (hits, orig_frame) = hook
                .map(|h| (h.hits, h.orig_frame))
                .unwrap_or((0, f32::NAN));
            crate::log(format!(
                "first_person: fov value={target_fov:.0} path={} task=0x{:x} field=0x{:x} max_field=0x{:x} add_field=0x{:x} vtable=0x{:x} site_rva=0x{:x} resume_rva=0x{:x} trampoline=0x{:x} hook_slot={} readback_bytes={} result=applied frame_fov={frame:.2} final_fov_1d0={final_frame:.2} target_focal={clamp_focal:.3} lens_focal={focal_rb:.3} focal_fov={focal_fov:.2} lens_bounds={rb:.3}/{max_rb:.3} lens_add={add_rb:.3} hook_hits={hits} hook_orig_frame={orig_frame:.2}",
                target_path(target),
                target.task,
                target.field,
                target.max_field,
                target.add_field,
                target.vtable_rva,
                target.site_rva,
                target.resume_rva,
                target.trampoline,
                target.hook_slot,
                hex_bytes(&site_bytes),
            ));
        }
    }
}

fn close_plausible_value(kind: FovKind, current: f32, written: f32) -> bool {
    match kind {
        FovKind::ProfileFov | FovKind::FrameFov => {
            current.is_finite() && (1.0..=130.0).contains(&current) && (current - written).abs() <= 0.05
        }
        FovKind::LensHook => false,
    }
}

fn restore_fov_entry(entry: &FovEntry) -> Result<bool, &'static str> {
    // Only touch the same live task object (same vtable) and only when the
    // field(s) still hold plausible values close to what we last wrote.
    match entry.kind {
        FovKind::ProfileFov | FovKind::FrameFov => {
            let Some(vt) = read_u64(entry.task) else {
                return Ok(false);
            };
            if vt as usize != entry.task_vtable {
                return Ok(false);
            }
            let Some(current) = read_f32(entry.field) else {
                return Ok(false);
            };
            if !close_plausible_value(entry.kind, current, entry.written) {
                return Ok(false);
            }
            if !write_f32(entry.field, entry.original) {
                return Err("write_restore_failed");
            }
            Ok(true)
        }
        FovKind::LensHook => {
            // Disable the trampoline replacement first so a task frame racing
            // with the restore executes the original store, then restore the
            // original 5 site bytes with readback verification.
            let _ = hook_set_enabled(false);
            let patched = FOV_PATCHED_SITE.load(Ordering::Acquire);
            if !patch_restore_needed(patched, entry.site_rva) {
                return Ok(false);
            }
            fov_patch_restore(entry.site_rva)?;
            Ok(true)
        }
    }
}

fn restore_fov_entries(st: &mut FovRuntime, log_lines: bool) -> usize {
    let entries = std::mem::take(&mut st.entries);
    let mut restored = 0usize;
    let mut had_lens_hook = false;
    for entry in entries {
        if entry.kind == FovKind::LensHook {
            had_lens_hook = true;
        }
        match restore_fov_entry(&entry) {
            Ok(true) => {
                restored += 1;
                if log_lines {
                    log_fov_restored(&entry);
                }
            }
            Ok(false) => {}
            Err(reason) => {
                let already = st.logged_restore_failure == Some((reason, entry.field));
                if log_lines && !already {
                    st.logged_restore_failure = Some((reason, entry.field));
                    crate::log(format!(
                        "first_person: fov path={} task=0x{:x} field=0x{:x} result=failed reason={reason}",
                        entry_path(&entry),
                        entry.task,
                        entry.field
                    ));
                }
                st.entries.push(entry);
            }
        }
    }
    if had_lens_hook {
        let _ = hook_set_enabled(false);
    }
    let leftover_site = FOV_PATCHED_SITE.load(Ordering::Acquire);
    if leftover_site != 0 {
        let _ = fov_patch_restore(leftover_site);
    }
    st.clear_transient();
    if st.entries.is_empty() {
        st.logged_restore_failure = None;
    }
    restored
}

fn fov_restore_now() -> usize {
    let mut st = FOV_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    if st.entries.is_empty() {
        st.clear_transient();
        let _ = hook_set_enabled(false);
        let leftover = FOV_PATCHED_SITE.load(Ordering::Acquire);
        if leftover != 0 {
            let _ = fov_patch_restore(leftover);
        }
        0
    } else {
        let restored = restore_fov_entries(&mut st, true);
        let _ = hook_set_enabled(false);
        restored
    }
}

fn fov_tick(base: usize, active: bool, in_vehicle: bool, now: u64, allow_grace: bool) {
    let mut st = FOV_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let target_fov = if in_vehicle {
        fov_setting(FOV_VEHICLE.load(Ordering::Acquire)) as f32
    } else {
        fov_setting(FOV_FOOT.load(Ordering::Acquire)) as f32
    };
    if target_fov <= 0.0 {
        if !st.entries.is_empty() {
            restore_fov_entries(&mut st, true);
        } else {
            st.clear_transient();
        }
        let _ = hook_set_enabled(false);
        let leftover = FOV_PATCHED_SITE.load(Ordering::Acquire);
        if leftover != 0 {
            let _ = fov_patch_restore(leftover);
        }
        st.logged_failure = None;
        return;
    }
    if !active {
        let elapsed = if st.inactive_since_ms == 0 {
            0
        } else {
            now.saturating_sub(st.inactive_since_ms)
        };
        let decision = hook_hold_decision(
            false,
            false,
            allow_grace && !st.entries.is_empty(),
            elapsed,
        );
        if decision == HookHoldDecision::HoldGrace {
            if st.inactive_since_ms == 0 {
                st.inactive_since_ms = now;
            }
            if let Some((task, site)) = st
                .entries
                .iter()
                .find(|e| e.kind == FovKind::LensHook)
                .map(|e| (e.task, e.site_rva))
            {
                if st.logged_grace != Some(site) {
                    st.logged_grace = Some(site);
                    let bytes = read_site_bytes(base, site);
                    crate::log(format!(
                        "first_person: fov hook task=0x{task:x} site_rva=0x{site:x} action=hold reason=transient_inactive state=installed readback_bytes={} result=kept {}",
                        hex_bytes(&bytes),
                        hook_diag_string()
                    ));
                }
            }
            return;
        }
        if !st.entries.is_empty() {
            restore_fov_entries(&mut st, true);
        } else {
            st.clear_transient();
        }
        let _ = hook_set_enabled(false);
        let leftover = FOV_PATCHED_SITE.load(Ordering::Acquire);
        if leftover != 0 {
            let _ = fov_patch_restore(leftover);
        }
        st.logged_failure = None;
        return;
    }
    let target_bits = target_fov.to_bits();
    let target = match resolve_fov_target(base) {
        Ok(t) => t,
        Err(reason) => {
            let key = (reason, target_bits);
            if !st.entries.is_empty() {
                if st.inactive_since_ms == 0 {
                    st.inactive_since_ms = now;
                }
                if st.logged_grace.is_none() {
                    if let Some(entry) = st.entries.iter().find(|e| e.kind == FovKind::LensHook) {
                        st.logged_grace = Some(entry.site_rva);
                    }
                }
                let elapsed = now.saturating_sub(st.inactive_since_ms);
                if elapsed < FOV_HOOK_GRACE_MS {
                    if st.logged_failure != Some(key) {
                        st.logged_failure = Some(key);
                        crate::log(format!(
                            "first_person: fov value={target_fov:.0} result=unavailable reason={reason} hook=kept {}",
                            fov_probe(base)
                        ));
                    }
                    return;
                }
                restore_fov_entries(&mut st, true);
                let _ = hook_set_enabled(false);
            } else {
                let _ = hook_set_enabled(false);
            }
            if st.logged_failure != Some(key) {
                st.logged_failure = Some(key);
                crate::log(format!(
                    "first_person: fov value={target_fov:.0} result=unavailable reason={reason} {}",
                    fov_probe(base)
                ));
            }
            return;
        }
    };
    st.logged_failure = None;
    if st.inactive_since_ms != 0 {
        st.inactive_since_ms = 0;
        if let Some(site) = st.logged_grace.take() {
            let bytes = read_site_bytes(base, site);
            crate::log(format!(
                "first_person: fov hook task=0x{:x} site_rva=0x{site:x} action=resume reason=active_again state=installed readback_bytes={} result=kept {}",
                target.task,
                hex_bytes(&bytes),
                hook_diag_string()
            ));
        }
    }
    let key = (target.kind, target.task, target.field);
    if st.active_key != Some(key) {
        let entries = std::mem::take(&mut st.entries);
        for entry in entries {
            if (entry.kind, entry.task, entry.field) == key {
                st.entries.push(entry);
                continue;
            }
            match restore_fov_entry(&entry) {
                Ok(true) => log_fov_restored(&entry),
                Ok(false) => {}
                Err(reason) => {
                    st.entries.push(entry);
                    let rkey = (reason, target_bits);
                    if st.logged_failure != Some(rkey) {
                        st.logged_failure = Some(rkey);
                        crate::log(format!(
                            "first_person: fov path={} result=failed reason={reason} {}",
                            target_path(&target),
                            fov_probe(base)
                        ));
                    }
                }
            }
        }
        st.active_key = Some(key);
        st.have_smoothed = false;
        st.last_tick_ms = 0;
        st.settled_ms = 0;
        st.settled_bits = 0;
        st.last_target_bits = 0;
        st.apply_hits_base = 0;
        st.inactive_since_ms = 0;
        st.logged_grace = None;
        st.logged_apply = None;
        st.logged_probe = None;
        st.logged_not_applied = None;
        st.logged_hook_install = None;
    }
    if st.last_target_bits != target_bits {
        st.last_target_bits = target_bits;
        st.logged_apply = None;
        st.logged_not_applied = None;
        st.settled_ms = 0;
        st.settled_bits = 0;
        st.apply_hits_base = hook_hits();
        st.logged_failure = None;
    }
    if st.logged_probe != Some((target.task, target.field)) {
        st.logged_probe = Some((target.task, target.field));
        crate::log(format!(
            "first_person: fov probe value={target_fov:.0} path={} task=0x{:x} field=0x{:x} max_field=0x{:x} add_field=0x{:x} focal_field=0x{:x} vtable=0x{:x} site_rva=0x{:x} resume_rva=0x{:x} trampoline=0x{:x} hook_slot={} profile=0x{:x} {}",
            target_path(&target),
            target.task,
            target.field,
            target.max_field,
            target.add_field,
            target.focal_field,
            target.vtable_rva,
            target.site_rva,
            target.resume_rva,
            target.trampoline,
            target.hook_slot,
            target.profile,
            fov_probe(base),
        ));
    }
    let entry_idx = match st
        .entries
        .iter()
        .position(|e| e.field == target.field && e.task == target.task && e.kind == target.kind)
    {
        Some(idx) => idx,
        None => match target.kind {
            FovKind::LensHook => {
                st.entries.push(FovEntry {
                    kind: target.kind,
                    task: target.task,
                    task_vtable: target.task_vtable,
                    vtable_rva: target.vtable_rva,
                    field: target.field,
                    max_field: target.max_field,
                    add_field: target.add_field,
                    focal_field: target.focal_field,
                    original: target.baseline_frame_fov,
                    original_max: 0.0,
                    original_add: 0.0,
                    written: target.baseline_frame_fov,
                    written_max: 0.0,
                    written_add: 0.0,
                    hook_slot: target.hook_slot,
                    site_rva: target.site_rva,
                    resume_rva: target.resume_rva,
                    trampoline: target.trampoline,
                    patch_installed: false,
                });
                st.entries.len() - 1
            }
            FovKind::ProfileFov | FovKind::FrameFov => {
                let Some(orig) = read_f32(target.field) else {
                    let key = ("field_unreadable", target_bits);
                    if st.logged_failure != Some(key) {
                        st.logged_failure = Some(key);
                        crate::log(format!(
                            "first_person: fov value={target_fov:.0} path={} result=unavailable reason=field_unreadable {}",
                            target_path(&target),
                            fov_probe(base)
                        ));
                    }
                    return;
                };
                let ok = orig.is_finite() && (1.0..=130.0).contains(&orig);
                if !ok {
                    let key = ("field_out_of_range", target_bits);
                    if st.logged_failure != Some(key) {
                        st.logged_failure = Some(key);
                        crate::log(format!(
                            "first_person: fov value={target_fov:.0} path={} result=unavailable reason=field_out_of_range {}",
                            target_path(&target),
                            fov_probe(base)
                        ));
                    }
                    return;
                }
                st.entries.push(FovEntry {
                    kind: target.kind,
                    task: target.task,
                    task_vtable: target.task_vtable,
                    vtable_rva: target.vtable_rva,
                    field: target.field,
                    max_field: 0,
                    add_field: 0,
                    focal_field: 0,
                    original: orig,
                    original_max: 0.0,
                    original_add: 0.0,
                    written: orig,
                    written_max: 0.0,
                    written_add: 0.0,
                    hook_slot: 0,
                    site_rva: 0,
                    resume_rva: 0,
                    trampoline: 0,
                    patch_installed: false,
                });
                st.entries.len() - 1
            }
        },
    };
    if !st.have_smoothed {
        st.smoothed = match target.kind {
            FovKind::ProfileFov | FovKind::FrameFov => st.entries[entry_idx].written,
            FovKind::LensHook => {
                let f = target.baseline_frame_fov;
                if f.is_finite() && (1.0..=130.0).contains(&f) {
                    f
                } else {
                    target_fov
                }
            }
        };
        if !st.smoothed.is_finite() {
            st.smoothed = target_fov;
        }
        st.have_smoothed = true;
        st.last_tick_ms = 0;
        st.settled_ms = 0;
        st.settled_bits = 0;
        st.logged_apply = None;
    }
    let dt_ms = if st.last_tick_ms == 0 {
        16
    } else {
        now.saturating_sub(st.last_tick_ms).max(1)
    };
    st.last_tick_ms = now;
    let next = step_fov_smooth(st.smoothed, target_fov, dt_ms);
    match target.kind {
        FovKind::ProfileFov | FovKind::FrameFov => {
            if write_f32(target.field, next) {
                st.smoothed = next;
                if let Some(entry) = st.entries.get_mut(entry_idx) {
                    entry.written = next;
                }
                if (next - target_fov).abs() < 0.001 {
                    let key = (target.field, target_bits, target.kind);
                    if st.logged_apply != Some(key) {
                        st.logged_apply = Some(key);
                        log_fov_applied(&target, target_fov);
                    }
                }
            } else {
                let key = ("write_fov_failed", target_bits);
                if st.logged_failure != Some(key) {
                    st.logged_failure = Some(key);
                    crate::log(format!(
                        "first_person: fov value={next:.1} path={} task=0x{:x} field=0x{:x} result=failed reason=write_fov_failed {}",
                        target_path(&target),
                        target.task,
                        target.field,
                        fov_probe(base)
                    ));
                }
            }
        }
        FovKind::LensHook => {
            if !hook_set_target(next) || !hook_set_enabled(true) {
                let key = ("hook_data_write_failed", target_bits);
                if st.logged_failure != Some(key) {
                    st.logged_failure = Some(key);
                    crate::log(format!(
                        "first_person: fov value={next:.1} path={} task=0x{:x} result=failed reason=hook_data_write_failed {}",
                        target_path(&target),
                        target.task,
                        fov_probe(base)
                    ));
                }
                return;
            }
            let site_addr = base.wrapping_add(target.site_rva);
            let mut site_bytes = [0u8; 5];
            let site_read_ok = safe_read(site_addr, &mut site_bytes);
            let patched_site = FOV_PATCHED_SITE.load(Ordering::Acquire);
            let mut patch_installed =
                site_read_ok && site_bytes[0] == 0xE9 && patched_site == target.site_rva;
            if !patch_installed {
                if patched_site != 0 && patched_site != target.site_rva {
                    let _ = fov_patch_restore(patched_site);
                }
                match fov_patch_install(base, target.site_rva) {
                    Ok(()) => {
                        patch_installed = true;
                        let install_key =
                            (target.task, target.site_rva, target.trampoline);
                        if st.logged_hook_install != Some(install_key) {
                            st.logged_hook_install = Some(install_key);
                            let patched_bytes = read_site_bytes(base, target.site_rva);
                            crate::log(format!(
                                "first_person: fov hook task=0x{:x} action=install slot={} vtable=0x{:x} site_rva=0x{:x} file_offset=0x{:x} resume_rva=0x{:x} trampoline=0x{:x} bytes={} original_bytes={} result=ok {}",
                                target.task,
                                target.hook_slot,
                                target.vtable_rva,
                                target.site_rva,
                                target.site_rva.wrapping_sub(0xc00),
                                target.resume_rva,
                                target.trampoline,
                                hex_bytes(&patched_bytes),
                                hex_bytes(&FOV_STORE_ORIG5),
                                hook_diag_string(),
                            ));
                        }
                    }
                    Err(reason) => {
                        let key = (reason, target_bits);
                        if st.logged_failure != Some(key) {
                            st.logged_failure = Some(key);
                            crate::log(format!(
                                "first_person: fov value={next:.1} path={} task=0x{:x} result=failed reason=patch_install_{reason} {}",
                                target_path(&target),
                                target.task,
                                fov_probe(base)
                            ));
                        }
                    }
                }
            }
            if patch_installed {
                st.smoothed = next;
                if let Some(entry) = st.entries.get_mut(entry_idx) {
                    entry.patch_installed = true;
                    entry.written = next;
                    entry.site_rva = target.site_rva;
                    entry.resume_rva = target.resume_rva;
                    entry.trampoline = target.trampoline;
                }
                if (next - target_fov).abs() < 0.001 {
                    if st.settled_ms == 0 || st.settled_bits != target_bits {
                        st.settled_bits = target_bits;
                        st.settled_ms = now;
                    }
                    let key = (target.task, target_bits, target.kind);
                    if st.logged_apply != Some(key) {
                        let hits = hook_hits();
                        let hit_seen = hits != st.apply_hits_base;
                        let frame_rb = read_f32(target.task.wrapping_add(OFF_TASK_FRAME_FOV))
                            .unwrap_or(f32::NAN);
                        if fov_apply_matches(target_fov, frame_rb, patch_installed, hit_seen) {
                            st.logged_apply = Some(key);
                            log_fov_applied(&target, target_fov);
                        } else if now.saturating_sub(st.settled_ms)
                            >= FOV_NOT_APPLIED_TIMEOUT_MS
                        {
                            let nkey = (target.task, target_bits);
                            if st.logged_not_applied != Some(nkey) {
                                st.logged_not_applied = Some(nkey);
                                let final_fov = final_fov_1d0().unwrap_or(f32::NAN);
                                let readback_bytes = read_site_bytes(base, target.site_rva);
                                crate::log(format!(
                                    "first_person: fov value={target_fov:.0} path={} task=0x{:x} result=unavailable reason=fov_not_applied frame_fov={frame_rb:.2} final_fov_1d0={final_fov:.2} readback_bytes={} {}",
                                    target_path(&target),
                                    target.task,
                                    hex_bytes(&readback_bytes),
                                    fov_probe(base)
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
}

fn engine_tick(base: usize) {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    let now = now_ms();
    if FAULTED.load(Ordering::Acquire) {
        let mut st = FOV_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        restore_fov_entries(&mut st, false);
        let _ = hook_set_enabled(false);
        return;
    }
    let enabled = ENABLED.load(Ordering::Acquire);

    // Drop a stale component silently while off; loudly while it was ours.
    let comp = COMP.load(Ordering::Acquire);
    if comp != 0 && !is_component(base, comp) {
        if enabled || APPLIED.load(Ordering::Acquire) || RESTORING.load(Ordering::Acquire) {
            crate::log(format!(
                "first_person: camera component comp=0x{comp:x} gone (replaced by the game); looking up again"
            ));
        }
        clear_ownership();
        OTHER_ACTIVE.store(false, Ordering::Release);
    }

    let vehicle_detection = VEHICLE_STATE.load(Ordering::Acquire) != 2;
    let in_vehicle = vehicle_detection && IN_VEHICLE.load(Ordering::Acquire);
    let in_vehicles_setting = IN_VEHICLES.load(Ordering::Acquire);
    let freecam = crate::freecam::config::active_target();
    let plan = pause_plan(
        true,
        false,
        enabled,
        freecam,
        in_vehicle,
        in_vehicles_setting,
    );
    match plan {
        Plan::Unavailable => {
            set_status(ViewStatus::Unavailable);
        }
        Plan::Off => {
            if APPLIED.load(Ordering::Acquire) {
                put_back(base, now, "off");
            }
            if RESTORING.load(Ordering::Acquire) {
                finish_restore(base, now);
            }
            OTHER_ACTIVE.store(false, Ordering::Release);
            set_status(ViewStatus::Off);
        }
        Plan::PauseFreecam | Plan::PauseVehicle => {
            if APPLIED.load(Ordering::Acquire) {
                put_back(
                    base,
                    now,
                    if plan == Plan::PauseFreecam { "freecam" } else { "vehicle" },
                );
            }
            if RESTORING.load(Ordering::Acquire) {
                finish_restore(base, now);
            }
            set_status(if plan == Plan::PauseFreecam {
                ViewStatus::PausedFreecam
            } else {
                ViewStatus::PausedVehicle
            });
        }
        Plan::Apply => {
            apply_first_person(base);
            if FAULTED.load(Ordering::Acquire) {
                let mut st = FOV_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
                restore_fov_entries(&mut st, false);
                let _ = hook_set_enabled(false);
                return;
            }
            let view_comp = COMP.load(Ordering::Acquire);
            let mode = if view_comp != 0 {
                read_i32(view_comp + OFF_MODE).unwrap_or(-1)
            } else {
                -1
            };
            let snap = Snapshot {
                supported: true,
                faulted: false,
                enabled: true,
                freecam: false,
                in_vehicle: false,
                in_vehicles_setting,
                vehicle_detection,
                component: view_comp != 0,
                applied: APPLIED.load(Ordering::Acquire),
                restoring: RESTORING.load(Ordering::Acquire),
                other_active: OTHER_ACTIVE.load(Ordering::Acquire),
                mode,
            };
            set_status(classify(&snap));
        }
    }
    // FOV applies whenever the camera is actually in first-person view
    // (+0x98 == 2), whether our toggle or another tool holds the view, as long
    // as a FOV slider is set and Freecam is not active. We never write the
    // view-mode fields here, only the camera's own FOV source.
    let want_fov_target = fov_setting(FOV_FOOT.load(Ordering::Acquire)) > 0.0
        || fov_setting(FOV_VEHICLE.load(Ordering::Acquire)) > 0.0;
    let mut fov_comp = COMP.load(Ordering::Acquire);
    if fov_comp != 0 && !is_component(base, fov_comp) {
        fov_comp = 0;
    }
    if fov_comp == 0 && want_fov_target && !freecam {
        fov_comp = component_step(base);
    }
    let fov_mode = if fov_comp != 0 {
        read_i32(fov_comp + OFF_MODE).unwrap_or(-1)
    } else {
        -1
    };
    let fov_active = !FAULTED.load(Ordering::Acquire)
        && !freecam
        && fov_mode == MODE_FIRST
        && want_fov_target;
    let allow_grace = !freecam && !FAULTED.load(Ordering::Acquire) && fov_comp != 0;
    fov_tick(base, fov_active, in_vehicle, now, allow_grace);
}

/// DllMain process detach: put the game's camera request back without waiting.
/// No game code was ever patched; the FOV hook restores the task vtable pointer
/// and disables its relay so a task frame cannot observe a modified FOV.
pub fn shutdown() {
    if !READY.load(Ordering::Acquire) {
        return;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let restored = if APPLIED.swap(false, Ordering::AcqRel) {
        let comp = COMP.load(Ordering::Acquire);
        if comp != 0 && is_component(base, comp)
            && read_i32(comp + OFF_REQUEST) == Some(MODE_FIRST)
        {
            let _ = write_i32(comp + OFF_REQUEST, restore_target(saved_request()));
            HAVE_SAVED.store(false, Ordering::Release);
            true
        } else {
            false
        }
    } else {
        false
    };
    RESTORING.store(false, Ordering::Release);
    ENABLED.store(false, Ordering::Release);
    let fov_restored = {
        let mut st = FOV_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        restore_fov_entries(&mut st, false)
    };
    let _ = hook_set_enabled(false);
    let patch_remaining = FOV_PATCHED_SITE.load(Ordering::Acquire);
    if patch_remaining != 0 {
        let _ = fov_patch_restore(patch_remaining);
    }
    let patch_remaining = FOV_PATCHED_SITE.load(Ordering::Acquire);
    crate::log(format!(
        "first_person: shutdown path=comp+0x{OFF_REQUEST:x} request_restored={} fov_restored={fov_restored} fov_patch_remaining=0x{patch_remaining:x} code_patch=store5_restored result=ok",
        u8::from(restored)
    ));
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ini_parses_cleanly() {
        let (cfg, warnings) = parse_ini(DEFAULT_INI_CONTENT);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(cfg, Config::default());
        assert!(!cfg.enabled && !cfg.in_vehicles);
    }

    #[test]
    fn custom_ini_values_and_comments_parse() {
        let (cfg, warnings) = parse_ini(
            "\u{feff}[FirstPerson]\nEnabled = true # on\nInVehicles = 1\nFootFov = 55\nVehicleFov = 70\n",
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(cfg.enabled && cfg.in_vehicles);
        assert_eq!(cfg.foot_fov, 55.0);
        assert_eq!(cfg.vehicle_fov, 70.0);
        let (cfg, warnings) = parse_ini("Enabled = off\nInVehicles = yes\nFootFov = 1\nVehicleFov = 250\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(!cfg.enabled && cfg.in_vehicles);
        // Out-of-range values clamp to the 40..=100 range.
        assert_eq!(cfg.foot_fov, 40.0);
        assert_eq!(cfg.vehicle_fov, 100.0);
        let (cfg, warnings) = parse_ini("FootFov = abc\n");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert_eq!(cfg.foot_fov, 0.0);
    }

    #[test]
    fn fov_clamp_and_smoothing_are_bounded() {
        assert_eq!(clamp_fov_setting(0.0), Some(0.0));
        assert_eq!(clamp_fov_setting(-5.0), Some(0.0));
        assert_eq!(clamp_fov_setting(1.0), Some(40.0));
        assert_eq!(clamp_fov_setting(40.4), Some(40.0));
        assert_eq!(clamp_fov_setting(72.6), Some(73.0));
        assert_eq!(clamp_fov_setting(250.0), Some(100.0));
        assert_eq!(clamp_fov_setting(f64::NAN), None);
        assert_eq!(clamp_fov_setting(f64::INFINITY), None);
        // 45 deg/s: a 16 ms tick moves at most 0.72 degrees.
        let step = step_fov_smooth(60.0, 80.0, 16);
        assert!((step - 60.72).abs() < 0.001, "{step}");
        assert_eq!(step_fov_smooth(79.5, 80.0, 16), 80.0);
        assert_eq!(step_fov_smooth(60.0, 40.0, 16) < 60.0, true);
    }

    #[test]
    fn focal_length_fov_conversion_matches_the_game_formula() {
        // Game helper 0xFBCF70: 2*atan(12 / focal) * 180/pi, clamped 1..130.
        assert!((fov_from_focal_mm(12.0) - 90.0).abs() < 0.001);
        assert!((fov_from_focal_mm(35.0) - 37.8493).abs() < 0.01);
        assert!((fov_from_focal_mm(0.0) - 45.0).abs() < 0.001);
        assert!((fov_from_focal_mm(-5.0) - 1.0).abs() < 0.001);
        assert!((fov_from_focal_mm(0.001) - 130.0).abs() < 0.001);
        assert!(fov_from_focal_mm(f32::NAN).is_nan());
        for fov in [40.0_f32, 41.0, 55.0, 73.0, 100.0] {
            let focal = focal_mm_from_fov(fov).expect("in range");
            let back = fov_from_focal_mm(focal);
            assert!((back - fov).abs() < 0.01, "fov {fov} -> focal {focal} -> {back}");
        }
        assert!((focal_mm_from_fov(90.0).unwrap() - 12.0).abs() < 0.001);
        assert!((focal_mm_from_fov(40.0).unwrap() - 32.9697).abs() < 0.01);
        assert!((focal_mm_from_fov(54.0).unwrap() - 23.551).abs() < 0.01);
        assert!((focal_mm_from_fov(85.0).unwrap() - 13.096).abs() < 0.01);
        assert!((focal_mm_from_fov(100.0).unwrap() - 10.0692).abs() < 0.01);
        assert!((fov_from_focal_mm(23.543) - 54.015).abs() < 0.01);
        assert!(focal_mm_from_fov(0.0).is_none());
        assert!(focal_mm_from_fov(131.0).is_none());
        assert!(focal_mm_from_fov(f32::NAN).is_none());
    }

    #[test]
    fn fov_vtable_acceptance_and_hook_slot_selection() {
        // The live on-foot first-person task class: lens at +0x3620, hook slot 25.
        assert_eq!(
            fov_class_for_vtable(0x065b_5f10),
            FovClass::LensHook {
                lens_offset: 0x3620,
                hook_slot: FOV_HOOK_GP_SLOT,
            }
        );
        // First-person/freecam base and derived classes: lens at +0x4950, hook slot 32.
        assert_eq!(
            fov_class_for_vtable(0x065b_60b0),
            FovClass::LensHook {
                lens_offset: 0x4950,
                hook_slot: FOV_HOOK_BASE_SLOT,
            }
        );
        assert_eq!(
            fov_class_for_vtable(0x063d_96d0),
            FovClass::LensHook {
                lens_offset: 0x4950,
                hook_slot: FOV_HOOK_BASE_SLOT,
            }
        );
        // Auxiliary rig uses its frame FOV; normal tasks keep the profile fallback.
        assert_eq!(fov_class_for_vtable(0x063d_95c0), FovClass::FrameFov);
        assert_eq!(fov_class_for_vtable(0x063d_a3c0), FovClass::ProfileFov);
        assert_eq!(fov_class_for_vtable(0x063d_9230), FovClass::ProfileFov);
        assert_eq!(fov_class_for_vtable(0x063d_9d00), FovClass::ProfileFov);

        // Diagnostic lens field addresses are task + lens offset + shared lens field.
        assert_eq!(
            lens_clamp_offsets(OFF_TASK_LENS_GAMEPLAY),
            LensClampOffsets {
                focal: 0x3640,
                bounds_min: 0x3650,
                bounds_max: 0x3654,
                focal_offset: 0x4468,
            }
        );
        assert_eq!(
            lens_clamp_offsets(OFF_TASK_LENS_BASE),
            LensClampOffsets {
                focal: 0x4970,
                bounds_min: 0x4980,
                bounds_max: 0x4984,
                focal_offset: 0x5798,
            }
        );
        // Hook target functions and store-patch sites per task class.
        assert_eq!(fov_hook_original_fn_rva(0x065b_5f10), Some(0x0420_c260));
        assert_eq!(fov_hook_original_fn_rva(0x065b_60b0), Some(0x00fb_cc20));
        assert_eq!(fov_hook_original_fn_rva(0x063d_96d0), Some(0x0322_2d50));
        assert_eq!(fov_hook_original_fn_rva(0x063d_95c0), None);
        let gp = fov_site_for_vtable(0x065b_5f10).expect("gp site");
        assert_eq!(gp.slot, 25);
        assert_eq!(gp.store_rva, 0x0420_c5eb);
        assert_eq!(gp.store_rva.wrapping_sub(0xc00), 0x0420_b9eb);
        assert_eq!(gp.resume_rva, 0x0420_c5f7);
        assert_eq!(gp.trampoline_off, FOV_HOOK_TRAMPOLINE_GP_OFF);
        let base = fov_site_for_vtable(0x065b_60b0).expect("base site");
        assert_eq!(base.slot, 32);
        assert_eq!(base.store_rva, 0x00fb_ced2);
        assert_eq!(base.resume_rva, 0x00fb_cede);
        assert_eq!(base.trampoline_off, FOV_HOOK_TRAMPOLINE_BASE_OFF);
        let derived = fov_site_for_vtable(0x063d_96d0).expect("derived site");
        assert_eq!(derived.slot, 32);
        assert_eq!(derived.store_rva, 0x0322_3178);
        assert_eq!(derived.resume_rva, 0x0322_3184);
        assert_eq!(derived.trampoline_off, FOV_HOOK_TRAMPOLINE_DERIVED_OFF);
        assert_eq!(fov_site_for_vtable(0x063d_95c0), None);
        assert_eq!(FOV_HOOK_GP_SLOT, 25);
        assert_eq!(FOV_HOOK_BASE_SLOT, 32);
        assert_eq!(RVA_CAMERA_FIRST_PERSON_VTABLE_GAMEPLAY, 0x065b_5f10);
        assert_eq!(OFF_TASK_LENS_GAMEPLAY, 0x3620);
        assert_eq!(OFF_TASK_LENS_BASE, 0x4950);
        assert_eq!(OFF_LENS_FOCAL, 0x20);
        assert_eq!(OFF_LENS_BOUNDS_MIN, 0x30);
        assert_eq!(OFF_LENS_BOUNDS_MAX, 0x34);
        assert_eq!(OFF_LENS_FOCAL_OFFSET, 0xe48);
        assert_eq!(FOV_HOOK_DATA_ENABLED_OFF, 0x00);
        assert_eq!(FOV_HOOK_DATA_TARGET_OFF, 0x04);
        assert_eq!(FOV_HOOK_DATA_HITS_OFF, 0x08);
        assert_eq!(FOV_HOOK_DATA_TASK_OFF, 0x10);
        assert_eq!(FOV_HOOK_DATA_ORIG_FRAME_OFF, 0x18);
        assert_eq!(&FOV_STORE_ORIG5, &[0xC5, 0xFA, 0x11, 0x46, 0x70]);
        assert_eq!(&FOV_STORE_FOLLOW7, &[0xC7, 0x46, 0x74, 0xCD, 0xCC, 0x4C, 0x3D]);
        assert_eq!(&FOV_FRAME_STORE_SIG[..5], &FOV_STORE_ORIG5);
        assert_eq!(&FOV_FRAME_STORE_SIG[5..], &FOV_STORE_FOLLOW7);
    }

    #[test]
    fn fov_store_trampoline_bytes_and_jump_bookkeeping() {
        let page = 0x7ff9_b000_0000usize;
        let tramp = page + 0x40;
        let resume = 0x7ff9_a6e4_c5f7usize;
        let code = emit_fov_store_trampoline(tramp, page, resume).expect("trampoline");
        assert_eq!(code.len(), FOV_HOOK_TRAMPOLINE_LEN);
        assert_eq!(code.len(), 55);
        // cmp dword ptr [rip+0], 1
        assert_eq!(&code[0..2], &[0x83, 0x3D]);
        assert_eq!(
            i32::from_le_bytes(code[2..6].try_into().unwrap()),
            (page as i64 - (tramp + 7) as i64) as i32
        );
        assert_eq!(code[6], 0x01);
        assert_eq!(&code[7..9], &[0x75, 0x1D]);
        // vmovss [rip+0x18], xmm0 : record the game-computed FOV
        assert_eq!(&code[9..13], &[0xC5, 0xFA, 0x11, 0x05]);
        assert_eq!(
            i32::from_le_bytes(code[13..17].try_into().unwrap()),
            ((page + 0x18) as i64 - (tramp + 17) as i64) as i32
        );
        // mov [rip+0x10], rsi : record the live task
        assert_eq!(&code[17..20], &[0x48, 0x89, 0x35]);
        assert_eq!(
            i32::from_le_bytes(code[20..24].try_into().unwrap()),
            ((page + 0x10) as i64 - (tramp + 24) as i64) as i32
        );
        // inc dword ptr [rip+0x08] : hit counter
        assert_eq!(&code[24..26], &[0xFF, 0x05]);
        assert_eq!(
            i32::from_le_bytes(code[26..30].try_into().unwrap()),
            ((page + 0x08) as i64 - (tramp + 30) as i64) as i32
        );
        // vmovss xmm0, [rip+0x04] : load smoothed target
        assert_eq!(&code[30..34], &[0xC5, 0xFA, 0x10, 0x05]);
        assert_eq!(
            i32::from_le_bytes(code[34..38].try_into().unwrap()),
            ((page + 0x04) as i64 - (tramp + 38) as i64) as i32
        );
        // original store + follow-up +0x74=0.05f
        assert_eq!(&code[38..43], &FOV_STORE_ORIG5);
        assert_eq!(&code[43..50], &FOV_STORE_FOLLOW7);
        // jmp rel32 resume
        assert_eq!(code[50], 0xE9);
        assert_eq!(
            i32::from_le_bytes(code[51..55].try_into().unwrap()),
            (resume as i64 - (tramp + 55) as i64) as i32
        );

        // 5-byte near JMP patch bytes and out-of-range rejection.
        let site = 0x7ff9_a6e4_c5ebusize;
        let target = page + 0x40;
        let jmp = near_jmp_bytes(site, target).expect("near jmp");
        assert_eq!(jmp[0], 0xE9);
        assert_eq!(
            i32::from_le_bytes(jmp[1..5].try_into().unwrap()),
            (target as i64 - (site + 5) as i64) as i32
        );
        assert!(near_jmp_bytes(site, site.wrapping_add(0x9000_0000)).is_none());

        // Restore bookkeeping only for the site this entry patched.
        assert!(patch_restore_needed(0x0420_c5eb, 0x0420_c5eb));
        assert!(!patch_restore_needed(0, 0x0420_c5eb));
        assert!(!patch_restore_needed(0x00fb_ced2, 0x0420_c5eb));
    }
    #[test]
    fn fov_applied_requires_hook_hit_and_matching_frame_fov() {
        // Stale ~54 degree frame FOV must never be reported applied for 40/85.
        assert!(!fov_apply_matches(85.0, 54.015, true, true));
        assert!(!fov_apply_matches(40.0, 54.015, true, true));
        // Hook patch not installed or trampoline never executed -> not applied.
        assert!(!fov_apply_matches(85.0, 85.0, false, true));
        assert!(!fov_apply_matches(85.0, 85.0, true, false));
        // Matching live frame FOV + installed/hit patch -> applied.
        assert!(fov_apply_matches(85.0, 85.04, true, true));
        assert!(fov_apply_matches(40.0, 39.97, true, true));
        assert!(fov_apply_matches(54.0, 54.015, true, true));
        // Tight tolerance: a 0.1 degree mismatch is not an applied target.
        assert!(!fov_apply_matches(85.0, 85.1, true, true));
        assert!(!fov_apply_matches(85.0, f32::NAN, true, true));
        assert!(!fov_apply_matches(f32::NAN, 85.0, true, true));
    }

    #[test]
    fn scope_transitions_do_not_restore_hook_until_true_off_or_task_change() {
        // Normal active use with lens/scope frame FOV moving 54 -> 33 -> 34 -> 90
        // keeps the hook installed and the smoothed target steady at 90.
        let mut smoothed = 90.0_f32;
        for lens_fov in [54.0_f32, 33.0, 34.0, 54.0, 90.0] {
            assert_eq!(
                frame_baseline_or_none(lens_fov),
                Some(lens_fov),
                "lens/scope FOV must not fail target resolution"
            );
            assert_eq!(
                hook_hold_decision(true, false, true, 0),
                HookHoldDecision::Active
            );
            smoothed = step_fov_smooth(smoothed, 90.0, 16);
            assert!((smoothed - 90.0).abs() < 0.001, "{smoothed}");
        }
        assert_eq!(frame_baseline_or_none(0.0), None);
        assert_eq!(frame_baseline_or_none(f32::NAN), None);
        assert_eq!(frame_baseline_or_none(f32::INFINITY), None);

        // Scope enter/exit camera-mode transitions: a few inactive ticks stay
        // inside the grace window and keep the installed patch/hook state.
        let mut inactive_since = 0u64;
        let mut restored = false;
        for now in [10_000u64, 10_016, 10_032, 10_048, 10_064] {
            let elapsed = if inactive_since == 0 {
                0
            } else {
                now.saturating_sub(inactive_since)
            };
            let decision = hook_hold_decision(false, false, true, elapsed);
            assert_eq!(decision, HookHoldDecision::HoldGrace);
            if inactive_since == 0 {
                inactive_since = now;
            }
            if decision == HookHoldDecision::Restore {
                restored = true;
            }
        }
        assert!(!restored, "scope transition must not restore the hook");
        assert_eq!(
            hook_hold_decision(true, false, true, 0),
            HookHoldDecision::Active
        );
        // On resume the smoothed target was never reset to the scoped FOV.
        smoothed = step_fov_smooth(smoothed, 90.0, 16);
        assert!((smoothed - 90.0).abs() < 0.001);

        // True teardown events still restore: Game/Reset target, sustained
        // inactive beyond grace, or no entries/task-change bookkeeping.
        assert_eq!(
            hook_hold_decision(true, true, true, 0),
            HookHoldDecision::Restore
        );
        assert_eq!(
            hook_hold_decision(false, false, true, FOV_HOOK_GRACE_MS - 1),
            HookHoldDecision::HoldGrace
        );
        assert_eq!(
            hook_hold_decision(false, false, true, FOV_HOOK_GRACE_MS),
            HookHoldDecision::Restore
        );
        assert_eq!(
            hook_hold_decision(false, false, false, 0),
            HookHoldDecision::Restore
        );
        // A real task/class change changes the active key and restores the old
        // site (patch_restore_needed is true only for the patched site).
        let key_a = (FovKind::LensHook, 0x2673_bc380usize, 0x2673_bf9d0usize);
        let key_b = (FovKind::LensHook, 0x2673_c3300usize, 0x2673_c6950usize);
        assert_ne!(key_a, key_b);
        assert!(patch_restore_needed(0x0420_c5eb, 0x0420_c5eb));
        assert!(!patch_restore_needed(0x0420_c5eb, 0x00fb_ced2));
    }

    #[test]
    fn reset_fov_clears_both_sliders_even_without_vehicle_detection() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        VEHICLE_STATE.store(0, Ordering::Release);
        assert!(menu_set("FootFov", 55.0));
        assert!(menu_set("VehicleFov", 70.0));
        assert_eq!(menu_get("ResetFov"), Some(0.0));
        VEHICLE_STATE.store(2, Ordering::Release);
        assert_eq!(menu_get("VehicleFov"), None);
        assert!(reset_fov());
        assert_eq!(menu_get("FootFov"), Some(0.0));
        assert_eq!(fov_setting(FOV_VEHICLE.load(Ordering::Acquire)), 0.0);
        VEHICLE_STATE.store(0, Ordering::Release);
        assert_eq!(menu_get("VehicleFov"), Some(0.0));
        assert_eq!(menu_get("ResetFov"), Some(0.0));
    }

    #[test]
    fn invalid_and_unknown_ini_entries_warn_and_fallback() {
        let (cfg, warnings) = parse_ini(
            "Enabled = maybe\nInVehicles = 2\nBogus = x\nBadLine\n",
        );
        assert_eq!(warnings.len(), 4, "{warnings:?}");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn menu_interface_validates_values_and_restores_defaults() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        ENABLED.store(false, Ordering::Release);
        IN_VEHICLES.store(false, Ordering::Release);
        FOV_FOOT.store(0, Ordering::Release);
        FOV_VEHICLE.store(0, Ordering::Release);
        VEHICLE_STATE.store(0, Ordering::Release);
        assert_eq!(menu_get("Enabled"), Some(0.0));
        assert_eq!(menu_get("InVehicles"), Some(0.0));
        assert_eq!(menu_get("FootFov"), Some(0.0));
        assert_eq!(menu_get("VehicleFov"), Some(0.0));
        assert_eq!(menu_get("Status"), Some(0.0));
        assert_eq!(menu_get("Bogus"), None);
        assert!(menu_set("Enabled", 1.0));
        assert_eq!(menu_get("Enabled"), Some(1.0));
        for bad in [2.0, -1.0, 0.5, f64::NAN, f64::INFINITY] {
            assert!(!menu_set("Enabled", bad), "{bad}");
            assert_eq!(menu_get("Enabled"), Some(1.0));
        }
        assert!(menu_set("InVehicles", 1.0));
        assert_eq!(menu_get("InVehicles"), Some(1.0));
        assert!(!menu_set("InVehicles", 0.5));
        assert_eq!(menu_get("InVehicles"), Some(1.0));
        // Without native vehicle detection the In Vehicles row is unavailable.
        VEHICLE_STATE.store(2, Ordering::Release);
        assert_eq!(menu_get("InVehicles"), None);
        assert_eq!(menu_get("VehicleFov"), None);
        assert!(!menu_set("InVehicles", 0.0));
        assert!(!menu_set("VehicleFov", 0.0));
        assert_eq!(menu_get("InVehicles"), None);
        VEHICLE_STATE.store(0, Ordering::Release);
        assert!(menu_set("Enabled", 0.0));
        assert!(menu_set("InVehicles", 0.0));
        assert!(menu_set("FootFov", 55.0));
        assert_eq!(menu_get("FootFov"), Some(55.0));
        assert!(menu_set("FootFov", 5.0));
        assert_eq!(menu_get("FootFov"), Some(40.0));
        assert!(menu_set("FootFov", 200.0));
        assert_eq!(menu_get("FootFov"), Some(100.0));
        assert!(!menu_set("FootFov", f64::NAN));
        assert_eq!(menu_get("FootFov"), Some(100.0));
        assert!(menu_set("VehicleFov", 68.0));
        assert_eq!(menu_get("VehicleFov"), Some(68.0));
        assert!(menu_set("FootFov", 0.0));
        assert!(menu_set("VehicleFov", 0.0));
        assert!(!menu_set("Unknown", 1.0));
        assert_eq!(menu_get("Enabled"), Some(0.0));
        assert_eq!(menu_get("InVehicles"), Some(0.0));
        assert_eq!(menu_get("FootFov"), Some(0.0));
        assert_eq!(menu_get("VehicleFov"), Some(0.0));
    }

    #[test]
    fn pause_plan_and_status_classification() {
        assert_eq!(pause_plan(false, false, true, false, false, false), Plan::Unavailable);
        assert_eq!(pause_plan(true, true, true, false, false, false), Plan::Unavailable);
        assert_eq!(pause_plan(true, false, false, false, false, false), Plan::Off);
        assert_eq!(pause_plan(true, false, true, true, false, false), Plan::PauseFreecam);
        assert_eq!(pause_plan(true, false, true, false, true, false), Plan::PauseVehicle);
        assert_eq!(pause_plan(true, false, true, false, true, true), Plan::Apply);
        assert_eq!(pause_plan(true, false, true, false, false, false), Plan::Apply);

        let base = Snapshot {
            supported: true,
            faulted: false,
            enabled: true,
            freecam: false,
            in_vehicle: false,
            in_vehicles_setting: false,
            vehicle_detection: true,
            component: false,
            applied: false,
            restoring: false,
            other_active: false,
            mode: MODE_THIRD,
        };
        assert_eq!(classify(&base), ViewStatus::FindingCamera);
        assert_eq!(classify(&Snapshot { supported: false, ..base }), ViewStatus::Unavailable);
        assert_eq!(classify(&Snapshot { faulted: true, ..base }), ViewStatus::Unavailable);
        assert_eq!(classify(&Snapshot { enabled: false, ..base }), ViewStatus::Off);
        assert_eq!(classify(&Snapshot { freecam: true, applied: true, mode: MODE_FIRST, ..base }), ViewStatus::PausedFreecam);
        assert_eq!(classify(&Snapshot { in_vehicle: true, ..base }), ViewStatus::PausedVehicle);
        assert_eq!(classify(&Snapshot { in_vehicle: true, in_vehicles_setting: true, component: true, ..base }), ViewStatus::Switching);
        assert_eq!(classify(&Snapshot { component: true, ..base }), ViewStatus::Switching);
        assert_eq!(classify(&Snapshot { applied: true, mode: MODE_THIRD, ..base }), ViewStatus::Switching);
        assert_eq!(classify(&Snapshot { applied: true, mode: MODE_FIRST, ..base }), ViewStatus::FirstPerson);
        assert_eq!(classify(&Snapshot { other_active: true, mode: MODE_FIRST, ..base }), ViewStatus::PausedOther);
    }

    #[test]
    fn restore_target_never_puts_back_first_person() {
        assert_eq!(restore_target(-1), MODE_THIRD);
        assert_eq!(restore_target(MODE_FIRST), MODE_THIRD);
        assert_eq!(restore_target(0), 0);
        assert_eq!(restore_target(1), 1);
        assert_eq!(restore_target(7), 7);
    }

    #[test]
    fn other_first_person_is_detected_but_never_while_we_hold_the_view() {
        // Nobody else active.
        assert!(!other_holds_first_person(false, false, MODE_THIRD, REQUEST_NONE));
        // VODKA/LMB selector hook holds mode 2 while request is -1 (or 0).
        assert!(other_holds_first_person(false, false, MODE_FIRST, REQUEST_NONE));
        assert!(other_holds_first_person(false, false, MODE_FIRST, MODE_THIRD));
        // Kerosene-style request 2 without our ownership.
        assert!(other_holds_first_person(false, false, MODE_THIRD, MODE_FIRST));
        // While applied or restoring we do not treat it as foreign.
        assert!(!other_holds_first_person(true, false, MODE_FIRST, MODE_FIRST));
        assert!(!other_holds_first_person(false, true, MODE_FIRST, MODE_THIRD));
    }

    #[test]
    fn status_labels_cover_all_states() {
        let labels: Vec<&str> = [
            ViewStatus::Off,
            ViewStatus::FindingCamera,
            ViewStatus::FirstPerson,
            ViewStatus::Switching,
            ViewStatus::PausedFreecam,
            ViewStatus::PausedVehicle,
            ViewStatus::PausedOther,
            ViewStatus::Unavailable,
        ]
        .into_iter()
        .map(ViewStatus::label)
        .collect();
        assert_eq!(
            labels,
            [
                "View: Off",
                "View: Finding camera…",
                "View: First person",
                "View: Switching…",
                "View: Paused (freecam)",
                "View: Paused (vehicle)",
                "View: Paused (other first person)",
                "View: Unavailable",
            ]
        );
        for (i, s) in [
            ViewStatus::Off,
            ViewStatus::FindingCamera,
            ViewStatus::FirstPerson,
            ViewStatus::Switching,
            ViewStatus::PausedFreecam,
            ViewStatus::PausedVehicle,
            ViewStatus::PausedOther,
            ViewStatus::Unavailable,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(ViewStatus::from_u8(s as u8), s);
            assert_eq!(s as u8, i as u8);
        }
        assert_eq!(ViewStatus::from_u8(255), ViewStatus::Off);
    }

    #[test]
    fn service_accessor_and_signal_facts_match_build_1_0_2_1() {
        assert_eq!(RVA_CALL_SITE + 5, 0x0422_445c);
        assert_eq!(
            (RVA_CALL_SITE as i64 + 5 + ORIG_CALL_REL32 as i64) as usize,
            RVA_SWITCH
        );
        // The rel32 bytes in the file signature must equal ORIG_CALL_REL32.
        assert_eq!(&CALL_SIG[4..8], &ORIG_CALL_REL32.to_le_bytes());
        // Service accessor: sub rsp,28h; call presence-check (rel 0xA7 -> 0x5073CD0);
        // and the lookup compares against service id 0x2B95EA5E.
        assert_eq!(&ACCESSOR_SIG[0..4], &[0x48, 0x83, 0xEC, 0x28]);
        assert_eq!(ACCESSOR_SIG[4], 0xE8);
        let rel = i32::from_le_bytes(ACCESSOR_SIG[5..9].try_into().unwrap());
        assert_eq!(rel, 0xA7);
        assert_eq!(
            (RVA_SERVICE_ACCESSOR as i64 + 9 + rel as i64) as usize,
            0x0507_3cd0
        );
        assert_eq!(&ACCESSOR_SIG[9..13], &[0x84, 0xC0, 0x74, 0x09]);
        assert_eq!(&ACCESSOR_ID_SIG[0..4], &[0x43, 0x81, 0x3C, 0x18]);
        assert_eq!(
            u32::from_le_bytes(ACCESSOR_ID_SIG[4..8].try_into().unwrap()),
            0x2b95_ea5e
        );
        // The two RIP-relative loads in the accessor point at the registry
        // globals our read-only lookup uses.
        let d1 = i32::from_le_bytes(LOOKUP_GLOBALS_SIG[2..6].try_into().unwrap());
        assert_eq!(
            (RVA_LOOKUP_GLOBALS + 6).checked_add_signed(d1 as isize).unwrap(),
            RVA_REG_COUNT
        );
        let d2 = i32::from_le_bytes(LOOKUP_GLOBALS_SIG[9..13].try_into().unwrap());
        assert_eq!(
            (RVA_LOOKUP_GLOBALS + 13).checked_add_signed(d2 as isize).unwrap(),
            RVA_REG_TABLE
        );
        // Layout constants decoded from the accessor's lookup epilogue.
        assert_eq!(&LOOKUP_VALUE_SIG[0..7], &[0x48, 0x69, 0xC9, 0x10, 0x01, 0x00, 0x00]);
        assert_eq!(REG_STRIDE, 0x110);
        assert_eq!(REG_SLOTS, 16);
        assert_eq!(REG_ENTRIES_OFF, 0x10);
        assert_eq!(REG_VALUE_OFF, 0x18);
        assert_eq!((REG_SLOTS - 1) * 0x10 + REG_ENTRIES_OFF + 0x10, REG_STRIDE);
        assert_eq!(REG_SERVICE_ID, 0x2b95_ea5e);
        assert_eq!(REG_TAG, 0x5e);
        assert_eq!(REG_HASH_START, 0x0057_2bd4);
        assert_eq!(REG_HASH_START, REG_SERVICE_ID >> 7);
        assert_eq!(IMAGE_SIZE, 0x0b06_d000);
        assert_eq!(BUILD_STAMP, 0x6af7_83d4);
        assert_eq!(RVA_SERVICE_ACCESSOR, 0x0507_3c20);
        assert_eq!(RVA_ACCESSOR_ID_CMP, 0x0507_3c9c);
        assert_eq!(OFF_MODE, 0x98);
        assert_eq!(OFF_PREV, 0x9c);
        assert_eq!(OFF_OVERRIDE, 0xa4);
        assert_eq!(OFF_REQUEST, 0xa8);
        assert_eq!(MODE_THIRD, 0);
        assert_eq!(MODE_FIRST, 2);
        assert_eq!(VTABLE_UPDATE_SLOT, 5);
    }

    fn synthetic_pe(sections: &[(u32, u32, u32, u32)]) -> Vec<u8> {
        let mut h = vec![0u8; 0x400];
        h[0..2].copy_from_slice(b"MZ");
        let e = 0x80usize;
        h[0x3c..0x40].copy_from_slice(&(e as u32).to_le_bytes());
        h[e..e + 4].copy_from_slice(b"PE\0\0");
        h[e + 4..e + 6].copy_from_slice(&0x8664u16.to_le_bytes());
        h[e + 6..e + 8].copy_from_slice(&(sections.len() as u16).to_le_bytes());
        h[e + 8..e + 12].copy_from_slice(&0x6af7_83d4u32.to_le_bytes());
        h[e + 20..e + 22].copy_from_slice(&240u16.to_le_bytes());
        let opt = e + 24;
        h[opt..opt + 2].copy_from_slice(&0x020bu16.to_le_bytes());
        h[opt + 0x18..opt + 0x20].copy_from_slice(&0x1_4000_0000u64.to_le_bytes());
        h[opt + 0x38..opt + 0x3c].copy_from_slice(&0x0b06_d000u32.to_le_bytes());
        for (i, &(vaddr, vsize, raw_ptr, raw_size)) in sections.iter().enumerate() {
            let o = opt + 240 + i * 40;
            h[o + 8..o + 12].copy_from_slice(&vsize.to_le_bytes());
            h[o + 12..o + 16].copy_from_slice(&vaddr.to_le_bytes());
            h[o + 16..o + 20].copy_from_slice(&raw_size.to_le_bytes());
            h[o + 20..o + 24].copy_from_slice(&raw_ptr.to_le_bytes());
        }
        h
    }

    #[test]
    fn pe_headers_and_rva_mapping() {
        // .text at RVA 0x1000 -> raw 0x400; .rdata at RVA 0x5f41000 -> raw 0x5f3fe00
        let h = synthetic_pe(&[
            (0x1000, 0x5f3f966, 0x400, 0x5f3fa00),
            (0x5f41000, 0x8a0c0c, 0x5f3fe00, 0x8a0e00),
        ]);
        let pe = parse_pe_headers(&h).unwrap();
        assert_eq!(pe.timestamp, 0x6af7_83d4);
        assert_eq!(pe.size_of_image, 0x0b06_d000);
        assert_eq!(pe.image_base, 0x1_4000_0000);
        assert_eq!(pe.sections.len(), 2);
        assert_eq!(rva_to_file(&pe.sections, 0x1000, 4), Some(0x400));
        assert_eq!(rva_to_file(&pe.sections, 0x422_4454, 11), Some(0x422_4454 - 0xc00));
        assert_eq!(rva_to_file(&pe.sections, 0x5f41000, 8), Some(0x5f3fe00));
        // Unmapped RVA and read past the raw section fail.
        assert_eq!(rva_to_file(&pe.sections, 0x10, 4), None);
        assert_eq!(rva_to_file(&pe.sections, 0x5f40a00, 8), None);
        assert_eq!(
            rva_to_file(&pe.sections, 0x5f41000 + 0x8a0e00 - 4, 8),
            None
        );
        assert_eq!(
            rva_to_file(&pe.sections, 0x5f41000 + 0x8a0e00 - 8, 8),
            Some(0x5f3fe00 + 0x8a0e00 - 8)
        );
    }

    #[test]
    fn bad_pe_headers_are_rejected() {
        assert_eq!(parse_pe_headers(&[0u8; 64]), Err("not_mz".into()));
        let mut h = synthetic_pe(&[(0x1000, 0x100, 0x400, 0x200)]);
        h[0] = b'X';
        assert!(parse_pe_headers(&h).is_err());
        let mut h = synthetic_pe(&[(0x1000, 0x100, 0x400, 0x200)]);
        h[0x80 + 4] = 0;
        assert!(parse_pe_headers(&h).is_err());
    }

    #[test]
    fn status_label_reads_atomic_status() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = STATUS.swap(ViewStatus::Switching as u8, Ordering::AcqRel);
        assert_eq!(status_label(), "View: Switching…");
        STATUS.store(old, Ordering::Release);
    }
}
