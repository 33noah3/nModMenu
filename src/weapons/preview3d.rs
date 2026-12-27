//! Script-camera workbench preview for GTA VI 1.0.2.1.
//!
//! A real `CWeaponObject` is created at a live interpreter entry with
//! `WEAPON::_CREATE_WEAPON_OBJECT_ASYNC` and shown in a fixed, short-range
//! scripted camera above the play area. Components and
//! finish presets are applied to that preview object only; the player's held
//! weapon is never touched. If any required native, the object task token or
//! the creation task fails, the service reports a fallback signature so the
//! workbench keeps drawing the existing 2D art.
#![allow(dead_code)]

use crate::log;
use crate::weapons::data::{COMPONENTS, STOCKS, WEAPONS};
use crate::weapons::finish_meta;
use crate::weapons::game::attachments::{View, build::Build};
use crate::input_block::{PointerState, XInputGamepad};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering},
};
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::{
            LibraryLoader::{GetModuleFileNameW, GetProcAddress},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            Threading::{GetCurrentProcess, GetCurrentThreadId},
        },
    },
    core::s,
};

// ---------------------------------------------------------------------------
// Static-verified game facts (GTA VI Xbox Series 1.0.2.1, executable 1794606036)
// ---------------------------------------------------------------------------

const NAT_CREATE_WEAPON_OBJECT: u64 = 0x369B_62E9_F091_CA37; // handler 0x04A803B0
const NAT_ADD_COMPONENTS: u64 = 0x7EB4_D825_2084_C7E1; // handler 0x04A7E7C0
const NAT_REMOVE_COMPONENT: u64 = 0x097C_22FB_D51D_88D4; // handler 0x04A8D440
const NAT_IS_MOD_ON_OBJECT: u64 = 0x0BBE_7D0D_8098_1DB3; // handler 0x04A8B2B0
const NAT_DELETE_ENTITY: u64 = 0x42E6_5B68_B32C_7387; // handler 0x03C06FF0
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914; // handler 0x03C07510
const NAT_SET_ENTITY_AS_MISSION_ENTITY: u64 = 0xF7D1_A791_23E6_3D77; // 0x03C12F00
const NAT_SET_ENTITY_COLLISION: u64 = 0xF6BA_C473_0990_7DF6; // 0x03C134D0
const NAT_FREEZE_ENTITY_POSITION: u64 = 0x294E_68AB_8261_0485; // 0x03C08A00
const NAT_SET_ENTITY_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03; // 0x03C14F80
const NAT_SET_ENTITY_ALPHA: u64 = 0xE261_8458_F208_96D4; // 0x03C12E30
const NAT_SET_ENTITY_INVINCIBLE: u64 = 0x3BD9_0347_5A3C_78C9; // 0x03C14370
const NAT_SET_ENTITY_COORDS: u64 = 0xF9F5_FD94_F97B_C258; // 0x03C13760
const NAT_SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53E2_5C7A_DC65_CCAE; // Same ABI as vehicle_preview.
const NAT_SET_ENTITY_ROTATION: u64 = 0x0121_BBE1_6337_CEB2; // 0x03C14D00
const NAT_GET_GAMEPLAY_CAM_COORD: u64 = 0xF467_A691_A6AC_DFDF; // 0x03CD1E40
const NAT_CREATE_CAMERA_WITH_PARAMS: u64 = 0xD81D_29F4_6746_6460;
const NAT_DOES_CAM_EXIST: u64 = 0x89B0_28FB_EAC5_2BA8;
const NAT_IS_GAMEPLAY_CAM_RENDERING: u64 = 0xB7CB_1BED_799F_158E;
const NAT_IS_CAM_ACTIVE: u64 = 0xE7EF_4719_9C10_3381;
const NAT_GET_FINAL_RENDERED_CAM_COORD: u64 = 0x13D4_BE90_ACAD_1FDA;
const NAT_IS_CAM_RENDERING: u64 = 0x3AC9_2C60_BBEA_0759;
const NAT_SET_CAM_FAR_CLIP: u64 = 0x09CF_DEEE_A1CD_7E84;
const NAT_SET_CAM_NEAR_CLIP: u64 = 0x8D59_EC9B_56DB_FD7D;
const NAT_SET_CAM_ACTIVE: u64 = 0x9EC7_FF37_78D6_A435;
const NAT_RENDER_SCRIPT_CAMS: u64 = 0x1B6B_D1B0_CCD7_EE98;
const NAT_DESTROY_CAM: u64 = 0x2802_AEBA_B198_1F49;
const NAT_DRAW_LIGHT_WITH_RANGE: u64 = 0xF206_D80B_2D26_1FB3;
const NAT_IS_WEAPON_VALID: u64 = 0xA30C_CB4C_6C83_8EE9; // 0x04A8BA90
const NAT_GET_SCREEN_ASPECT_RATIO: u64 = 0xF9F0_FE6C_2064_1BA6;

// Studio backdrop object lifecycle (verified 1.0.2.1 handlers/natives).
const NAT_CREATE_OBJECT_NO_OFFSET: u64 = 0xB5D9_3148_0F97_5EE7; // used via handler RVA
const RVA_CREATE_OBJECT_HANDLER: usize = 0x04C1_29C0;
const CREATE_OBJECT_HEAD: [u8; 18] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x60, 0x83, 0x79, 0x10, 0x00, 0x48, 0x89,
    0xCE, 0x0F,
];
const NAT_REQUEST_MODEL: u64 = 0x9DB9_03CF_05D7_01C5;
const NAT_HAS_MODEL_LOADED: u64 = 0x622A_2E49_ED7C_4747;
const NAT_SET_MODEL_AS_NO_LONGER_NEEDED: u64 = 0xD742_B065_B526_9106;
const NAT_SET_ENTITY_RENDER_SCORCHED: u64 = 0x9FBD_092A_5F0B_2ED2;
const NAT_SET_OBJECT_SCALE: u64 = 0xCC3E_4B57_B7CE_42AB;
const NAT_GET_ENTITY_LOCAL_BOUNDING_BOX: u64 = 0x5BEB_396E_809C_3855;

const NAT_SET_ENTITY_HAS_GRAVITY: u64 = 0x5EF7_C058_F312_48D7; // 0x03C12FB0
const NAT_SET_ENTITY_DYNAMIC: u64 = 0x0993_1CBB_0403_BB8C; // 0x03C12D70
const NAT_SET_OBJECT_TARGETTABLE: u64 = 0xF0A5_027E_758C_6E96; // 0x04C16B20

// Strong-handle task pin/unpin helpers (RVAs used by ViceHook/VISE on 1.0.2.1).
const RVA_TASK_PIN: usize = 0x0381_A110;
const RVA_TASK_UNPIN: usize = 0x0205_D410;
const RVA_TLS_INDEX: usize = 0x06E0_8B2C;
const PIN_CONTEXT_LOAD_OFFSET: usize = 0x34;
const PIN_TLS_LOAD_OFFSET: usize = 0xDC;
const PROLOGUE_TASK_PIN: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x89, 0xD7,
];
const PROLOGUE_TASK_UNPIN: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x83, 0x39, 0x00,
];

/// The standalone weapon-object callback writes the same 16-byte entity result as
/// the object spawner (VISE `scarlett_runtime.cpp` / `hover_preview.cpp`).
const OBJECT_TASK_TYPE_HASH: u64 = 0x5A67_CA80_1EB4_3EC7;

pub const REST_DELAY_MS: u64 = 50;
const TOKEN_TIMEOUT_MS: u64 = 2_500;
const CREATE_TIMEOUT_MS: u64 = 5_000;
const DELETE_RETRY_MS: u64 = 200;
const DELETE_RETRY_TICKS: u32 = 2;
const DELETE_TIMEOUT_MS: u64 = 750;
const DELETE_TIMEOUT_TICKS: u32 = 5;
const TOKEN_SCAN_BUDGET: u32 = 8_192;
// Aim at the shaded underside of the ceiling. Camera and weapon
// share this tilt, so the projected orbit, fit and screen axes are unchanged.
// Even at maximum user pitch the combined tilt stays below pi/2.
const STUDIO_PITCH: f32 = 0.68;
const STUDIO_FOV: f32 = 44.;
// At 8:1 the bottom corner reaches the ceiling after about 163 metres.
const STUDIO_FAR: f32 = 180.;
const STUDIO_NEAR: f32 = 0.05;
const CAMERA_TIMEOUT_MS: u64 = 750;
const BACKDROP_TIMEOUT_MS: u64 = 4_000;
const BACKDROP_TASK_TIMEOUT_MS: u64 = 3_000;
const BOUNDS_WAIT_MS: u64 = 750;
// Studio occluder: `prop_am_int_clutter_mat_01a` is a single flat 116-triangle
// interior mat with one material. Static extraction of the 1.0.2.1 archive
// (levels.rpf/levels/americas/props/interiors/am_clutter.rpf, model64
// 0x9A775BF8E7FB3133) shows local bounds x[-0.2217,0.2363] y[-0.1587,0.1738]
// z[0.0,0.0083] and a uniform 4x4 charcoal base-colour texture
// (0x30f36c3fa730e876, RGB 54,54,54). Unlike prop_am_tv_greenscreen_01a
// (bright green), this double-sided prop has no emissive override. Albedo
// alone is not a screen colour: the old upward-facing floor caught direct
// sunlight. Use its downward-facing surface at local z=0 above the camera,
// outside the key and rim lights. The UI supplies the blue-grey grade.
const BACKDROP_MODEL_NAME: &str = "prop_am_int_clutter_mat_01a";
const BACKDROP_MODEL_HASH: u64 = 0x9A77_5BF8_E7FB_3133;
const BACKDROP_MODEL_TEXTURE_HASH: &str = "0x30f36c3fa730e876";
const BACKDROP_MODEL_AVG_RGB: [u8; 3] = [54, 54, 54];
const BACKDROP_SCALE: f32 = 800.;
const BACKDROP_RISE: f32 = 15.;
const BACKDROP_LOCAL_MIN_X: f32 = -0.2217;
const BACKDROP_LOCAL_MAX_X: f32 = 0.2363;
const BACKDROP_LOCAL_MIN_Y: f32 = -0.1587;
const BACKDROP_LOCAL_MAX_Y: f32 = 0.1738;
const MAX_USER_PITCH: f32 = 0.88;
// Target the measured silhouette. The extra space out to the aperture
// edge is available for attachments, including on ultrawide displays.
const FIT_MARGIN: f32 = 0.74;
const ORBIT_MARGIN: f32 = 0.96; // two percent of the aperture on each edge
const MIN_FIT_DISTANCE: f32 = 0.25;
const MAX_FIT_DISTANCE: f32 = 9.0;
const PAN_FACTOR: f32 = 0.45;

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;

static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
static INIT_DONE: AtomicBool = AtomicBool::new(false);

static CAP_READY: AtomicBool = AtomicBool::new(false);
static CAP_BACKDROP: AtomicBool = AtomicBool::new(false);
static CAP_LOCAL_BBOX: AtomicBool = AtomicBool::new(false);
static CAP_GRAVITY: AtomicBool = AtomicBool::new(false);
static CAP_DYNAMIC: AtomicBool = AtomicBool::new(false);
static CAP_TARGETTABLE: AtomicBool = AtomicBool::new(false);
static DETACHING: AtomicBool = AtomicBool::new(false);
static FAILED_SIG: AtomicU64 = AtomicU64::new(0);
/// Weapon hash of the preview object that is actually alive and configured.
/// The workbench only hides the 2D artwork for this weapon/signature; while a
/// task is preparing or after any failure the 2D fallback stays visible.
static READY_WEAPON: AtomicU32 = AtomicU32::new(0);
static LAST_STAGE_AVAIL: AtomicBool = AtomicBool::new(false);

// Lock-free UI -> fiber mailbox (seqlock).
static W_SEQ: AtomicU64 = AtomicU64::new(0);
static W_ACTIVE: AtomicBool = AtomicBool::new(false);
static W_HASH: AtomicU32 = AtomicU32::new(0);
static W_BITS: AtomicU64 = AtomicU64::new(0);
static W_FINISH: AtomicU32 = AtomicU32::new(u32::MAX);
static W_SINCE: AtomicU64 = AtomicU64::new(0);
static W_YAW: AtomicU32 = AtomicU32::new(0);
static W_PITCH: AtomicU32 = AtomicU32::new(0);
static W_ZOOM: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32
static W_PAN_X: AtomicU32 = AtomicU32::new(0);
static W_PAN_Y: AtomicU32 = AtomicU32::new(0);
static UI_LAST_SIG: AtomicU64 = AtomicU64::new(0);
static UI_RESET_REQ: AtomicBool = AtomicBool::new(false);

static CLOCK_ORIGIN: AtomicU64 = AtomicU64::new(0);
static CLOCK_FREQ: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    let mut freq = CLOCK_FREQ.load(Ordering::Relaxed);
    if freq == 0 {
        let mut f = 0i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        freq = if f > 0 { f as u64 } else { 1_000 };
        CLOCK_FREQ.store(freq, Ordering::Relaxed);
    }
    let mut cur = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut cur);
    }
    let cur = cur.max(0) as u64;
    let origin = match CLOCK_ORIGIN.compare_exchange(0, cur.max(1), Ordering::AcqRel, Ordering::Acquire)
    {
        Ok(_) => cur.max(1),
        Err(prev) => prev,
    };
    cur.saturating_sub(origin).saturating_mul(1_000) / freq
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ReadProcessMemory(
        process: *mut core::ffi::c_void,
        base_address: *const core::ffi::c_void,
        buffer: *mut core::ffi::c_void,
        size: usize,
        bytes_read: *mut usize,
    ) -> i32;
}

unsafe fn read_bytes(addr: usize, out: &mut [u8]) -> bool {
    if addr < 0x10000 || addr.checked_add(out.len()).is_none() {
        return false;
    }
    let mut read = 0usize;
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess().0,
            addr as *const core::ffi::c_void,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut read,
        ) != 0
            && read == out.len()
    }
}

unsafe fn read_u64(addr: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    read_bytes(addr, &mut b).then(|| u64::from_le_bytes(b))
}

unsafe fn read_u32(addr: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    read_bytes(addr, &mut b).then(|| u32::from_le_bytes(b))
}

unsafe fn read_ptr(addr: usize) -> Option<usize> {
    read_u64(addr).map(|v| v as usize)
}

unsafe fn looks_like_tls_array(p: usize) -> bool {
    p >= 0x10000 && (p & 7) == 0
}

/// Read the GS TLS array base (`gs:[0x58]`) on the script fiber thread.
#[inline(never)]
unsafe fn tls_array() -> usize {
    let value: usize;
    unsafe {
        core::arch::asm!("mov {}, gs:[0x58]", out(reg) value, options(nostack, readonly));
    }
    value
}

/// Resolves the TLS slot used by the game/pin helper on this host.
///
/// On a plain executable build the title reads its TLS block as slot 0
/// (`mov rax, gs:[0x58]`). Hosts that map the title as a library (VODKA,
/// Tequila, larp-loader, etc.) rewrite the load at `pin_task + 0xDC` into
/// `call thunk; nop4`, where the thunk adds the real slot*8; they may also zero
/// the PE `_tls_index`. Decode both forms read-only (VISE `title_tls_decode.hpp`
/// facts). Returns `(slot, source)` for diagnostics; `None` if unreadable.
unsafe fn title_tls_slot(base: usize) -> Option<(i32, &'static str)> {
    unsafe { pin_tls_slot(base, PIN_TLS_LOAD_OFFSET) }
}

unsafe fn pin_tls_slot(base: usize, offset: usize) -> Option<(i32, &'static str)> {
    let at = base.checked_add(RVA_TASK_PIN + offset)?;
    let mut load = [0u8; 9];
    if unsafe { read_bytes(at, &mut load) } {
        const ORIGINAL: [u8; 9] = [0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00];
        if load == ORIGINAL {
            // Both literal loads dereference [rax], with no PE index.
            return Some((0, "literal_slot_zero"));
        } else if load[0] == 0xE8
            && load[5] == 0x0F
            && load[6] == 0x1F
            && load[7] == 0x40
            && load[8] == 0x00
        {
            let rel = i32::from_le_bytes(load[1..5].try_into().unwrap()) as isize;
            let thunk = (at as isize).wrapping_add(5).wrapping_add(rel) as usize;
            let mut code = [0u8; 17];
            if thunk >= 0x10000 && unsafe { read_bytes(thunk, &mut code) } {
                const HEAD: [u8; 12] = [
                    0x65, 0x48, 0x8B, 0x04, 0x25, 0x58, 0x00, 0x00, 0x00, 0x48, 0x8D, 0x80,
                ];
                if code[..12] == HEAD && code[16] == 0xC3 {
                    let disp = u32::from_le_bytes(code[12..16].try_into().unwrap());
                    if disp % 8 == 0 && disp / 8 < 128 {
                        return Some(((disp / 8) as i32, "redirect_thunk"));
                    }
                }
            }
            return None;
        }
    }
    // Fallback: PE `_tls_index` even when the pin bytes could not be read yet.
    unsafe { read_u32(base + RVA_TLS_INDEX) }
        .filter(|&slot| slot < 128)
        .map(|slot| (slot as i32, "pe_tls_index_fallback"))
}

/// VISE-style per-program token validity cache. A token is only valid for the
/// program it was scanned from; never reuse a cached token when the current
/// program changed.
unsafe fn program_via_tls_slot(
    base: usize,
    image_size: usize,
    slot: i32,
) -> Option<ProgramInfo> {
    if !(0..128).contains(&slot) {
        return None;
    }
    let tls = unsafe { tls_array() };
    if !unsafe { looks_like_tls_array(tls) } {
        return None;
    }
    let block = unsafe { read_ptr(tls + slot as usize * 8)? };
    if block < 0x10000 {
        return None;
    }
    let prog = unsafe { program_via_block(block, base, image_size)? };
    let count = unsafe { read_u32(prog + 0x144)? };
    let tab = unsafe { read_ptr(prog + 0x148)? };
    Some(ProgramInfo { slot, prog, tab, count })
}

// ---------------------------------------------------------------------------
// Native call helpers and on-disk prologue validation
// ---------------------------------------------------------------------------

unsafe fn native_exists(hash: u64) -> bool {
    let f = NAT_EXISTS.load(Ordering::Acquire);
    if f == 0 {
        return false;
    }
    let exists: NativeExistsFn = unsafe { core::mem::transmute(f) };
    unsafe { exists(hash) != 0 }
}

unsafe fn call_native(hash: u64, args: &[u64]) -> Option<[u64; 4]> {
    let init_addr = NAT_INIT.load(Ordering::Acquire);
    let push_addr = NAT_PUSH.load(Ordering::Acquire);
    let call_addr = NAT_CALL.load(Ordering::Acquire);
    if init_addr == 0 || push_addr == 0 || call_addr == 0 {
        return None;
    }
    let init_fn: NativeInitFn = unsafe { core::mem::transmute(init_addr) };
    let push_fn: NativePush64Fn = unsafe { core::mem::transmute(push_addr) };
    let call_fn: NativeCallFn = unsafe { core::mem::transmute(call_addr) };
    unsafe {
        init_fn(hash);
        for &arg in args {
            push_fn(arg);
        }
        let ret = call_fn();
        if ret.is_null() {
            return None;
        }
        Some([
            core::ptr::read_unaligned(ret),
            core::ptr::read_unaligned(ret.add(1)),
            core::ptr::read_unaligned(ret.add(2)),
            core::ptr::read_unaligned(ret.add(3)),
        ])
    }
}

/// Reads the on-disk 1.0.2.1 executable (read-only) and verifies the pin/unpin
/// helper prologues, never live code hashing or patching.
unsafe fn verify_disk_prologues(base: usize, image_size: usize) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    use std::os::windows::ffi::OsStringExt;
    let mut path = [0u16; 4096];
    let n = unsafe { GetModuleFileNameW(Some(HMODULE(base as _)), &mut path) } as usize;
    if n == 0 || n >= path.len() {
        return false;
    }
    let Ok(mut file) = std::fs::File::open(std::ffi::OsString::from_wide(&path[..n])) else {
        return false;
    };
    for (rva, expected) in [
        (RVA_TASK_PIN, PROLOGUE_TASK_PIN),
        (RVA_TASK_UNPIN, PROLOGUE_TASK_UNPIN),
    ] {
        if rva + expected.len() > image_size {
            return false;
        }
        let Ok(_) = file.seek(SeekFrom::Start((rva - 0xc00) as u64)) else {
            return false;
        };
        let mut got = [0u8; 16];
        if file.read_exact(&mut got).is_err() || got != expected {
            return false;
        }
    }
    true
}

/// Resolves ViceHook native helpers and probes every required native once.
pub unsafe fn init(vh: HMODULE, base: usize, image_size: usize) {
    if INIT_DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    GAME_BASE.store(base, Ordering::Release);
    IMAGE_SIZE.store(image_size, Ordering::Release);
    let init_fn = unsafe { GetProcAddress(vh, s!("nativeInit")).map(|f| f as usize) }.unwrap_or(0);
    let push_fn = unsafe { GetProcAddress(vh, s!("nativePush64")).map(|f| f as usize) }.unwrap_or(0);
    let call_fn = unsafe { GetProcAddress(vh, s!("nativeCall")).map(|f| f as usize) }.unwrap_or(0);
    let exists_fn =
        unsafe { GetProcAddress(vh, s!("nativeExists")).map(|f| f as usize) }.unwrap_or(0);
    if init_fn == 0 || push_fn == 0 || call_fn == 0 || exists_fn == 0 {
        log("weapons: action=preview3d available=false reason=vicehook_exports_missing");
        return;
    }
    NAT_INIT.store(init_fn, Ordering::Release);
    NAT_PUSH.store(push_fn, Ordering::Release);
    NAT_CALL.store(call_fn, Ordering::Release);
    NAT_EXISTS.store(exists_fn, Ordering::Release);

    let required = [
        ("CREATE_WEAPON_OBJECT_ASYNC", NAT_CREATE_WEAPON_OBJECT),
        ("ADD_WEAPON_OBJECT_COMPONENTS", NAT_ADD_COMPONENTS),
        ("REMOVE_WEAPON_OBJECT_COMPONENT", NAT_REMOVE_COMPONENT),
        ("IS_WEAPON_MOD_ON_WEAPON_OBJECT", NAT_IS_MOD_ON_OBJECT),
        ("DELETE_ENTITY", NAT_DELETE_ENTITY),
        ("DOES_ENTITY_EXIST", NAT_DOES_ENTITY_EXIST),
        ("SET_ENTITY_AS_MISSION_ENTITY", NAT_SET_ENTITY_AS_MISSION_ENTITY),
        ("SET_ENTITY_COLLISION", NAT_SET_ENTITY_COLLISION),
        ("FREEZE_ENTITY_POSITION", NAT_FREEZE_ENTITY_POSITION),
        ("SET_ENTITY_VISIBLE", NAT_SET_ENTITY_VISIBLE),
        ("SET_ENTITY_ALPHA", NAT_SET_ENTITY_ALPHA),
        ("SET_ENTITY_INVINCIBLE", NAT_SET_ENTITY_INVINCIBLE),
        ("SET_ENTITY_COORDS", NAT_SET_ENTITY_COORDS),
        ("SET_ENTITY_COORDS_NO_OFFSET", NAT_SET_ENTITY_COORDS_NO_OFFSET),
        ("SET_ENTITY_ROTATION", NAT_SET_ENTITY_ROTATION),
        ("GET_GAMEPLAY_CAM_COORD", NAT_GET_GAMEPLAY_CAM_COORD),
        ("CREATE_CAMERA_WITH_PARAMS", NAT_CREATE_CAMERA_WITH_PARAMS),
        ("DOES_CAM_EXIST", NAT_DOES_CAM_EXIST),
        ("IS_GAMEPLAY_CAM_RENDERING", NAT_IS_GAMEPLAY_CAM_RENDERING),
        ("IS_CAM_RENDERING", NAT_IS_CAM_RENDERING),
        ("IS_CAM_ACTIVE", NAT_IS_CAM_ACTIVE),
        ("GET_FINAL_RENDERED_CAM_COORD", NAT_GET_FINAL_RENDERED_CAM_COORD),
        ("SET_CAM_FAR_CLIP", NAT_SET_CAM_FAR_CLIP),
        ("SET_CAM_NEAR_CLIP", NAT_SET_CAM_NEAR_CLIP),
        ("SET_CAM_ACTIVE", NAT_SET_CAM_ACTIVE),
        ("RENDER_SCRIPT_CAMS", NAT_RENDER_SCRIPT_CAMS),
        ("DESTROY_CAM", NAT_DESTROY_CAM),
        ("DRAW_LIGHT_WITH_RANGE", NAT_DRAW_LIGHT_WITH_RANGE),
        ("IS_WEAPON_VALID", NAT_IS_WEAPON_VALID),
        ("GET_SCREEN_ASPECT_RATIO", NAT_GET_SCREEN_ASPECT_RATIO),
        ("SET_ENTITY_HAS_GRAVITY", NAT_SET_ENTITY_HAS_GRAVITY),
        ("CREATE_OBJECT_NO_OFFSET", NAT_CREATE_OBJECT_NO_OFFSET),
        ("REQUEST_MODEL", NAT_REQUEST_MODEL),
        ("HAS_MODEL_LOADED", NAT_HAS_MODEL_LOADED),
        ("SET_MODEL_AS_NO_LONGER_NEEDED", NAT_SET_MODEL_AS_NO_LONGER_NEEDED),
        ("SET_ENTITY_RENDER_SCORCHED", NAT_SET_ENTITY_RENDER_SCORCHED),
        ("SET_OBJECT_SCALE", NAT_SET_OBJECT_SCALE),
    ];
    let mut missing = String::new();
    for (name, hash) in required {
        if !unsafe { native_exists(hash) } {
            if !missing.is_empty() {
                missing.push(',');
            }
            missing.push_str(name);
        }
    }
    if !missing.is_empty() {
        log(format!(
            "weapons: action=preview3d available=false reason=missing_native:{missing}"
        ));
        return;
    }
    if !unsafe { verify_disk_prologues(base, image_size) } {
        log("weapons: action=preview3d available=false reason=pin_prologue_mismatch");
        return;
    }
    CAP_GRAVITY.store(unsafe { native_exists(NAT_SET_ENTITY_HAS_GRAVITY) }, Ordering::Release);
    CAP_DYNAMIC.store(unsafe { native_exists(NAT_SET_ENTITY_DYNAMIC) }, Ordering::Release);
    CAP_TARGETTABLE.store(
        unsafe { native_exists(NAT_SET_OBJECT_TARGETTABLE) },
        Ordering::Release,
    );
    CAP_LOCAL_BBOX.store(
        unsafe { native_exists(NAT_GET_ENTITY_LOCAL_BOUNDING_BOX) },
        Ordering::Release,
    );
    let mut obj_head = [0u8; CREATE_OBJECT_HEAD.len()];
    let obj_handler_ok = RVA_CREATE_OBJECT_HANDLER + CREATE_OBJECT_HEAD.len() <= image_size
        && unsafe { read_bytes(base + RVA_CREATE_OBJECT_HANDLER, &mut obj_head) }
        && obj_head == CREATE_OBJECT_HEAD;
    let backdrop_ok = obj_handler_ok
        && unsafe { native_exists(NAT_CREATE_OBJECT_NO_OFFSET) }
        && unsafe { native_exists(NAT_REQUEST_MODEL) }
        && unsafe { native_exists(NAT_HAS_MODEL_LOADED) }
        && unsafe { native_exists(NAT_SET_MODEL_AS_NO_LONGER_NEEDED) }
        && unsafe { native_exists(NAT_SET_ENTITY_RENDER_SCORCHED) }
        && unsafe { native_exists(NAT_SET_OBJECT_SCALE) };
    CAP_BACKDROP.store(backdrop_ok, Ordering::Release);
    CAP_READY.store(true, Ordering::Release);
    let (pin_tls, pin_tls_src) = unsafe { title_tls_slot(base) }
        .map_or((-1, "unknown"), |(slot, src)| (slot, src));
    let ctx_tls = unsafe { pin_tls_slot(base, PIN_CONTEXT_LOAD_OFFSET) }.map_or(-1, |s| s.0);
    let hook_note = match unsafe { install_script_hook(base, image_size) } {
        Ok(()) => "script_hook=installed rva=0x3DE2550 create_dispatch=game_handler create_args=spec_list".to_string(),
        Err(reason) => {
            log(format!(
                "weapons: action=preview3d script_hook=failed reason={reason}; using fiber submission"
            ));
            format!("script_hook=failed:{reason}")
        }
    };
    log(format!(
        "weapons: action=preview3d available=true reason=ok task_type=0x{OBJECT_TASK_TYPE_HASH:016X} pin_tls_slot={pin_tls} pin_tls_src={pin_tls_src} ctx_tls_slot={ctx_tls} {hook_note} presentation=studio studio_backdrop={} backdrop_model={BACKDROP_MODEL_NAME} backdrop_hash=0x{BACKDROP_MODEL_HASH:016X} backdrop_texture={BACKDROP_MODEL_TEXTURE_HASH} backdrop_rgb={:?} backdrop_scale={BACKDROP_SCALE} backdrop_rise={BACKDROP_RISE} pitch={STUDIO_PITCH} fit_margin={FIT_MARGIN} bbox={} gravity={} dynamic={} targettable={}",
        if backdrop_ok { "ready" } else { "unavailable" },
        BACKDROP_MODEL_AVG_RGB,
        CAP_LOCAL_BBOX.load(Ordering::Acquire),
        CAP_GRAVITY.load(Ordering::Acquire),
        CAP_DYNAMIC.load(Ordering::Acquire),
        CAP_TARGETTABLE.load(Ordering::Acquire),
    ));
}

pub fn on_detach() {
    DETACHING.store(true, Ordering::Release);
    clear_script_create_request();
    clear_script_object_request();
    if LIVE_ENTITY_ACTIVE.load(Ordering::Acquire) {
        log("weapons: action=preview3d detach cleanup=skipped reason=loader_lock active=true");
    }
}

pub fn is_available() -> bool {
    CAP_READY.load(Ordering::Acquire)
}

// ---------------------------------------------------------------------------
// Pure pose, component and state-machine logic (unit-tested offline)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UserPose {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl Default for UserPose {
    fn default() -> Self {
        Self {
            yaw: 0.,
            pitch: 0.,
            zoom: 1.,
            pan_x: 0.,
            pan_y: 0.,
        }
    }
}

impl UserPose {
    fn clamp(self) -> Self {
        Self {
            yaw: self.yaw % std::f32::consts::TAU,
            pitch: self.pitch.clamp(-MAX_USER_PITCH, MAX_USER_PITCH),
            zoom: self.zoom.clamp(0.65, 2.3),
            pan_x: self.pan_x.clamp(-0.36, 0.36),
            pan_y: self.pan_y.clamp(-0.36, 0.36),
        }
    }
}

/// Mirror the canonical aperture in workbench::layout. All four offsets
/// use half the viewport height as the unit, including horizontal offsets.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FrameMetrics {
    aspect: f32,
    vw: f32,
    vh: f32,
    stage_w: f32,
    stage_h: f32,
    kw: f32,
    kh: f32,
    dx: f32,
    dy: f32,
}

fn frame_metrics(aspect: f32) -> FrameMetrics {
    let aspect = if aspect.is_finite() && (0.5..=8.0).contains(&aspect) {
        aspect
    } else {
        16. / 9.
    };
    let (vw, vh) = if aspect >= 1360. / 900. {
        (900. * aspect, 900.)
    } else {
        (1360., 1360. / aspect)
    };
    let vs = (vh / 900.).clamp(0.85, 1.5);
    let mx = (vw * 0.017).clamp(22., 40.);
    let list = (vw * 0.254).clamp(300., 460.);
    let panel = (vw * 0.2175).clamp(280., 400.);
    let stage_w = vw - 2. * mx - list - panel - 28. * vs;
    let stage_h = vh - (106. + 73. + 63.) * vs;
    FrameMetrics {
        aspect,
        vw,
        vh,
        stage_w,
        stage_h,
        kw: (stage_w / vh).max(0.01),
        kh: (stage_h / vh).max(0.01),
        dx: (list - panel) / vh,
        dy: 30. * vs / vh,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LocalBounds {
    center: [f32; 3],
    half: [f32; 3],
}

impl LocalBounds {
    fn fallback(weapon: u32) -> Self {
        use crate::weapons::data::Category::*;
        let cat = WEAPONS.iter().find(|w| w.hash == weapon).map_or(Rifles, |w| w.category);
        // Estimated assembled half extents, used only until a local box is available.
        let half = match cat {
            Handguns => [0.14, 0.035, 0.085],
            Throwables => [0.14, 0.10, 0.14],
            Smgs => [0.32, 0.06, 0.14],
            Rifles | Shotguns | Marksman => [0.48, 0.07, 0.16],
            Heavy => [0.68, 0.12, 0.24],
            Melee => [0.48, 0.08, 0.16],
        };
        Self { center: [0.; 3], half }
    }

    /// Build this once from the first assembled model and its catalogue.
    /// Barrel lengths in the generated part list are in inches. A fitted
    /// suppressor already contributes to the measured length.
    fn attachment_envelope(self, view: View) -> Self {
        use crate::weapons::data::{Category, group_of};
        let Some(spec) = WEAPONS.iter().find(|w| w.hash == view.hash) else {
            return self;
        };
        let mut barrel = 0_f32;
        let mut longest = 0_f32;
        let mut muzzle = 0_f32;
        let mut suppressed = false;
        let mut upper = 0_f32;
        let mut lower = 0_f32;
        let mut side = 0_f32;
        let pistol = spec.category == Category::Handguns;
        let length = 2. * self.half[0];
        for (i, &idx) in spec.attachments.iter().enumerate() {
            let c = &COMPONENTS[idx];
            let fitted = view.bits & (1 << i) != 0;
            match group_of(c) {
                0 => {
                    suppressed |= fitted;
                    // The catalogue has no suppressor lengths. Budget the
                    // net protrusion beyond the original muzzle device.
                    muzzle = match spec.category {
                        Category::Handguns => 0.10,
                        Category::Smgs => 0.18,
                        _ => (0.24 * length).clamp(0.20, 0.24),
                    };
                }
                1 => muzzle = muzzle.max(0.05),
                2 => upper = if pistol { 0.022 } else { 0.055 },
                3 | 4 => lower = if pistol { 0.03 } else { 0.08 },
                5 => side = if pistol { 0.008 } else { 0.02 },
                6 => {
                    if let Some(inches) = c.name.split_once('"').and_then(|(s, _)| s.parse::<f32>().ok()) {
                        longest = longest.max(inches);
                        if fitted || (barrel == 0. && c.hash == c.stock) {
                            barrel = inches;
                        }
                    }
                }
                _ => {}
            }
        }
        let extra_barrel = if barrel > 0. { (longest - barrel) * 0.0254 } else { 0. };
        let extension = extra_barrel + if suppressed { 0. } else { muzzle };
        // Use the existing reset margin first. Only the remaining reach
        // needs a bias towards the muzzle, never more than half the addition.
        // A grip-relative origin puts the muzzle on the longer side of X.
        let spare = self.half[0] * (ORBIT_MARGIN / FIT_MARGIN - 1.);
        let bias = (extension - spare).clamp(0., extension * 0.5);
        let mut envelope = self;
        envelope.center[0] += bias.copysign(self.center[0]);
        envelope.half[0] += extension - bias;
        envelope.half[1] += side;
        envelope.center[2] += (upper - lower) * 0.5;
        envelope.half[2] += (upper + lower) * 0.5;
        envelope
    }
}

fn studio_tan_half_fov() -> f32 {
    (STUDIO_FOV.to_radians() * 0.5).tan()
}

/// Keep reset depth through an orbit unless a corner would cross a stage
/// edge. In camera space the studio pitch cancels the entity's base tilt.
fn clearance_distance(m: &FrameMetrics, bounds: LocalBounds, yaw: f32, pitch: f32) -> f32 {
    let tan = studio_tan_half_fov();
    let [hx, hy, hz] = bounds.half;
    let mut distance = MIN_FIT_DISTANCE;
    for x in [-hx, hx] {
        for y in [-hy, hy] {
            for z in [-hz, hz] {
                let [right, forward, up] = rotate_local([x, y, z], pitch, yaw);
                // Off-axis projection is relative to the stage centre at
                // the corner's depth, including its forward displacement.
                let dx = (right / tan - m.dx * forward).abs() / (m.kw * ORBIT_MARGIN);
                let dy = (up / tan - m.dy * forward).abs() / (m.kh * ORBIT_MARGIN);
                distance = distance.max(dx.max(dy).max(STUDIO_NEAR) - forward);
            }
        }
    }
    distance
}

fn fit_distance(m: &FrameMetrics, base: LocalBounds, envelope: LocalBounds) -> f32 {
    let hero = base.half[1] + base.half[0] / (studio_tan_half_fov() * m.kw * FIT_MARGIN);
    hero.max(clearance_distance(m, envelope, 0., 0.)).min(MAX_FIT_DISTANCE)
}

/// Rotates a local-space vector by the same `Rx(tilt) * Rz(yaw)` convention
/// used by the entity rotation below (GTA rotation order 2 / ZXY).
fn rotate_local(v: [f32; 3], tilt: f32, yaw: f32) -> [f32; 3] {
    let (sy, cy) = yaw.sin_cos();
    let x = cy * v[0] - sy * v[1];
    let y = sy * v[0] + cy * v[1];
    let z = v[2];
    let (st, ct) = tilt.sin_cos();
    [x, ct * y - st * z, st * y + ct * z]
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Framing {
    Pending,
    Measured,
    Fallback,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Studio {
    weapon: u32,
    pos: [f32; 3],
    /// Base weapon-centre depth at zoom 1 for the current aspect and bounds.
    distance: f32,
    base: LocalBounds,
    bounds: LocalBounds,
    framing: Framing,
    metrics: FrameMetrics,
}

impl Studio {
    // Sample the play area only once, before submission. Both the asynchronous
    // spawn and every subsequent pose use this same fixed frame.
    fn new([x, y, z]: [f32; 3], weapon: u32, aspect: f32) -> Option<Self> {
        if ![x, y, z].iter().all(|v| v.is_finite() && v.abs() < 100_000.) {
            return None;
        }
        let metrics = frame_metrics(aspect);
        let bounds = LocalBounds::fallback(weapon);
        let distance = fit_distance(&metrics, bounds, bounds);
        Some(Self {
            pos: [x, y, (z + 120.).max(360.)],
            distance,
            base: bounds,
            bounds,
            weapon,
            framing: Framing::Pending,
            metrics,
        })
    }

    /// Reuses a live studio session's fixed camera position/anchor while
    /// switching to a new weapon: keeps the persistent backdrop and camera in
    /// place, refreshes aspect metrics and the conservative category bounds.
    fn reuse_for(mut self, weapon: u32, aspect: f32) -> Self {
        if weapon == self.weapon {
            self.set_aspect(aspect);
            return self;
        }
        self.weapon = weapon;
        self.metrics = frame_metrics(aspect);
        self.base = LocalBounds::fallback(weapon);
        self.bounds = self.base;
        self.framing = Framing::Pending;
        self.distance = fit_distance(&self.metrics, self.base, self.bounds);
        self
    }

    fn set_aspect(&mut self, aspect: f32) -> bool {
        let metrics = frame_metrics(aspect);
        if metrics == self.metrics {
            return false;
        }
        self.metrics = metrics;
        self.distance = fit_distance(&self.metrics, self.base, self.bounds);
        true
    }

    /// Only the initial draft can affect the lock. A resize reuses both boxes.
    fn lock_framing(&mut self, measured: Option<LocalBounds>, initial_bits: u64) {
        if self.framing != Framing::Pending {
            return;
        }
        if let Some(bounds) = measured {
            self.base = bounds;
            self.framing = Framing::Measured;
        } else {
            self.framing = Framing::Fallback;
        }
        let view = View { hash: self.weapon, bits: initial_bits };
        self.bounds = self.base.attachment_envelope(view);
        self.distance = fit_distance(&self.metrics, self.base, self.bounds);
    }

    fn width_fill(self) -> f32 {
        self.base.half[0] / ((self.distance - self.base.half[1]) * studio_tan_half_fov() * self.metrics.kw)
    }

    fn pose(self, user: UserPose) -> ScenePose {
        let user = user.clamp();
        let depth = if user.yaw == 0. && user.pitch == 0. {
            self.distance
        } else {
            self.distance.max(clearance_distance(&self.metrics, self.bounds, user.yaw, user.pitch))
                .min(MAX_FIT_DISTANCE)
        };
        let d = (depth / user.zoom).max(0.1);
        let (sp, cp) = STUDIO_PITCH.sin_cos();
        let down_shift = d * studio_tan_half_fov() * self.metrics.dy;
        let up = down_shift + d * user.pan_y * PAN_FACTOR;
        let [x, y, z] = self.pos;
        let target = [
            x + d * (studio_tan_half_fov() * self.metrics.dx + user.pan_x * PAN_FACTOR),
            y + cp * d - sp * up,
            z + sp * d + cp * up,
        ];
        // One pivot for every draft and every pose of this weapon.
        let tilt = STUDIO_PITCH + user.pitch;
        let off = rotate_local(self.bounds.center, tilt, user.yaw);
        let (st, ct) = tilt.sin_cos();
        let (sy, cy) = user.yaw.sin_cos();
        ScenePose {
            pos: [target[0] - off[0], target[1] - off[1], target[2] - off[2]],
            rot: [(st * cy).asin(), (-st * sy).atan2(ct), sy.atan2(ct * cy)],
        }
    }

    fn matches_view(self, actual: [f32; 3]) -> bool {
        self.pos.into_iter().zip(actual).all(|(a, b)| (a - b).abs() < 0.1)
    }

    fn camera_args(self) -> [u64; 8] {
        let [x, y, z] = self.pos;
        [0x0192_86A9, pack_xy(x, y), z.to_bits() as u64,
         pack_xy(STUDIO_PITCH, 0.), 0, STUDIO_FOV.to_bits() as u64, 0, 2]
    }

    /// One horizontal ceiling centred over the fixed camera for every pose.
    fn backdrop_pos(self) -> [f32; 3] {
        [self.pos[0], self.pos[1], self.pos[2] + BACKDROP_RISE]
    }
}

/// Scaled footprint of the dark mat in the backdrop entity's local XY plane:
/// `(min_x, max_x, min_y, max_y)` relative to the entity origin.
fn backdrop_footprint(scale: f32) -> (f32, f32, f32, f32) {
    (
        BACKDROP_LOCAL_MIN_X * scale,
        BACKDROP_LOCAL_MAX_X * scale,
        BACKDROP_LOCAL_MIN_Y * scale,
        BACKDROP_LOCAL_MAX_Y * scale,
    )
}

fn backdrop_cells(model: u64, pos: [f32; 3], token: u32) -> [u64; 11] {
    let mut cells = [0u64; 11];
    cells[0] = model;
    cells[1] = pack_xy(pos[0], pos[1]);
    cells[2] = pos[2].to_bits() as u64;
    cells[3] = 0; // bRegisterAsNetworkObject
    cells[4] = 1; // bScriptHostObject
    cells[5] = 0; // unread padding cell at +0x28
    cells[6] = 0; // bDynamic
    cells[7] = 0; // bForceToBeObject
    cells[8] = 0; // flags
    cells[9] = 0; // owner / callback handle
    cells[10] = token as u64;
    cells
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScenePose {
    pub pos: [f32; 3],
    /// Entity Euler rotation `(pitch, roll, yaw)` for `SET_ENTITY_ROTATION` order 2.
    pub rot: [f32; 3],
}

#[inline]
fn pack_xy(x: f32, y: f32) -> u64 {
    (x.to_bits() as u64) | ((y.to_bits() as u64) << 32)
}

#[inline]
fn unpack_vec3(lo: u64, hi: u64) -> [f32; 3] {
    [
        f32::from_bits(lo as u32),
        f32::from_bits((lo >> 32) as u32),
        f32::from_bits(hi as u32),
    ]
}

pub fn signature(build: Build) -> u64 {
    let finish = build.finish.map_or(u32::MAX, |v| v as u32);
    let hush = (build.view.hash as u64) | ((finish as u64) << 32);
    hush ^ build.view.bits.rotate_left(17) ^ build.view.bits
}

/// Desired component hashes for a weapon draft: factory stock per slot, custom
/// parts from the draft, then finish material/colour components.
pub fn desired_components(weapon: u32, parts: &[u32], finish: Option<usize>) -> Vec<u32> {
    use std::collections::BTreeMap;
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for &(w, slot, hash) in STOCKS {
        if w == weapon && hash != 0 {
            map.insert(slot, hash);
        }
    }
    for &part in parts {
        if let Some(c) = COMPONENTS.iter().find(|c| c.hash == part) {
            map.insert(c.slot, part);
        }
    }
    if let Some(index) = finish
        && finish_meta::supported(weapon)
        && index < finish_meta::COUNT
    {
        for (slot, part) in finish_meta::components(weapon, index) {
            if part == 0 {
                map.remove(&slot);
            } else {
                map.insert(slot, part);
            }
        }
    }
    let mut out: Vec<u32> = map.into_values().filter(|&h| h != 0).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// All component hashes that could be fitted to `weapon` for readback/delta.
pub fn universe_components(weapon: u32, choices: &[usize]) -> Vec<u32> {
    let mut out = Vec::new();
    for &idx in choices {
        if let Some(c) = COMPONENTS.get(idx) {
            out.push(c.hash);
        }
    }
    for &(w, _slot, hash) in STOCKS {
        if w == weapon && hash != 0 {
            out.push(hash);
        }
    }
    if finish_meta::supported(weapon) {
        for i in 0..finish_meta::COUNT {
            for (_slot, part) in finish_meta::components(weapon, i) {
                if part != 0 {
                    out.push(part);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Returns `(to_add, to_remove)` as sorted hashes.
pub fn component_delta(current: &[u32], desired: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut cur = current.to_vec();
    cur.sort_unstable();
    cur.dedup();
    let mut want = desired.to_vec();
    want.sort_unstable();
    want.dedup();
    let add = want.iter().copied().filter(|h| !cur.contains(h)).collect();
    let remove = cur.iter().copied().filter(|h| !want.contains(h)).collect();
    (add, remove)
}

/// 1.0.2.1 script array shared by create (+0x20) and component add
/// (count +0x08, stride +0x10, u32 hashes at +0x28; stride 8).
#[repr(C, align(16))]
struct ScriptList {
    reserved: u64,
    count: u32,
    capacity: u32,
    step: u32,
    padding: [u32; 5],
    hashes: [u64; 64],
}

impl ScriptList {
    fn new() -> Self {
        Self {
            reserved: 0,
            count: 0,
            capacity: 64,
            step: 8,
            padding: [0; 5],
            hashes: [0; 64],
        }
    }
    fn push(&mut self, hash: u32) -> bool {
        if self.count as usize >= self.hashes.len() {
            return false;
        }
        self.hashes[self.count as usize] = hash as u64;
        self.count += 1;
        true
    }
}

// ---------------------------------------------------------------------------
// Token discovery (current script program's type table)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokenPoll {
    Found(u32),
    Pending,
    NotFound,
}

#[derive(Clone, Copy)]
struct ProgramInfo {
    slot: i32,
    prog: usize,
    tab: usize,
    count: u32,
}

unsafe fn program_via_block(block: usize, base: usize, image_size: usize) -> Option<usize> {
    let ctx = unsafe { read_ptr(block + 0x1478)? };
    if ctx < 0x10000 {
        return None;
    }
    let vtbl = unsafe { read_ptr(ctx)? };
    if vtbl < base || vtbl >= base.saturating_add(image_size).saturating_sub(0x28) {
        return None;
    }
    let getter = unsafe { read_ptr(vtbl + 0x20)? };
    if getter < base || getter >= base.saturating_add(image_size) {
        return None;
    }
    let fn_get: unsafe extern "C-unwind" fn(usize) -> usize =
        unsafe { core::mem::transmute(getter) };
    let prog = unsafe { fn_get(ctx) };
    if prog < 0x10000 {
        return None;
    }
    let count = unsafe { read_u32(prog + 0x144) }?;
    let tab = unsafe { read_ptr(prog + 0x148)? };
    if count == 0 || count > 64 || tab < 0x10000 {
        return None;
    }
    let mut probe = [0u8; 24];
    unsafe { read_bytes(tab, &mut probe) }.then_some(prog)
}

unsafe fn find_current_program(base: usize, image_size: usize, slot_cache: &mut i32) -> Option<ProgramInfo> {
    // Prefer the slot the pin helper itself uses (VISE title_tls_slot), then
    // the last valid slot, and only then scan all Windows TLS slots (DLL-mapped
    // hosts may place the title at a non-zero slot).
    if let Some((slot, _)) = unsafe { title_tls_slot(base) } {
        if let Some(info) = unsafe { program_via_tls_slot(base, image_size, slot) } {
            *slot_cache = slot;
            return Some(info);
        }
    }
    if *slot_cache >= 0 {
        if let Some(info) = unsafe { program_via_tls_slot(base, image_size, *slot_cache) } {
            return Some(info);
        }
        *slot_cache = -1;
    }
    for slot in 0..128i32 {
        if let Some(info) = unsafe { program_via_tls_slot(base, image_size, slot) } {
            *slot_cache = slot;
            return Some(info);
        }
    }
    None
}

#[derive(Clone, Copy)]
struct TokenScanner {
    slot_cache: i32,
    cached_token: u32,
    cached_prog: usize,
    cached_tab: usize,
    cached_count: u32,
    scan_prog: usize,
    scan_tab: usize,
    scan_count: u32,
    range_idx: u32,
    next: u32,
    done: bool,
    absent_valid: bool,
    absent_prog: usize,
    absent_tab: usize,
    absent_count: u32,
}

impl TokenScanner {
    const fn new() -> Self {
        Self {
            slot_cache: -1,
            cached_token: 0,
            cached_prog: 0,
            cached_tab: 0,
            cached_count: 0,
            scan_prog: 0,
            scan_tab: 0,
            scan_count: 0,
            range_idx: 0,
            next: 0,
            done: false,
            absent_valid: false,
            absent_prog: 0,
            absent_tab: 0,
            absent_count: 0,
        }
    }

    unsafe fn poll(&mut self, base: usize, image_size: usize) -> TokenPoll {
        let Some(info) = (unsafe { find_current_program(base, image_size, &mut self.slot_cache) })
        else {
            return TokenPoll::Pending;
        };
        if let Some(found) = self.cache_lookup(info.prog, info.tab, info.count) {
            return found;
        }
        if self.absent_valid
            && self.absent_prog == info.prog
            && self.absent_tab == info.tab
            && self.absent_count == info.count
        {
            return TokenPoll::NotFound;
        }
        if self.scan_prog != info.prog || self.scan_tab != info.tab || self.scan_count != info.count {
            self.scan_prog = info.prog;
            self.scan_tab = info.tab;
            self.scan_count = info.count;
            self.range_idx = 0;
            self.next = 0;
            self.done = false;
        }
        if self.done {
            self.mark_absent(info.prog, info.tab, info.count);
            return TokenPoll::NotFound;
        }
        const REC_STRIDE: usize = 136;
        const BATCH: u32 = 64;
        let mut budget = TOKEN_SCAN_BUDGET;
        let limit = info.count.min(64);
        let mut buf = [0u8; (BATCH as usize) * REC_STRIDE];
        while budget > 0 {
            if self.range_idx >= limit {
                self.done = true;
                self.mark_absent(info.prog, info.tab, info.count);
                return TokenPoll::NotFound;
            }
            let mut ent = [0u8; 24];
            if !unsafe { read_bytes(info.tab + self.range_idx as usize * 24, &mut ent) } {
                self.range_idx += 1;
                self.next = 0;
                continue;
            }
            let module = u64::from_le_bytes(ent[0..8].try_into().unwrap()) as usize;
            let base_token = u32::from_le_bytes(ent[16..20].try_into().unwrap());
            let end_token = u32::from_le_bytes(ent[20..24].try_into().unwrap());
            if module < 0x10000 || end_token <= base_token || end_token - base_token > 200_000 {
                self.range_idx += 1;
                self.next = 0;
                continue;
            }
            let Some(recs) = (unsafe { read_ptr(module + 0x30) }).filter(|&p| p >= 0x10000) else {
                self.range_idx += 1;
                self.next = 0;
                continue;
            };
            if self.next < base_token {
                self.next = base_token;
            }
            if self.next >= end_token {
                self.range_idx += 1;
                self.next = 0;
                continue;
            }
            let first = self.next;
            let n = BATCH.min(end_token - first).min(budget).max(1);
            let block = recs + (first - base_token) as usize * REC_STRIDE;
            let bytes = &mut buf[..n as usize * REC_STRIDE];
            if !unsafe { read_bytes(block, bytes) } {
                self.range_idx += 1;
                self.next = 0;
                continue;
            }
            for t in 0..n as usize {
                let at = t * REC_STRIDE + 0x10;
                let hash = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
                if hash == OBJECT_TASK_TYPE_HASH {
                    let token = first + t as u32;
                    self.cached_token = token;
                    self.cached_prog = info.prog;
                    self.cached_tab = info.tab;
                    self.cached_count = info.count;
                    return TokenPoll::Found(token);
                }
            }
            self.next = first + n;
            budget = budget.saturating_sub(n);
            if self.next >= end_token {
                self.range_idx += 1;
                self.next = 0;
            }
        }
        TokenPoll::Pending
    }

    fn cache_lookup(&self, prog: usize, tab: usize, count: u32) -> Option<TokenPoll> {
        if self.cached_token != 0
            && self.cached_prog == prog
            && self.cached_tab == tab
            && self.cached_count == count
        {
            Some(TokenPoll::Found(self.cached_token))
        } else {
            None
        }
    }

    fn mark_absent(&mut self, prog: usize, tab: usize, count: u32) {
        self.absent_valid = true;
        self.absent_prog = prog;
        self.absent_tab = tab;
        self.absent_count = count;
    }
}

// ---------------------------------------------------------------------------
// Script-thread submission context
// ---------------------------------------------------------------------------
//
// A live `scrThread` only has a valid current frame / program while the title's
// script interpreter is running it. `_CREATE_WEAPON_OBJECT_ASYNC` captures that
// context in the job request it queues and the game's async-task manager
// validates it before running the job; submitting from ViceHook's menu fiber
// between script ticks leaves the task at status 3 forever. Hook the entry of
// `scrThread_interp` (1.0.2.1 RVA 0x03DE2550, same frame VISE dispatches from)
// and perform the create there, before the original function runs.

// ViceHook 0.3.4 nativeCall refuses calls outside SwitchToFiber and returns
// its zeroed buffer. Use a private, synchronous call context only at VM entry.
const RVA_CREATE_HANDLER: usize = 0x04A8_03B0;
const CREATE_HEAD: [u8; 18] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xB0, 0, 0, 0,
    0x83, 0x79, 0x10, 0,
];
// call 0x04AB7250; mov rcx,[rsi+8]; mov [rcx],rax
const CREATE_RETURN: [u8; 12] = [
    0xE8, 0x49, 0x6E, 0x03, 0, 0x48, 0x8B, 0x4E, 0x08, 0x48, 0x89, 0x01,
];

#[repr(C)]
struct CreateCall {
    args: *mut u64,
    result: *mut u64,
    arg_count: i32,
    return_count: i32,
}

type CreateHandler = unsafe extern "win64" fn(*mut CreateCall);

unsafe fn call_create_handler(handler: CreateHandler, cells: &mut [u64]) -> usize {
    let mut result = [0u64; 4];
    let mut call = CreateCall {
        args: cells.as_mut_ptr(),
        result: result.as_mut_ptr(),
        arg_count: cells.len() as i32,
        return_count: result.len() as i32,
    };
    unsafe { handler(&mut call) };
    result[0] as usize
}

const RVA_SCR_THREAD_INTERP: usize = 0x03DE_2550;
const SCR_INTERP_PROLOGUE: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55]; // push r15; push r14; push r13
const SCRIPT_HOOK_OFF: u8 = 0;
const SCRIPT_HOOK_ON: u8 = 1;
const SCRIPT_HOOK_FAILED: u8 = 2;

// Self-verified wire table for the 0x4AB7250 job registration (diagnostic only).
const RVA_WIRE_COUNT: usize = 0x0A4A_02A4;
const RVA_WIRE_PTR: usize = 0x0A4A_02A8;
const WIRE_ENTRY_STRIDE: usize = 0x30;
const RVA_JOB_MANAGER: usize = 0x0AAE_3868;
const RVA_JOB_POOL: usize = 0x0926_A9A0;
const EMPTY_POOL: u32 = 0x1fffe;

static SCRIPT_HOOK_STATE: AtomicU8 = AtomicU8::new(SCRIPT_HOOK_OFF);
static SCRIPT_HOOK_TRAMP: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_HOOK_BUSY: AtomicBool = AtomicBool::new(false);

static SCRIPT_CREATE_WANTED: AtomicBool = AtomicBool::new(false);
static SCRIPT_FIBER_TID: AtomicU32 = AtomicU32::new(0);
static SCRIPT_FIBER_TABLE: AtomicUsize = AtomicUsize::new(0);
static LAST_SKIPPED_GEN: AtomicU64 = AtomicU64::new(0);
static SCRIPT_CREATE_WEAPON: AtomicU32 = AtomicU32::new(0);
static SCRIPT_CREATE_SIG: AtomicU64 = AtomicU64::new(0);
static SCRIPT_CREATE_GEN: AtomicU64 = AtomicU64::new(0);
static SCRIPT_REQ_GEN_COUNTER: AtomicU64 = AtomicU64::new(0);

static SCRIPT_OBJECT_WANTED: AtomicBool = AtomicBool::new(false);
static SCRIPT_OBJECT_GEN: AtomicU64 = AtomicU64::new(0);
static SCRIPT_OBJECT_COUNTER: AtomicU64 = AtomicU64::new(0);
static LAST_SKIPPED_OBJECT_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BackdropTask {
    holder: TaskHolder,
    strong: u32,
    tls_slot: i32,
    task_ptr: usize,
    started_ms: u64,
}

#[derive(Clone, Copy)]
struct ScriptObjectResult {
    generation: u64,
    kind: ScriptObjectOutcome,
}

#[derive(Clone, Copy)]
enum ScriptObjectOutcome {
    Created(BackdropTask),
    Failed(&'static str),
}

static SCRIPT_OBJECT_RESULT: Mutex<Option<ScriptObjectResult>> = Mutex::new(None);
static SCRIPT_OBJECT_POS: Mutex<Option<[f32; 3]>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct ScriptCreateResult {
    generation: u64,
    kind: ScriptCreateOutcome,
}

#[derive(Clone, Copy)]
enum ScriptCreateOutcome {
    Created(ActiveTask),
    Failed(&'static str),
    Retry,
}

static SCRIPT_CREATE_RESULT: Mutex<Option<ScriptCreateResult>> = Mutex::new(None);
static SCRIPT_TOKEN_CACHE: Mutex<Vec<(usize, usize, u32, u32)>> = Mutex::new(Vec::new());
static SCRIPT_CREATE_POSE: Mutex<Option<ScenePose>> = Mutex::new(None);

mod hook_ffi {
    use core::ffi::c_void;
    pub const PAGE_EXECUTE_READ: u32 = 0x20;
    pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const MEM_COMMIT: u32 = 0x1000;
    pub const MEM_RESERVE: u32 = 0x2000;
    pub const MEM_FREE: u32 = 0x10000;

    #[repr(C)]
    pub struct MemoryBasicInformation {
        pub base_address: *mut c_void,
        pub allocation_base: *mut c_void,
        pub allocation_protect: u32,
        pub partition_id: u16,
        pub _pad: u16,
        pub region_size: usize,
        pub state: u32,
        pub protect: u32,
        pub region_type: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn VirtualProtect(
            address: *mut c_void,
            size: usize,
            new_protect: u32,
            old_protect: *mut u32,
        ) -> i32;
        pub fn VirtualQuery(
            address: *const c_void,
            buffer: *mut MemoryBasicInformation,
            length: usize,
        ) -> usize;
        pub fn VirtualAlloc(
            address: *mut c_void,
            size: usize,
            alloc_type: u32,
            protect: u32,
        ) -> *mut c_void;
        pub fn FlushInstructionCache(
            process: *mut c_void,
            base: *const c_void,
            size: usize,
        ) -> i32;
    }
}

fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut u8> {
    use hook_ffi::*;
    const GRANULARITY: usize = 0x10000;
    const MAX_DIST: usize = 0x7000_0000;
    let try_range = |start: usize, end: usize| -> Option<*mut u8> {
        let mut cur = (start + GRANULARITY - 1) & !(GRANULARITY - 1);
        while cur < end {
            let mut mbi: MemoryBasicInformation = unsafe { core::mem::zeroed() };
            let got = unsafe {
                VirtualQuery(
                    cur as *const core::ffi::c_void,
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
                            candidate as *mut core::ffi::c_void,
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
    if let Some(p) = try_range(
        near_base.saturating_add(image_size),
        near_base.saturating_add(MAX_DIST),
    ) {
        return Some(p);
    }
    let below_start = near_base.saturating_sub(MAX_DIST).max(0x1000_0000);
    let below_end = near_base.saturating_sub(GRANULARITY);
    try_range(below_start, below_end)
}

type ScrThreadInterpFn = unsafe extern "win64" fn(usize);

/// Every script thread passes through `hooked_script_interp`.
pub fn script_hook_on() -> bool {
    SCRIPT_HOOK_STATE.load(Ordering::Acquire) == SCRIPT_HOOK_ON
}

unsafe extern "win64" fn hooked_script_interp(thread: usize) {
    let _ = std::panic::catch_unwind(|| unsafe { crate::tabs::world::missions::on_script_entry(thread) });
    if (SCRIPT_CREATE_WANTED.load(Ordering::Acquire) || SCRIPT_OBJECT_WANTED.load(Ordering::Acquire))
        && !SCRIPT_HOOK_BUSY.swap(true, Ordering::AcqRel)
        && SCRIPT_HOOK_STATE.load(Ordering::Acquire) == SCRIPT_HOOK_ON
    {
        let _ = std::panic::catch_unwind(|| unsafe { on_script_thread_entry(thread) });
        SCRIPT_HOOK_BUSY.store(false, Ordering::Release);
    }
    let tramp = SCRIPT_HOOK_TRAMP.load(Ordering::Acquire);
    if tramp != 0 {
        let orig: ScrThreadInterpFn = unsafe { core::mem::transmute(tramp) };
        unsafe { orig(thread) };
    }
}

unsafe fn install_script_hook(base: usize, image_size: usize) -> Result<(), String> {
    use hook_ffi::*;
    match SCRIPT_HOOK_STATE.load(Ordering::Acquire) {
        SCRIPT_HOOK_ON => return Ok(()),
        SCRIPT_HOOK_FAILED => return Err("already failed".into()),
        _ => {}
    }
    if RVA_SCR_THREAD_INTERP + SCR_INTERP_PROLOGUE.len() > image_size {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("image_small".into());
    }
    let mut code = [0u8; 0x52 + CREATE_RETURN.len()];
    if RVA_CREATE_HANDLER + code.len() > image_size
        || !unsafe { read_bytes(base + RVA_CREATE_HANDLER, &mut code) }
        || !code.starts_with(&CREATE_HEAD)
        || !code.ends_with(&CREATE_RETURN)
    {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("create_handler_mismatch".into());
    }
    let addr = base + RVA_SCR_THREAD_INTERP;
    let mut actual = [0u8; 8];
    if !unsafe { read_bytes(addr, &mut actual) } {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("unreadable_prologue".into());
    }
    if actual[..SCR_INTERP_PROLOGUE.len()] != SCR_INTERP_PROLOGUE {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("prologue_mismatch".into());
    }
    let Some(page) = alloc_near_page(base, image_size) else {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("no_near_page".into());
    };
    // [0x00] relay: jmp qword ptr [rip+0]; dq hooked_script_interp
    let mut relay = [0u8; 14];
    relay[0..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    relay[6..14].copy_from_slice(&(hooked_script_interp as *const () as u64).to_le_bytes());
    unsafe { core::ptr::copy_nonoverlapping(relay.as_ptr(), page, relay.len()) };
    // [0x20] trampoline: replaced 6 prologue bytes; jmp qword ptr [rip+0]; dq addr+6
    let tramp = unsafe { page.add(0x20) };
    let mut tb = [0u8; 20];
    tb[..SCR_INTERP_PROLOGUE.len()].copy_from_slice(&actual[..SCR_INTERP_PROLOGUE.len()]);
    tb[6..12].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    tb[12..20].copy_from_slice(&((addr + 6) as u64).to_le_bytes());
    unsafe { core::ptr::copy_nonoverlapping(tb.as_ptr(), tramp, tb.len()) };
    let mut old_prot = 0u32;
    if unsafe {
        VirtualProtect(
            page as *mut core::ffi::c_void,
            0x1000,
            PAGE_EXECUTE_READ,
            &mut old_prot,
        )
    } == 0
    {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("protect_page".into());
    }
    unsafe {
        FlushInstructionCache(
            GetCurrentProcess().0 as *mut core::ffi::c_void,
            page as *const core::ffi::c_void,
            0x40,
        );
    }
    let diff = (page as i64) - ((addr + 5) as i64);
    let Ok(rel) = i32::try_from(diff) else {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("rel32_unreachable".into());
    };
    let mut patched = [0u8; 8];
    patched.copy_from_slice(&actual);
    patched[0] = 0xE9;
    patched[1..5].copy_from_slice(&rel.to_le_bytes());
    patched[5] = 0x90; // keep the 6-byte prologue boundary (3 pushes)
    let mut ignored = 0u32;
    if unsafe {
        VirtualProtect(
            addr as *mut core::ffi::c_void,
            8,
            PAGE_EXECUTE_READWRITE,
            &mut ignored,
        )
    } == 0
    {
        SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_FAILED, Ordering::Release);
        return Err("protect_target".into());
    }
    SCRIPT_HOOK_TRAMP.store(tramp as usize, Ordering::Release);
    unsafe { core::ptr::write_unaligned(addr as *mut u64, u64::from_le_bytes(patched)) };
    let mut restored = 0u32;
    unsafe {
        let _ = VirtualProtect(
            addr as *mut core::ffi::c_void,
            8,
            ignored,
            &mut restored,
        );
        FlushInstructionCache(
            GetCurrentProcess().0 as *mut core::ffi::c_void,
            addr as *const core::ffi::c_void,
            8,
        );
    }
    SCRIPT_HOOK_STATE.store(SCRIPT_HOOK_ON, Ordering::Release);
    Ok(())
}

#[derive(Clone, Copy, Debug, Default)]
struct PinContext {
    tid: u32,
    fiber_tid: u32,
    title_tid: u32,
    ctx_slot: i32,
    title_slot: i32,
    block: usize,
    ctx: usize,
    vm: u8,
    frame: usize,
    owner: usize,
    handler: usize,
    heap: usize,
    table: usize,
    fiber_table: usize,
    stride: u32,
}

impl std::fmt::Display for PinContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "tid={} fiber_tid={} title_tid={} ctx_slot={} heap_slot={} block=0x{:x} ctx=0x{:x} vm={} frame=0x{:x} owner=0x{:x} handler=0x{:x} heap=0x{:x} table=0x{:x} fiber_table=0x{:x} stride={}",
            self.tid, self.fiber_tid, self.title_tid, self.ctx_slot, self.title_slot,
            self.block, self.ctx, self.vm, self.frame, self.owner, self.handler,
            self.heap, self.table, self.fiber_table, self.stride)
    }
}

impl PinContext {
    // The pin helper reads the owner from the current VM and allocates in
    // this GC table. Do not hand a handle from a different table to the fiber.
    fn check_entry(&self, thread: usize) -> Result<(), &'static str> {
        if self.title_slot < 0 || self.title_slot != self.ctx_slot {
            return Err("pin_tls_mismatch");
        }
        if self.ctx < 0x10000 || self.ctx != thread || self.title_tid == u32::MAX {
            return Err("no_script_context");
        }
        if self.vm != 1 || self.frame < 0x10000 {
            return Err("no_running_frame");
        }
        if self.owner < 0x10000 || self.handler < 0x10000 {
            return Err("no_script_handler");
        }
        if self.table < 0x10000 || !(8..=0x1000).contains(&self.stride) {
            return Err("no_gc_table");
        }
        if self.fiber_table != 0 && self.table != self.fiber_table {
            return Err("fiber_table_mismatch");
        }
        Ok(())
    }
}

unsafe fn tls_block(slot: i32) -> Option<usize> {
    let tls = unsafe { tls_array() };
    if !(0..128).contains(&slot) || !unsafe { looks_like_tls_array(tls) } {
        return None;
    }
    unsafe { read_ptr(tls + slot as usize * 8) }.filter(|&b| b >= 0x10000)
}

unsafe fn pin_context(base: usize) -> PinContext {
    let title_slot = unsafe { title_tls_slot(base) }.map_or(-1, |s| s.0);
    let ctx_slot = unsafe { pin_tls_slot(base, PIN_CONTEXT_LOAD_OFFSET) }.map_or(-1, |s| s.0);
    let block = unsafe { tls_block(title_slot) }.unwrap_or(0);
    let ctx_block = if ctx_slot == title_slot { block } else {
        unsafe { tls_block(ctx_slot) }.unwrap_or(0)
    };
    let ptr = |p: usize, offset| unsafe { read_ptr(p.saturating_add(offset)) }.unwrap_or(0);
    let ctx = ptr(ctx_block, 0x1478);
    let owner = ptr(ctx, 8);
    let heap = ptr(block, 0x1470);
    PinContext {
        tid: unsafe { GetCurrentThreadId() },
        fiber_tid: SCRIPT_FIBER_TID.load(Ordering::Acquire),
        title_tid: unsafe { read_u32(block.saturating_add(0x1454)) }.unwrap_or(u32::MAX),
        ctx_slot,
        title_slot,
        block,
        ctx,
        vm: unsafe { read_u32(ctx.saturating_add(0x10)) }.unwrap_or(0) as u8,
        frame: ptr(ctx, 0x48),
        owner,
        handler: ptr(owner, 0x378),
        heap,
        table: ptr(heap, 0x1610),
        fiber_table: SCRIPT_FIBER_TABLE.load(Ordering::Acquire),
        stride: unsafe { read_u32(heap.saturating_add(0x161c)) }.unwrap_or(0),
    }
}

// Called only after checking the matching, running frame. GetProgram walks
// the frame stack, which can already be popped after the interpreter returns.
unsafe fn program_for_thread(
    base: usize,
    image_size: usize,
    slot: i32,
    ctx: usize,
) -> Option<ProgramInfo> {
    let vtbl = unsafe { read_ptr(ctx)? };
    if vtbl < base || vtbl >= base.saturating_add(image_size).saturating_sub(0x28) {
        return None;
    }
    let getter = unsafe { read_ptr(vtbl + 0x20)? };
    if getter < base || getter >= base.saturating_add(image_size) {
        return None;
    }
    let fn_get: unsafe extern "C-unwind" fn(usize) -> usize =
        unsafe { core::mem::transmute(getter) };
    let prog = unsafe { fn_get(ctx) };
    if prog < 0x10000 {
        return None;
    }
    let count = unsafe { read_u32(prog + 0x144) }?;
    let tab = unsafe { read_ptr(prog + 0x148)? };
    if count == 0 || count > 64 || tab < 0x10000 {
        return None;
    }
    let mut probe = [0u8; 24];
    unsafe { read_bytes(tab, &mut probe) }.then_some(ProgramInfo { slot, prog, tab, count })
}

unsafe fn scan_program_token_sync(info: &ProgramInfo, base: usize) -> u32 {
    const REC_STRIDE: usize = 136;
    const BATCH: usize = 64;
    {
        let cache = SCRIPT_TOKEN_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for &(prog, tab, count, token) in cache.iter() {
            if prog == info.prog && tab == info.tab && count == info.count {
                return token;
            }
        }
    }
    let _ = base;
    let mut found = 0u32;
    let mut buf = [0u8; BATCH * REC_STRIDE];
    'ranges: for i in 0..info.count.min(64) {
        let mut ent = [0u8; 24];
        if !unsafe { read_bytes(info.tab + i as usize * 24, &mut ent) } {
            continue;
        }
        let module = u64::from_le_bytes(ent[0..8].try_into().unwrap()) as usize;
        let base_token = u32::from_le_bytes(ent[16..20].try_into().unwrap());
        let end_token = u32::from_le_bytes(ent[20..24].try_into().unwrap());
        if module < 0x10000 || end_token <= base_token || end_token - base_token > 200_000 {
            continue;
        }
        let Some(recs) = (unsafe { read_ptr(module + 0x30) }).filter(|&p| p >= 0x10000) else {
            continue;
        };
        let mut first = base_token;
        while first < end_token {
            let n = BATCH.min((end_token - first) as usize);
            let block = recs + (first - base_token) as usize * REC_STRIDE;
            if !unsafe { read_bytes(block, &mut buf[..n * REC_STRIDE]) } {
                break;
            }
            for t in 0..n {
                let at = t * REC_STRIDE + 0x10;
                let hash =
                    u64::from_le_bytes(buf[at..at + 8].try_into().unwrap());
                if hash == OBJECT_TASK_TYPE_HASH {
                    found = first + t as u32;
                    break 'ranges;
                }
            }
            first += n as u32;
        }
    }
    let mut cache = SCRIPT_TOKEN_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if cache.len() >= 256 {
        cache.clear();
    }
    cache.push((info.prog, info.tab, info.count, found));
    found
}

unsafe fn push_script_create_result(result: ScriptCreateResult) {
    let mut slot = SCRIPT_CREATE_RESULT
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *slot = Some(result);
}

fn take_script_create_result() -> Option<ScriptCreateResult> {
    let mut slot = SCRIPT_CREATE_RESULT
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    slot.take()
}

fn clear_script_create_request() {
    SCRIPT_CREATE_WANTED.store(false, Ordering::Release);
    SCRIPT_CREATE_GEN.store(0, Ordering::Release);
    // A completed submission owns a strong handle. Only the fiber may
    // consume the result, even if this request was cancelled.
    let mut pose = SCRIPT_CREATE_POSE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *pose = None;
}

fn clear_script_object_request() {
    SCRIPT_OBJECT_WANTED.store(false, Ordering::Release);
    SCRIPT_OBJECT_GEN.store(0, Ordering::Release);
    let mut pos = SCRIPT_OBJECT_POS
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *pos = None;
}

unsafe fn create_backdrop_task(
    base: usize,
    token: u32,
    pos: [f32; 3],
    context: PinContext,
) -> Result<BackdropTask, &'static str> {
    let mut cells = backdrop_cells(BACKDROP_MODEL_HASH, pos, token);
    let handler: CreateHandler = unsafe { core::mem::transmute(base + RVA_CREATE_OBJECT_HANDLER) };
    let task_ptr = unsafe { call_create_handler(handler, &mut cells) };
    let pin: PinFn = unsafe { core::mem::transmute(base + RVA_TASK_PIN) };
    let (holder, strong) = unsafe { pin_task(pin, task_ptr) }?;
    let pin_slot = if unsafe { resolve_strong(context.title_slot, strong) } == Some(task_ptr) {
        context.title_slot
    } else {
        unsafe { discover_strong_slot(strong, task_ptr) }
    };
    let tls_slot = if pin_slot >= 0 {
        pin_slot
    } else if context.title_slot >= 0 {
        context.title_slot
    } else {
        context.ctx_slot
    };
    Ok(BackdropTask { holder, strong, tls_slot, task_ptr, started_ms: now_ms() })
}

unsafe fn on_script_object_entry(thread: usize) {
    if !SCRIPT_OBJECT_WANTED.load(Ordering::Acquire) {
        return;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    let image_size = IMAGE_SIZE.load(Ordering::Acquire);
    if base == 0 || image_size == 0 {
        return;
    }
    let req_generation = SCRIPT_OBJECT_GEN.load(Ordering::Acquire);
    if req_generation == 0 {
        return;
    }
    let context = unsafe { pin_context(base) };
    let waiting = |reason: &str| {
        if LAST_SKIPPED_OBJECT_GEN.swap(req_generation, Ordering::Relaxed) != req_generation {
            log(format!(
                "weapons: action=preview3d stage=entry kind=backdrop thread=0x{thread:x} native_ran=false result=waiting reason={reason} {context}"
            ));
        }
    };
    if let Err(reason) = context.check_entry(thread) {
        return waiting(reason);
    }
    let Some(info) = (unsafe { program_for_thread(base, image_size, context.title_slot, thread) })
    else {
        return waiting("no_program");
    };
    let token = unsafe { scan_program_token_sync(&info, base) };
    if token == 0 {
        return waiting("no_task_token");
    }
    if SCRIPT_OBJECT_WANTED
        .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let pos = {
        let slot = SCRIPT_OBJECT_POS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *slot
    };
    let Some(pos) = pos else {
        return;
    };
    if SCRIPT_OBJECT_GEN.load(Ordering::Acquire) != req_generation {
        return;
    }
    let kind = match unsafe { create_backdrop_task(base, token, pos, context) } {
        Ok(task) => ScriptObjectOutcome::Created(task),
        Err(reason) => ScriptObjectOutcome::Failed(reason),
    };
    let mut slot = SCRIPT_OBJECT_RESULT
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *slot = Some(ScriptObjectResult { generation: req_generation, kind });
}

fn take_script_object_result() -> Option<ScriptObjectResult> {
    let mut slot = SCRIPT_OBJECT_RESULT
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    slot.take()
}

unsafe fn on_script_thread_entry(thread: usize) {
    if SCRIPT_OBJECT_WANTED.load(Ordering::Acquire)
        && !SCRIPT_CREATE_WANTED.load(Ordering::Acquire)
    {
        unsafe { on_script_object_entry(thread) };
        return;
    }
    if !SCRIPT_CREATE_WANTED.load(Ordering::Acquire) {
        return;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    let image_size = IMAGE_SIZE.load(Ordering::Acquire);
    if base == 0 || image_size == 0 {
        return;
    }
    let req_weapon = SCRIPT_CREATE_WEAPON.load(Ordering::Acquire);
    let req_sig = SCRIPT_CREATE_SIG.load(Ordering::Acquire);
    let req_generation = SCRIPT_CREATE_GEN.load(Ordering::Acquire);
    if req_generation == 0 {
        return;
    }
    let target = read_target();
    if !target.active || target.build.view.hash != req_weapon || target.sig() != req_sig {
        if SCRIPT_CREATE_WANTED
            .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            push_script_create_result(ScriptCreateResult {
                generation: req_generation,
                kind: ScriptCreateOutcome::Retry,
            });
        }
        return;
    }
    let context = unsafe { pin_context(base) };
    let waiting = |reason: &str| {
        if LAST_SKIPPED_GEN.swap(req_generation, Ordering::Relaxed) != req_generation {
            log(format!(
                "weapons: action=preview3d stage=entry weapon=0x{req_weapon:08X} thread=0x{thread:x} native_ran=false result=waiting reason={reason} {context}"
            ));
        }
    };
    if let Err(reason) = context.check_entry(thread) {
        return waiting(reason);
    }
    let Some(info) = (unsafe {
        program_for_thread(base, image_size, context.title_slot, thread)
    }) else {
        return waiting("no_program");
    };
    let token = unsafe { scan_program_token_sync(&info, base) };
    if token == 0 {
        return waiting("no_task_token");
    }
    if SCRIPT_CREATE_WANTED
        .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let pose = {
        let slot = SCRIPT_CREATE_POSE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *slot
    };
    let Some(pose) = pose else {
        return;
    };
    if SCRIPT_CREATE_GEN.load(Ordering::Acquire) != req_generation {
        return;
    }
    let outcome = match unsafe {
        create_weapon_object(
            base,
            &target,
            token,
            info.slot,
            pose,
            Some((context, info.prog)),
        )
    } {
        Ok(task) => ScriptCreateOutcome::Created(task),
        Err(reason) => ScriptCreateOutcome::Failed(reason),
    };
    push_script_create_result(ScriptCreateResult {
        generation: req_generation,
        kind: outcome,
    });
}

// ---------------------------------------------------------------------------
// Runtime state (single-threaded, fiber-owned)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Target {
    active: bool,
    build: Build,
    pose: UserPose,
    since_ms: u64,
    seq: u64,
}

impl Target {
    fn hidden() -> Self {
        Self {
            active: false,
            build: Build::default(),
            pose: UserPose::default(),
            since_ms: 0,
            seq: 0,
        }
    }
    fn sig(&self) -> u64 {
        signature(self.build)
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TaskHolder([u64; 4]);

#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EntityHandle([u64; 2]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldEntity {
    weapon: u32,
    sig: u64,
    entity: [u64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Preparing { weapon: u32, sig: u64, started_ms: u64 },
    Creating { weapon: u32, sig: u64, started_ms: u64 },
    Showing { weapon: u32, sig: u64, entity: [u64; 2] },
    Failed { weapon: u32, sig: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    None,
    StartPrepare { weapon: u32, sig: u64, keep: Option<[u64; 2]> },
    RetireTask,
    TeardownEntity { entity: [u64; 2] },
    ApplyParts { entity: [u64; 2], sig: u64 },
}

struct Controller {
    phase: Phase,
    /// Previously displayed live weapon kept on screen while the next target
    /// is debounced/prepared/created. Swapped out only when the new entity is
    /// ready (or torn down on failure/close), so switching never flashes 2D.
    held: Option<HeldEntity>,
}

impl Controller {
    const fn new() -> Self {
        Self { phase: Phase::Idle, held: None }
    }

    /// Entity currently visible to the player, including the previous weapon
    /// held during a switch.
    fn displayed(&self) -> Option<HeldEntity> {
        match self.phase {
            Phase::Showing { weapon, sig, entity } => Some(HeldEntity { weapon, sig, entity }),
            _ => self.held,
        }
    }

    fn active_entity(&self) -> Option<[u64; 2]> {
        self.displayed().map(|h| h.entity)
    }

    fn held_entity(&self) -> Option<[u64; 2]> {
        self.held.map(|h| h.entity)
    }

    fn step(&mut self, target: Target, now: u64, rest_ms: u64) -> Action {
        if !target.active || target.build.view.hash == 0 {
            match self.phase {
                Phase::Showing { entity, .. } => {
                    self.phase = Phase::Idle;
                    self.held = None;
                    return Action::TeardownEntity { entity };
                }
                Phase::Creating { .. } => {
                    self.phase = Phase::Idle;
                    if let Some(old) = self.held.take() {
                        return Action::TeardownEntity { entity: old.entity };
                    }
                    return Action::RetireTask;
                }
                Phase::Preparing { .. } | Phase::Idle => {
                    self.phase = Phase::Idle;
                    if let Some(old) = self.held.take() {
                        return Action::TeardownEntity { entity: old.entity };
                    }
                    return Action::None;
                }
                Phase::Failed { .. } => {
                    self.phase = Phase::Idle;
                    self.held = None;
                    return Action::None;
                }
            }
        }
        let sig = target.sig();
        let weapon = target.build.view.hash;
        match self.phase {
            Phase::Idle => {
                if now.saturating_sub(target.since_ms) < rest_ms {
                    Action::None
                } else {
                    self.phase = Phase::Preparing { weapon, sig, started_ms: now };
                    Action::StartPrepare { weapon, sig, keep: self.held.map(|h| h.entity) }
                }
            }
            Phase::Failed { sig: failed_sig, .. } => {
                if failed_sig == sig {
                    Action::None
                } else {
                    self.phase = Phase::Idle;
                    self.step(target, now, rest_ms)
                }
            }
            Phase::Preparing { weapon: pw, sig: ps, started_ms } => {
                if pw != weapon {
                    if now.saturating_sub(target.since_ms) < rest_ms {
                        Action::None
                    } else {
                        self.phase = Phase::Preparing { weapon, sig, started_ms: now };
                        Action::StartPrepare { weapon, sig, keep: self.held.map(|h| h.entity) }
                    }
                } else {
                    if ps != sig {
                        self.phase = Phase::Preparing { weapon: pw, sig, started_ms };
                    }
                    Action::None
                }
            }
            Phase::Creating { weapon: cw, sig: cs, started_ms } => {
                if cw != weapon {
                    // Cancel the in-flight create; keep the previous weapon
                    // displayed through the debounce and next prepare.
                    self.phase = Phase::Idle;
                    Action::RetireTask
                } else {
                    if cs != sig {
                        self.phase = Phase::Creating { weapon: cw, sig, started_ms };
                    }
                    Action::None
                }
            }
            Phase::Showing { weapon: sway, sig: ss, entity } => {
                if sway != weapon {
                    if now.saturating_sub(target.since_ms) < rest_ms {
                        // Debounce the next creation while the old weapon stays live.
                        Action::None
                    } else {
                        self.held = Some(HeldEntity { weapon: sway, sig: ss, entity });
                        self.phase = Phase::Preparing { weapon, sig, started_ms: now };
                        Action::StartPrepare { weapon, sig, keep: Some(entity) }
                    }
                } else if ss != sig {
                    self.phase = Phase::Showing { weapon: sway, sig, entity };
                    Action::ApplyParts { entity, sig }
                } else {
                    Action::None
                }
            }
        }
    }

    fn on_created(&mut self, weapon: u32, sig: u64, now: u64) {
        self.phase = Phase::Creating { weapon, sig, started_ms: now };
    }

    fn on_failed(&mut self, weapon: u32, sig: u64) {
        self.phase = Phase::Failed { weapon, sig };
        self.held = None;
    }

    fn on_task_done(&mut self, weapon: u32, sig: u64, entity: [u64; 2]) {
        self.phase = Phase::Showing { weapon, sig, entity };
        self.held = None;
    }

    fn on_entity_lost(&mut self, weapon: u32, sig: u64) {
        self.phase = Phase::Failed { weapon, sig };
        self.held = None;
    }
}

#[derive(Clone, Copy)]
struct ActiveTask {
    holder: TaskHolder,
    strong: u32,
    /// TLS slot whose strong-handle table pins this task (discovered after pin).
    tls_slot: i32,
    /// Slot/token/program diagnostics captured at submit time.
    token_slot: i32,
    pin_slot: i32,
    title_slot: i32,
    task_ptr: usize,
    pos: [f32; 3],
    heading: f32,
    started_ms: u64,
    last_diag_ms: u64,
    weapon: u32,
    sig: u64,
}

#[derive(Clone, Copy)]
struct RetiredTask {
    holder: TaskHolder,
    strong: u32,
    tls_slot: i32,
    active: bool,
}

#[derive(Clone, Copy)]
struct PendingDelete {
    entity: [u64; 2],
    requested_ms: u64,
    ticks: u32,
    retried: bool,
}

#[derive(Clone, Copy)]
enum TaskPoll {
    Running,
    Done([u64; 2]),
    Refused { status: u8, error: u64 },
    TimedOut,
}

#[derive(Clone, Copy)]
struct Backdrop {
    active: bool,
    model_requested: bool,
    started_ms: u64,
    model_loaded_logged: bool,
    want_sent: bool,
    req_generation: u64,
    request_started_ms: u64,
    pending: Option<BackdropTask>,
    entity: Option<[u64; 2]>,
    ready: bool,
    ready_logged: bool,
}

impl Backdrop {
    const fn new() -> Self {
        Self {
            active: false,
            model_requested: false,
            started_ms: 0,
            model_loaded_logged: false,
            want_sent: false,
            req_generation: 0,
            request_started_ms: 0,
            pending: None,
            entity: None,
            ready: false,
            ready_logged: false,
        }
    }

    fn has_resources(&self) -> bool {
        self.active
            || self.model_requested
            || self.want_sent
            || self.pending.is_some()
            || self.entity.is_some()
    }
}

struct Runtime {
    studio: Option<Studio>,
    /// Studio framing for the incoming weapon while the previous live weapon
    /// is still displayed. Promoted to `studio` on the ready swap.
    pending_studio: Option<Studio>,
    camera: Option<StudioCamera>,
    backdrop: Backdrop,
    ctrl: Controller,
    task: Option<ActiveTask>,
    pending_delete: [Option<PendingDelete>; 16],
    retired: [RetiredTask; 24],
    token: TokenScanner,
    applied_sig: u64,
    logged_finish: Option<usize>,
    parts_attempts: u8,
    parts_sig: u64,
    lost_retries: u8,
    logged_failure_sig: u64,
    req_generation: u64,
    bounds_wait_started: u64,
    /// Set once per workbench session if persistent backdrop creation fails;
    /// cleared when the workbench closes so a fresh session can retry.
    backdrop_blocked: Option<&'static str>,
}

impl Runtime {
    fn retire_raw(&mut self, holder: TaskHolder, strong: u32, tls_slot: i32) -> bool {
        if let Some(slot) = self.retired.iter_mut().find(|r| !r.active) {
            *slot = RetiredTask { holder, strong, tls_slot, active: true };
            true
        } else {
            false
        }
    }

    fn retire(&mut self, task: ActiveTask) {
        if !self.retire_raw(task.holder, task.strong, task.tls_slot) {
            log(format!("weapons: action=preview3d retire=full weapon=0x{:08X}", task.weapon));
        }
    }

    fn retire_backdrop(&mut self, task: BackdropTask) {
        if !self.retire_raw(task.holder, task.strong, task.tls_slot) {
            log(format!(
                "weapons: action=preview3d retire=full kind=backdrop task=0x{:x}",
                task.strong
            ));
        }
    }

    fn drain_cancelled_create(&mut self) {
        if let Some(ScriptCreateResult { kind: ScriptCreateOutcome::Created(task), .. }) =
            take_script_create_result()
        {
            self.retire(task);
        }
    }

    fn drain_stale_object(&mut self) {
        if let Some(ScriptObjectResult { kind: ScriptObjectOutcome::Created(task), .. }) =
            take_script_object_result()
        {
            self.retire_backdrop(task);
        }
    }

    const fn new() -> Self {
        Self {
            studio: None,
            pending_studio: None,
            camera: None,
            backdrop: Backdrop::new(),
            ctrl: Controller::new(),
            task: None,
            pending_delete: [None; 16],
            retired: [RetiredTask { holder: TaskHolder([0; 4]), strong: 0, tls_slot: -1, active: false }; 24],
            token: TokenScanner::new(),
            applied_sig: 0,
            logged_finish: None,
            parts_attempts: 0,
            parts_sig: 0,
            lost_retries: 0,
            logged_failure_sig: 0,
            req_generation: 0,
            bounds_wait_started: 0,
            backdrop_blocked: None,
        }
    }
}

static mut RUNTIME: Runtime = Runtime::new();
static LIVE_ENTITY_ACTIVE: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Fiber-side native operations
// ---------------------------------------------------------------------------

unsafe fn resolve_strong(tls_slot: i32, handle: u32) -> Option<usize> {
    if handle == 0 || !(0..128).contains(&tls_slot) {
        return None;
    }
    let blk = unsafe { tls_block(tls_slot)? };
    let heap = unsafe { read_ptr(blk + 0x1470)? };
    if heap < 0x10000 {
        return None;
    }
    unsafe { resolve_task_handle(heap, handle) }
}

// The wire's reference is a kind-0 GC handle. Our pin is kind 2.
// 0x1F7B3AD uses the low nibble for the table and bits 4..19 for the index.
unsafe fn resolve_task_handle(heap: usize, handle: u32) -> Option<usize> {
    let kind = handle & 0xf;
    if heap < 0x10000 || handle == 0 || !matches!(kind, 0 | 2) {
        return None;
    }
    let table = heap.checked_add(0x1590 + kind as usize * 0x40)?;
    let slots = unsafe { read_ptr(table)? };
    let stride = unsafe { read_u32(table.checked_add(0xc)?)? } as usize;
    if slots < 0x10000 || !(8..=0x1000).contains(&stride) {
        return None;
    }
    let entry = slots.checked_add(((handle >> 4) & 0xffff) as usize * stride)?;
    let tagged = unsafe { read_u64(entry)? };
    Some((tagged & 0x00ff_ffff_ffff_ffff) as usize)
}

type PinFn = unsafe extern "C-unwind" fn(*mut TaskHolder, *mut core::ffi::c_void);

unsafe fn pin_task(pin: PinFn, task: usize) -> Result<(TaskHolder, u32), &'static str> {
    if task == 0 {
        return Err("null_task");
    }
    if task < 0x10000 {
        return Err("invalid_task_ptr");
    }
    let mut probe = [0u8; 0x40];
    if !unsafe { read_bytes(task, &mut probe) } {
        return Err("unreadable_task");
    }
    let mut holder = TaskHolder([0; 4]);
    unsafe { pin(&mut holder, task as *mut core::ffi::c_void) };
    let strong = holder.0[0] as u32;
    if strong == 0 {
        return Err("zero_strong_handle");
    }
    Ok((holder, strong))
}

unsafe fn unpin_task(base: usize, holder: &mut TaskHolder) -> bool {
    let unpin: unsafe extern "C-unwind" fn(*mut TaskHolder, *mut core::ffi::c_void) =
        unsafe { core::mem::transmute(base + RVA_TASK_UNPIN) };
    unsafe { unpin(holder, core::ptr::null_mut()) };
    holder.0 = [0; 4];
    true
}

unsafe fn entity_exists(entity: [u64; 2]) -> bool {
    if entity[0] == 0 && entity[1] == 0 {
        return false;
    }
    unsafe { call_native(NAT_DOES_ENTITY_EXIST, &[entity[0], entity[1]]) }
        .is_some_and(|r| r[0] & 0xff != 0)
}

struct StudioCamera {
    handle: u64,
    started: u64,
    ready: bool,
}

unsafe fn camera_flag(hash: u64, args: &[u64]) -> bool {
    unsafe { call_native(hash, args) }.is_some_and(|r| r[0] & 0xff != 0)
}

impl StudioCamera {
    unsafe fn open(studio: Studio) -> Result<Self, &'static str> {
        // Respect cutscenes and other features already using a scripted cam.
        if !unsafe { camera_flag(NAT_IS_GAMEPLAY_CAM_RENDERING, &[]) } {
            return Err("camera_busy");
        }
        let id = unsafe { call_native(NAT_CREATE_CAMERA_WITH_PARAMS, &studio.camera_args()) }
            .map_or(-1, |r| r[0] as i32);
        if id < 0 || !unsafe { camera_flag(NAT_DOES_CAM_EXIST, &[id as u64]) } {
            return Err("camera_create");
        }
        let handle = id as u64;
        unsafe {
            call_native(NAT_SET_CAM_NEAR_CLIP, &[handle, STUDIO_NEAR.to_bits() as u64]);
            call_native(NAT_SET_CAM_FAR_CLIP, &[handle, STUDIO_FAR.to_bits() as u64]);
            call_native(NAT_SET_CAM_ACTIVE, &[handle, 1]);
            call_native(NAT_RENDER_SCRIPT_CAMS, &[1, 0, 0, 1, 0, 0]);
        }
        let b = studio.bounds;
        log(format!(
            "weapons: action=preview3d stage=camera cam={handle} pos={:?} fov={STUDIO_FOV} near={STUDIO_NEAR} far={STUDIO_FAR} aspect={:.3} vw={:.0} vh={:.0} stage_w={:.0} stage_h={:.0} kw={:.3} kh={:.3} dy={:.3} distance={:.2} bounds_measured={} half=({:.2},{:.2},{:.2}) center=({:.2},{:.2},{:.2}) result=opening",
            studio.pos, studio.metrics.aspect, studio.metrics.vw, studio.metrics.vh,
            studio.metrics.stage_w, studio.metrics.stage_h, studio.metrics.kw,
            studio.metrics.kh, studio.metrics.dy, studio.distance, studio.framing == Framing::Measured,
            b.half[0], b.half[1], b.half[2], b.center[0], b.center[1], b.center[2]
        ));
        Ok(Self { handle, started: now_ms(), ready: false })
    }

    unsafe fn poll(&mut self, studio: Studio, now: u64) -> Result<bool, &'static str> {
        let args = [self.handle];
        if !unsafe { camera_flag(NAT_DOES_CAM_EXIST, &args) } {
            return Err("camera_missing");
        }
        // The script camera may already be active while the final frame
        // still belongs to the player. Keep the opaque fallback until both agree.
        let rendering = unsafe { camera_flag(NAT_IS_CAM_RENDERING, &args) }
            && unsafe { call_native(NAT_GET_FINAL_RENDERED_CAM_COORD, &[]) }
                .is_some_and(|r| studio.matches_view(unpack_vec3(r[0], r[1])));
        self.observe(rendering, now)
    }

    fn observe(&mut self, rendering: bool, now: u64) -> Result<bool, &'static str> {
        if rendering {
            self.ready = true;
            Ok(true)
        } else if self.ready {
            Err("camera_lost")
        } else if now.saturating_sub(self.started) >= CAMERA_TIMEOUT_MS {
            Err("camera_timeout")
        } else {
            Ok(false)
        }
    }

    unsafe fn close(self) {
        let cam = self.handle;
        let exists = unsafe { camera_flag(NAT_DOES_CAM_EXIST, &[cam]) };
        let was_rendering = exists && unsafe { camera_flag(NAT_IS_CAM_RENDERING, &[cam]) };
        let was_active = exists && unsafe { camera_flag(NAT_IS_CAM_ACTIVE, &[cam]) };
        // Do not turn off a replacement camera that took over our view.
        let restore = exists && (was_rendering || (!self.ready && was_active));
        unsafe {
            if restore {
                call_native(NAT_RENDER_SCRIPT_CAMS, &[0, 0, 0, 1, 0, 0]);
            }
            if exists {
                call_native(NAT_SET_CAM_ACTIVE, &[cam, 0]);
                call_native(NAT_DESTROY_CAM, &[cam, 0]);
            }
        }
        let exists_after = unsafe { camera_flag(NAT_DOES_CAM_EXIST, &[cam]) };
        let active_after = unsafe { camera_flag(NAT_IS_CAM_ACTIVE, &[cam]) };
        let rendering_after = unsafe { camera_flag(NAT_IS_CAM_RENDERING, &[cam]) };
        let gameplay_after = unsafe { camera_flag(NAT_IS_GAMEPLAY_CAM_RENDERING, &[]) };
        log(format!(
            "weapons: action=preview3d stage=camera cam={cam} was_rendering={was_rendering} was_active={was_active} restore={restore} exists_after={exists_after} active_after={active_after} rendering_after={rendering_after} gameplay_after={gameplay_after} result=closed"
        ));
    }
}

// DRAW_LIGHT_WITH_RANGE is frame-scoped. The shaded ceiling removes the
// daylight that used to light the weapon, so light both ends of a long gun
// from the camera side. The near-axis light catches polished broad faces,
// while the high rear light separates the rail and optics from the backdrop.
#[derive(Clone, Copy)]
struct StudioLight {
    offset: [f32; 3], // camera right, forward, up (metres)
    rgb: [u8; 3],
    intensity: f32,
}

const LIGHT_RANGE: f32 = 2.8;
const STUDIO_LIGHTS: [StudioLight; 4] = [
    StudioLight { offset: [-0.70, -1.34, 0.72], rgb: [255, 253, 250], intensity: 54. }, // key
    StudioLight { offset: [0.78, -1.20, -0.30], rgb: [228, 238, 255], intensity: 30. }, // fill
    StudioLight { offset: [0., -1.52, 0.07], rgb: [255, 255, 255], intensity: 14. }, // catch
    StudioLight { offset: [0.24, 0.76, 1.05], rgb: [202, 222, 255], intensity: 44. }, // rim
];

impl StudioLight {
    // ViceHook 1794606036, GRAPHICS handler 0x03C07A90: vector3 in two
    // cells, three integer channels, float range and float intensity, void.
    fn cells(self, center: [f32; 3]) -> [u64; 7] {
        let [dx, dy, dz] = rotate_local(self.offset, STUDIO_PITCH, 0.);
        let [r, g, b] = self.rgb.map(u64::from);
        [
            pack_xy(center[0] + dx, center[1] + dy),
            (center[2] + dz).to_bits() as u64,
            r, g, b,
            LIGHT_RANGE.to_bits() as u64,
            self.intensity.to_bits() as u64,
        ]
    }
}

// The entity origin orbits when a model's pivot is off-centre. Recover
// the locked bounds centre so the lights follow pan/zoom but never orbit.
fn lighting_center(studio: Studio, pose: ScenePose, user: UserPose) -> [f32; 3] {
    let user = user.clamp();
    let offset = rotate_local(studio.bounds.center, STUDIO_PITCH + user.pitch, user.yaw);
    std::array::from_fn(|i| pose.pos[i] + offset[i])
}

unsafe fn light_studio(studio: Studio, pose: ScenePose, user: UserPose) {
    let center = lighting_center(studio, pose, user);
    let mut buffers = 0;
    for light in STUDIO_LIGHTS {
        // This native is void. A return buffer diagnoses bridge dispatch
        // only, never whether the renderer accepted or displayed a light.
        if unsafe { call_native(NAT_DRAW_LIGHT_WITH_RANGE, &light.cells(center)) }.is_some() {
            buffers += 1;
        }
    }
    if studio.framing != Framing::Pending && READY_WEAPON.load(Ordering::Acquire) != studio.weapon {
        let [key, fill, catch, rim] = STUDIO_LIGHTS.map(|light| light.intensity);
        log(format!(
            "weapons: action=preview3d stage=lighting weapon=0x{:08X} center={center:?} range={LIGHT_RANGE} key={key} fill={fill} catch={catch} rim={rim} return_buffers={buffers}/4 result=submitted",
            studio.weapon
        ));
    }
}

unsafe fn update_entity_pose(entity: [u64; 2], pose: ScenePose) {
    let p0 = pack_xy(pose.pos[0], pose.pos[1]);
    let p1 = pose.pos[2].to_bits() as u64;
    let _ = unsafe {
        call_native(
            // Address the model origin directly. A radius-dependent Z offset
            // would defeat the fixed pivot when a component changes the hull.
            NAT_SET_ENTITY_COORDS_NO_OFFSET,
            &[entity[0], entity[1], p0, p1, 0, 0, 0, 0],
        )
    };
    let r0 = pack_xy(pose.rot[0], pose.rot[1]);
    let r1 = pose.rot[2].to_bits() as u64;
    let _ = unsafe {
        call_native(
            NAT_SET_ENTITY_ROTATION,
            &[entity[0], entity[1], r0, r1, 2, 1],
        )
    };
}

unsafe fn configure_entity(base: usize, entity: [u64; 2]) {
    let _ = unsafe {
        call_native(
            NAT_SET_ENTITY_AS_MISSION_ENTITY,
            &[entity[0], entity[1], 1, 1],
        )
    };
    let _ = unsafe { call_native(NAT_SET_ENTITY_INVINCIBLE, &[entity[0], entity[1], 1]) };
    let _ = unsafe { call_native(NAT_FREEZE_ENTITY_POSITION, &[entity[0], entity[1], 1]) };
    let _ = unsafe { call_native(NAT_SET_ENTITY_COLLISION, &[entity[0], entity[1], 0, 0, 0]) };
    if CAP_DYNAMIC.load(Ordering::Acquire) {
        let _ = unsafe { call_native(NAT_SET_ENTITY_DYNAMIC, &[entity[0], entity[1], 0]) };
    }
    if CAP_GRAVITY.load(Ordering::Acquire) {
        let _ = unsafe { call_native(NAT_SET_ENTITY_HAS_GRAVITY, &[entity[0], entity[1], 0]) };
    }
    if CAP_TARGETTABLE.load(Ordering::Acquire) {
        let _ = unsafe { call_native(NAT_SET_OBJECT_TARGETTABLE, &[entity[0], entity[1], 0]) };
    }
    let _ = unsafe { call_native(NAT_SET_ENTITY_VISIBLE, &[entity[0], entity[1], 1]) };
    let _ = unsafe { call_native(NAT_SET_ENTITY_ALPHA, &[entity[0], entity[1], 255, 0]) };
    let _ = base;
}

unsafe fn has_mod(base: usize, entity: [u64; 2], hash: u32) -> bool {
    let _ = base;
    unsafe { call_native(NAT_IS_MOD_ON_OBJECT, &[entity[0], entity[1], hash as u64]) }
        .is_some_and(|r| r[0] & 0xff != 0)
}

unsafe fn apply_components(base: usize, entity: [u64; 2], target: &Target) -> Result<(), &'static str> {
    let weapon = target.build.view.hash;
    let desired = desired_components(weapon, &target.build.parts(), target.build.finish);
    if desired.len() > 64 {
        return Err("too_many_components");
    }
    let universe = universe_components(weapon, target.build.view.choices());
    let mut current = Vec::new();
    for &h in &universe {
        if unsafe { has_mod(base, entity, h) } {
            current.push(h);
        }
    }
    let (add, remove) = component_delta(&current, &desired);
    for &h in &remove {
        let ok = unsafe {
            call_native(NAT_REMOVE_COMPONENT, &[entity[0], entity[1], h as u64])
        }
        .is_some_and(|r| r[0] & 0xff != 0);
        if !ok {
            log(format!(
                "weapons: action=preview3d stage=parts weapon=0x{weapon:08X} op=remove hash=0x{h:08X} result=refused"
            ));
            return Err("remove_refused");
        }
    }
    if !add.is_empty() {
        let mut list = ScriptList::new();
        for &h in &add {
            if !list.push(h) {
                return Err("component_list_full");
            }
        }
        let ok = unsafe {
            call_native(
                NAT_ADD_COMPONENTS,
                &[entity[0], entity[1], (&mut list as *mut ScriptList) as u64],
            )
        }
        .is_some_and(|r| r[0] & 0xff != 0);
        if !ok {
            log(format!(
                "weapons: action=preview3d stage=parts weapon=0x{weapon:08X} op=add count={} result=refused",
                add.len()
            ));
            return Err("add_refused");
        }
    }
    let mut after = Vec::new();
    for &h in &universe {
        if unsafe { has_mod(base, entity, h) } {
            after.push(h);
        }
    }
    if after != desired {
        let (missing, extra) = component_delta(&after, &desired);
        log(format!(
            "weapons: action=preview3d stage=parts weapon=0x{weapon:08X} result=readback_mismatch missing={missing:08X?} extra={extra:08X?}"
        ));
        return Err("readback_mismatch");
    }
    Ok(())
}

/// Finds the Windows TLS slot whose strong-handle table resolves `strong` to
/// `task_ptr`. This is independent of how the host rewrote the title's TLS
/// loads and guarantees polling reads the same table the pin helper wrote.
unsafe fn discover_strong_slot(strong: u32, task_ptr: usize) -> i32 {
    if strong == 0 || task_ptr < 0x10000 {
        return -1;
    }
    for slot in 0..128i32 {
        if unsafe { resolve_strong(slot, strong) } == Some(task_ptr) {
            return slot;
        }
    }
    -1
}

fn create_components(build: Build) -> Result<ScriptList, &'static str> {
    let mut list = ScriptList::new();
    for hash in desired_components(build.view.hash, &build.parts(), build.finish) {
        // The create builder at 0x216C78 has 40 inline component pointers.
        if list.count >= 40 || !list.push(hash) {
            return Err("create_component_limit");
        }
    }
    Ok(list)
}

// 0x4AB76D2 selects ONE input form. A nonzero preset/item at +0x10/+0x14
// shadows the spec branch. The latter requires a list even for zero parts.
// 0x4AB78B0..0x4AB7952 consumes it synchronously. The deferred callback
// 0x4AB7D70 never reads the list. Keep it alive until the handler returns.
fn create_cells(weapon: u32, parts: &ScriptList, pose: ScenePose, token: u32) -> [u64; 20] {
    let mut cells = [0u64; 20];
    cells[3] = weapon as u64; // +0x18 -> 0x216C50 -> 0x81790 (IS_WEAPON_VALID)
    cells[4] = parts as *const ScriptList as u64;
    cells[8] = pack_xy(pose.pos[0], pose.pos[1]);
    cells[9] = pose.pos[2].to_bits() as u64;
    cells[11] = pose.rot[2].to_bits() as u64;
    cells[12] = 2; // rotation order
    cells[15] = 1; // standalone
    cells[19] = token as u64;
    cells
}

#[derive(Clone, Copy, Default)]
struct SubmitSnapshot {
    wire: Option<u32>,
    manager: usize,
    sequence: Option<u16>,
    pool_head: Option<u32>,
    storage: Option<usize>,
}

impl SubmitSnapshot {
    unsafe fn read(base: usize) -> Self {
        let manager = unsafe { read_ptr(base + RVA_JOB_MANAGER) }.unwrap_or(0);
        let pool = unsafe { read_ptr(base + RVA_JOB_POOL) }.unwrap_or(0);
        Self {
            wire: unsafe { read_u32(base + RVA_WIRE_COUNT) },
            manager,
            sequence: unsafe { read_u32(manager.saturating_add(0x28)) }.map(|v| v as u16),
            pool_head: unsafe { read_u32(pool.saturating_add(0x20)) },
            storage: unsafe { read_ptr(pool) },
        }
    }

    // Every accepted request increments manager+0x28 before the wrapper
    // appends its wire. Never infer refusal just from a missing/removed row.
    fn refusal(self, after: Self) -> Option<&'static str> {
        if self.manager < 0x10000 || self.manager != after.manager
            || self.sequence.is_none() || self.sequence != after.sequence
            || self.wire != Some(0) || after.wire != Some(0)
        {
            return None;
        }
        Some(match (self.pool_head, self.storage) {
            (Some(EMPTY_POOL), _) => "job_pool_empty",
            (_, Some(0)) => "job_pool_no_storage",
            (Some(_), Some(_)) => "job_model_request_rejected",
            _ => "job_submit_rejected",
        })
    }
}

// 0x4AB80E0 looks up +4 in a 0x30-byte row. Verify the task reference
// rather than attributing another script's most recent job to this request.
unsafe fn wire_job(base: usize, count: u32, heap: usize, task: usize) -> Option<u32> {
    if count == 0 || task < 0x10000 {
        return None;
    }
    let rows = unsafe { read_ptr(base.checked_add(RVA_WIRE_PTR)?)? };
    if rows < 0x10000 {
        return None;
    }
    for i in (0..count).rev().take(64) {
        let at = rows.checked_add(i as usize * WIRE_ENTRY_STRIDE)?;
        let mut row = [0u8; WIRE_ENTRY_STRIDE];
        if !unsafe { read_bytes(at, &mut row) } {
            return None;
        }
        let handle = u32::from_le_bytes(row[0x14..0x18].try_into().unwrap());
        if unsafe { resolve_task_handle(heap, handle) } == Some(task) {
            return Some(u32::from_le_bytes(row[4..8].try_into().unwrap()));
        }
    }
    None
}

unsafe fn create_weapon_object(
    base: usize,
    target: &Target,
    token: u32,
    candidate_slot: i32,
    pose: ScenePose,
    entry: Option<(PinContext, usize)>,
) -> Result<ActiveTask, &'static str> {
    let weapon = target.build.view.hash;
    let (context, prog, via, dispatch) = if let Some((context, prog)) = entry {
        (context, prog, "script_hook", "game_handler")
    } else {
        let valid = unsafe { call_native(NAT_IS_WEAPON_VALID, &[weapon as u64]) }
            .is_some_and(|r| r[0] & 0xff != 0);
        if !valid {
            return Err("weapon_invalid");
        }
        (unsafe { pin_context(base) }, 0, "fiber", "vicehook")
    };
    let components = create_components(target.build)?;
    let mut cells = create_cells(weapon, &components, pose, token);
    let before = unsafe { SubmitSnapshot::read(base) };
    let task_ptr = if entry.is_some() {
        // install_script_hook verified the handler and the result store.
        let handler: CreateHandler = unsafe { core::mem::transmute(base + RVA_CREATE_HANDLER) };
        unsafe { call_create_handler(handler, &mut cells) }
    } else {
        let Some(out) = (unsafe { call_native(NAT_CREATE_WEAPON_OBJECT, &cells) }) else {
            log(format!(
                "weapons: action=preview3d stage=create weapon=0x{weapon:08X} via=fiber dispatch=vicehook native_ran=unknown pin_called=false slot_search=skipped result=native_call_failed {context}"
            ));
            return Err("native_call_failed");
        };
        out[0] as usize
    };
    // Never hand an unrooted task to the fiber. Pin before wire reads/logging.
    let pin: PinFn = unsafe { core::mem::transmute(base + RVA_TASK_PIN) };
    let pinned = unsafe { pin_task(pin, task_ptr) };
    let after_submit = unsafe { SubmitSnapshot::read(base) };
    let job = after_submit.wire.and_then(|n| unsafe { wire_job(base, n, context.heap, task_ptr) });
    let status = unsafe { read_u32(task_ptr.saturating_add(0x10)) }.map(|q| (q >> 16) as u8);
    let refusal = before.refusal(after_submit).filter(|_| status == Some(3) && pinned.is_ok());
    let job_id = match job {
        Some(id) => format!("0x{id:08X} job_source=wire"),
        None if refusal.is_some() => "-1 job_source=inferred".to_string(),
        None => "unknown job_source=unconfirmed".to_string(),
    };
    let value = |n: Option<u32>| n.map_or_else(|| "?".to_string(), |v| v.to_string());
    let submit = format!(
        "spec=0x{weapon:08X} components={} wire={}->{} job_id={job_id} job_seq={}->{} pool_head={} initial_status={}",
        components.count, value(before.wire), value(after_submit.wire),
        value(before.sequence.map(u32::from)), value(after_submit.sequence.map(u32::from)),
        value(before.pool_head), value(status.map(u32::from))
    );
    let title_slot = context.title_slot;
    let native_ran = if entry.is_some() || task_ptr != 0 { "true" } else { "unknown" };
    let (mut holder, strong) = match pinned {
        Ok(pair) => pair,
        Err(reason) => {
            let pin_called = reason == "zero_strong_handle";
            let after = unsafe { pin_context(base) };
            log(format!(
                "weapons: action=preview3d stage=create weapon=0x{weapon:08X} via={via} dispatch={dispatch} native_ran={native_ran} task_ptr=0x{task_ptr:x} pin_called={pin_called} strong=0 slot_search=skipped result=failed reason={reason} token={token} token_slot={candidate_slot} title_slot={title_slot} prog=0x{prog:x} {submit} {context} after_ctx=0x{:x} after_table=0x{:x}", after.ctx, after.table
            ));
            return Err(reason);
        }
    };
    if let Some(reason) = refusal {
        // 0x4AB72FC skips registration on -1. No callback can complete this
        // orphan. Release only our additional pin while still on this stack.
        unsafe { unpin_task(base, &mut holder) };
        log(format!(
            "weapons: action=preview3d stage=create weapon=0x{weapon:08X} via={via} dispatch={dispatch} native_ran={native_ran} task_ptr=0x{task_ptr:x} task=0x{strong:x} pin_called=true pin_released=true token={token} {submit} result=refused reason={reason} {context}"
        ));
        return Err(reason);
    }
    let pin_slot = if unsafe { resolve_strong(title_slot, strong) } == Some(task_ptr) {
        title_slot
    } else {
        unsafe { discover_strong_slot(strong, task_ptr) }
    };
    let search = if pin_slot < 0 {
        "miss"
    } else if pin_slot == title_slot {
        "title"
    } else {
        "scan"
    };
    let slot = if pin_slot >= 0 {
        pin_slot
    } else if candidate_slot >= 0 {
        candidate_slot
    } else {
        let mut s = -1;
        unsafe { find_current_program(base, IMAGE_SIZE.load(Ordering::Acquire), &mut s) }
            .map_or(-1, |i| i.slot)
    };
    let now = now_ms();
    let result = if job.is_some() { "queued" } else { "unconfirmed" };
    log(format!(
        "weapons: action=preview3d stage=create weapon=0x{weapon:08X} task=0x{strong:x} task_ptr=0x{task_ptr:x} token={token} token_slot={candidate_slot} pin_slot={pin_slot} title_slot={title_slot} via={via} prog=0x{prog:x} {submit} pos=({:.2},{:.2},{:.2}) heading={:.2} dispatch={dispatch} native_ran={native_ran} pin_called=true slot_search={search} {context} result={result}",
        pose.pos[0], pose.pos[1], pose.pos[2], pose.rot[2]
    ));
    Ok(ActiveTask {
        holder,
        strong,
        tls_slot: slot,
        token_slot: candidate_slot,
        pin_slot,
        title_slot,
        task_ptr,
        pos: pose.pos,
        heading: pose.rot[2],
        started_ms: now,
        last_diag_ms: 0,
        weapon,
        sig: target.sig(),
    })
}

unsafe fn poll_active_task(base: usize, rt: &mut Runtime, now: u64) -> TaskPoll {
    let Some(mut task) = rt.task else {
        return TaskPoll::Running;
    };
    let resolved = unsafe { resolve_strong(task.tls_slot, task.strong) };
    let mut readable = false;
    let mut q = [0u8; 0x40];
    if let Some(at) = resolved {
        readable = unsafe { read_bytes(at, &mut q) };
        if readable {
            let status = q[0x12];
            if status >= 5 {
                let mut holder = task.holder;
                unsafe { unpin_task(base, &mut holder) };
                rt.task = None;
                let error = u64::from_le_bytes(q[0x20..0x28].try_into().unwrap());
                let entity = [
                    u64::from_le_bytes(q[0x28..0x30].try_into().unwrap()),
                    u64::from_le_bytes(q[0x30..0x38].try_into().unwrap()),
                ];
                log(format!(
                    "weapons: action=preview3d task=done weapon=0x{:08X} task=0x{:x} status={status} error=0x{error:x} entity=0x{:x}:0x{:x} elapsed_ms={}",
                    task.weapon, task.strong, entity[0], entity[1], now.saturating_sub(task.started_ms)
                ));
                if status != 5 || error != 0 {
                    return TaskPoll::Refused { status, error };
                }
                if entity[0] == 0 && entity[1] == 0 {
                    return TaskPoll::Refused { status, error };
                }
                return TaskPoll::Done(entity);
            }
        }
    }
    // Throttled diagnostics (first poll and then at most once per second).
    if task.last_diag_ms == 0 || now.saturating_sub(task.last_diag_ms) >= 1_000 {
        task.last_diag_ms = now.max(1);
        let q2 = u64::from_le_bytes(q[0x10..0x18].try_into().unwrap());
        let q4 = u64::from_le_bytes(q[0x20..0x28].try_into().unwrap());
        let q5 = u64::from_le_bytes(q[0x28..0x30].try_into().unwrap());
        let q6 = u64::from_le_bytes(q[0x30..0x38].try_into().unwrap());
        let wire = unsafe { read_u32(base + RVA_WIRE_COUNT) };
        let job = resolved.and_then(|ptr| {
            let block = unsafe { tls_block(task.tls_slot)? };
            let heap = unsafe { read_ptr(block.checked_add(0x1470)?)? };
            unsafe { wire_job(base, wire?, heap, ptr) }
        });
        log(format!(
            "weapons: action=preview3d diag stage=creating weapon=0x{:08X} elapsed_ms={} strong=0x{:x} task_ptr=0x{:x} tls_slot={} token_slot={} pin_slot={} title_slot={} resolved=0x{:x} matches={} readable={} status={} wire={wire:?} wire_job={job:x?} q2=0x{q2:016X} q4=0x{q4:016X} entity=0x{q5:x}:0x{q6:x} pos=({:.2},{:.2},{:.2}) heading={:.2}",
            task.weapon,
            now.saturating_sub(task.started_ms),
            task.strong,
            task.task_ptr,
            task.tls_slot,
            task.token_slot,
            task.pin_slot,
            task.title_slot,
            resolved.unwrap_or(0),
            resolved == Some(task.task_ptr),
            readable,
            q[0x12],
            task.pos[0],
            task.pos[1],
            task.pos[2],
            task.heading
        ));
        rt.task = Some(task);
    }
    if now.saturating_sub(task.started_ms) >= CREATE_TIMEOUT_MS {
        let q2 = u64::from_le_bytes(q[0x10..0x18].try_into().unwrap());
        let q4 = u64::from_le_bytes(q[0x20..0x28].try_into().unwrap());
        log(format!(
            "weapons: action=preview3d task=timeout weapon=0x{:08X} strong=0x{:x} task_ptr=0x{:x} tls_slot={} resolved=0x{:x} readable={} status={} q2=0x{q2:016X} q4=0x{q4:016X}",
            task.weapon,
            task.strong,
            task.task_ptr,
            task.tls_slot,
            resolved.unwrap_or(0),
            readable,
            q[0x12]
        ));
        // Never unpin a running task: park the holder in a drain slot so it is
        // released only once the game reports completion.
        rt.retire(task);
        rt.task = None;
        return TaskPoll::TimedOut;
    }
    rt.task = Some(task);
    TaskPoll::Running
}

unsafe fn poll_retired_tasks(base: usize, rt: &mut Runtime) {
    for i in 0..rt.retired.len() {
        if !rt.retired[i].active {
            continue;
        }
        let task = rt.retired[i];
        let Some(at) = (unsafe { resolve_strong(task.tls_slot, task.strong) }) else {
            continue;
        };
        let mut q = [0u8; 0x40];
        if !unsafe { read_bytes(at, &mut q) } || q[0x12] < 5 {
            continue;
        }
        let mut holder = task.holder;
        unsafe { unpin_task(base, &mut holder) };
        rt.retired[i].active = false;
        let error = u64::from_le_bytes(q[0x20..0x28].try_into().unwrap());
        let entity = [
            u64::from_le_bytes(q[0x28..0x30].try_into().unwrap()),
            u64::from_le_bytes(q[0x30..0x38].try_into().unwrap()),
        ];
        if q[0x12] == 5
            && error == 0
            && (entity[0] != 0 || entity[1] != 0)
            && unsafe { entity_exists(entity) }
        {
            let outcome = unsafe { queue_delete_entity(rt, entity) };
            log(format!(
                "weapons: action=preview3d stage=delete entity=0x{:x}:0x{:x} reason=retired_task result={}",
                entity[0], entity[1], outcome.as_str()
            ));
        }
    }
}

/// Result of a DELETE_ENTITY request, logged verbatim so a queued or failed
/// delete is never reported as `result=deleted`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeleteOutcome {
    Absent,
    Deleted,
    Queued,
    QueueFull,
}

impl DeleteOutcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Deleted => "deleted_verified",
            Self::Queued => "queued",
            Self::QueueFull => "hidden_queue_full",
        }
    }
}

/// Hides only the given preview/backdrop entity (never the player) before
/// deletion: mission entity, invisible, alpha 0, collision off, then delete.
unsafe fn hide_for_delete(entity: [u64; 2]) {
    unsafe {
        call_native(NAT_SET_ENTITY_AS_MISSION_ENTITY, &[entity[0], entity[1], 1, 1]);
        call_native(NAT_SET_ENTITY_VISIBLE, &[entity[0], entity[1], 0]);
        call_native(NAT_SET_ENTITY_ALPHA, &[entity[0], entity[1], 0, 0]);
        call_native(NAT_SET_ENTITY_COLLISION, &[entity[0], entity[1], 0, 0, 0]);
    }
}

/// Sends DELETE_ENTITY and returns true while DOES_ENTITY_EXIST still says
/// the entity is alive.
unsafe fn request_delete_entity(entity: [u64; 2]) -> bool {
    let mut handle = EntityHandle(entity);
    let _ = unsafe {
        call_native(NAT_DELETE_ENTITY, &[(&mut handle as *mut EntityHandle) as u64])
    };
    unsafe { entity_exists(entity) }
}

unsafe fn queue_delete_entity(rt: &mut Runtime, entity: [u64; 2]) -> DeleteOutcome {
    if entity[0] == 0 && entity[1] == 0 {
        return DeleteOutcome::Absent;
    }
    if !unsafe { entity_exists(entity) } {
        return DeleteOutcome::Absent;
    }
    // Hide before requesting deletion, including late completions and retries.
    unsafe { hide_for_delete(entity) };
    if !unsafe { request_delete_entity(entity) } {
        return DeleteOutcome::Deleted;
    }
    let pending = PendingDelete {
        entity,
        requested_ms: now_ms(),
        ticks: 0,
        retried: false,
    };
    if let Some(slot) = rt
        .pending_delete
        .iter_mut()
        .find(|slot| slot.is_none_or(|p| p.entity == entity))
    {
        *slot = Some(pending);
        DeleteOutcome::Queued
    } else if let Some(slot) = rt.pending_delete.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(pending);
        DeleteOutcome::Queued
    } else {
        DeleteOutcome::QueueFull
    }
}

unsafe fn poll_pending_delete(base: usize, rt: &mut Runtime) -> bool {
    let mut any = false;
    for i in 0..rt.pending_delete.len() {
        let Some(mut pending) = rt.pending_delete[i] else {
            continue;
        };
        if !unsafe { entity_exists(pending.entity) } {
            log(format!(
                "weapons: action=preview3d stage=delete entity=0x{:x}:0x{:x} result=deleted_verified",
                pending.entity[0], pending.entity[1]
            ));
            rt.pending_delete[i] = None;
            continue;
        }
        pending.ticks = pending.ticks.saturating_add(1);
        let elapsed = now_ms().saturating_sub(pending.requested_ms);
        if !pending.retried && pending.ticks >= DELETE_RETRY_TICKS && elapsed >= DELETE_RETRY_MS {
            pending.retried = true;
            let ent = pending.entity;
            unsafe { hide_for_delete(ent) };
            if !unsafe { request_delete_entity(ent) } {
                log(format!(
                    "weapons: action=preview3d stage=delete entity=0x{:x}:0x{:x} result=deleted_after_retry elapsed_ms={elapsed}",
                    ent[0], ent[1]
                ));
                rt.pending_delete[i] = None;
                continue;
            }
            rt.pending_delete[i] = Some(pending);
            any = true;
            continue;
        }
        if pending.ticks >= DELETE_TIMEOUT_TICKS && elapsed >= DELETE_TIMEOUT_MS {
            // Last-resort pass: keep the entity hidden and cancel collision even
            // if the title refuses to destroy it on this thread.
            let ent = pending.entity;
            unsafe { hide_for_delete(ent) };
            let still_exists = unsafe { request_delete_entity(ent) };
            log(format!(
                "weapons: action=preview3d stage=delete entity=0x{:x}:0x{:x} reason=still_exists_after_{}ms hidden=true collision=false result={}",
                ent[0],
                ent[1],
                elapsed,
                if still_exists { "failed" } else { "deleted_on_final_retry" }
            ));
            rt.pending_delete[i] = None;
            let _ = base;
            continue;
        }
        rt.pending_delete[i] = Some(pending);
        any = true;
    }
    any
}

fn read_target() -> Target {
    loop {
        let seq = W_SEQ.load(Ordering::Acquire);
        if seq & 1 != 0 {
            core::hint::spin_loop();
            continue;
        }
        let active = W_ACTIVE.load(Ordering::Relaxed);
        let hash = W_HASH.load(Ordering::Relaxed);
        let bits = W_BITS.load(Ordering::Relaxed);
        let finish = W_FINISH.load(Ordering::Relaxed);
        let since_ms = W_SINCE.load(Ordering::Relaxed);
        let yaw = f32::from_bits(W_YAW.load(Ordering::Relaxed));
        let pitch = f32::from_bits(W_PITCH.load(Ordering::Relaxed));
        let zoom = f32::from_bits(W_ZOOM.load(Ordering::Relaxed));
        let pan_x = f32::from_bits(W_PAN_X.load(Ordering::Relaxed));
        let pan_y = f32::from_bits(W_PAN_Y.load(Ordering::Relaxed));
        if W_SEQ.load(Ordering::Acquire) == seq {
            return Target {
                active,
                build: Build {
                    view: View { hash, bits },
                    finish: if finish == u32::MAX { None } else { Some(finish as usize) },
                },
                pose: UserPose { yaw, pitch, zoom, pan_x, pan_y },
                since_ms,
                seq,
            };
        }
        core::hint::spin_loop();
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct AlignedVec4([f32; 4]);

fn parse_local_bounds(a: [f32; 4], b: [f32; 4]) -> Option<LocalBounds> {
    let va = [a[0], a[1], a[2]];
    let vb = [b[0], b[1], b[2]];
    if !va.iter().chain(vb.iter()).all(|v| v.is_finite()) {
        return None;
    }
    let mut min = [0f32; 3];
    let mut max = [0f32; 3];
    for i in 0..3 {
        min[i] = va[i].min(vb[i]);
        max[i] = va[i].max(vb[i]);
    }
    let ext = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    // Reject zero/unloaded or absurd bounds; the caller falls back to the
    // conservative category envelope instead of under-framing the weapon.
    if ext.iter().any(|&e| e <= 0.01 || e > 3.5) {
        return None;
    }
    let center = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    if center.iter().any(|&c| c.abs() > 1.5) {
        return None;
    }
    Some(LocalBounds {
        center,
        half: [ext[0] * 0.5, ext[1] * 0.5, ext[2] * 0.5],
    })
}

unsafe fn measure_entity_bounds(entity: [u64; 2]) -> Option<LocalBounds> {
    if !CAP_LOCAL_BBOX.load(Ordering::Acquire) {
        return None;
    }
    let mut a = AlignedVec4::default();
    let mut b = AlignedVec4::default();
    let _ = unsafe {
        call_native(
            NAT_GET_ENTITY_LOCAL_BOUNDING_BOX,
            &[
                entity[0],
                entity[1],
                (&mut a as *mut AlignedVec4) as u64,
                (&mut b as *mut AlignedVec4) as u64,
            ],
        )
    };
    parse_local_bounds(a.0, b.0)
}

unsafe fn current_aspect() -> f32 {
    unsafe { call_native(NAT_GET_SCREEN_ASPECT_RATIO, &[]) }
        .map(|r| f32::from_bits(r[0] as u32))
        .filter(|v| v.is_finite() && (0.5..=8.0).contains(v))
        .unwrap_or(16. / 9.)
}

/// Keep the 2D cover in place until the first frame is final. A missing
/// native can use the fallback immediately. A streaming model gets a short
/// window to report valid bounds, independent of parts changes and retries.
fn framing_ready(rt: &mut Runtime, entity: [u64; 2], now: u64, initial_bits: u64) -> bool {
    let Some(studio) = rt.studio.as_mut() else {
        return false;
    };
    if studio.framing != Framing::Pending {
        return true;
    }
    let measured = unsafe { measure_entity_bounds(entity) };
    if measured.is_none() && CAP_LOCAL_BBOX.load(Ordering::Acquire)
        && now.saturating_sub(rt.bounds_wait_started) < BOUNDS_WAIT_MS
    {
        return false;
    }
    studio.lock_framing(measured, initial_bits);
    let (source, result) = if measured.is_some() {
        ("local_bbox", "ok")
    } else {
        ("category_fallback", "fallback")
    };
    let b = studio.base;
    let [px, py, pz] = studio.bounds.center;
    let width_fill = studio.width_fill();
    let [hx, hy, hz] = studio.bounds.half;
    log(format!(
        "weapons: action=preview3d stage=framing entity=0x{:x}:0x{:x} bounds_source={source} half=({:.3},{:.3},{:.3}) center=({:.3},{:.3},{:.3}) envelope_half=({hx:.3},{hy:.3},{hz:.3}) pivot=({px:.3},{py:.3},{pz:.3}) width_fill={width_fill:.3} aspect={:.3} distance={:.3} fit_margin={FIT_MARGIN} orbit_margin={ORBIT_MARGIN} locked=true result={result}",
        entity[0], entity[1], b.half[0], b.half[1], b.half[2],
        b.center[0], b.center[1], b.center[2], studio.metrics.aspect, studio.distance
    ));
    true
}

unsafe fn configure_backdrop_occluder(
    base: usize,
    entity: [u64; 2],
    pos: [f32; 3],
) {
    let _ = base;
    unsafe {
        let _ = call_native(NAT_SET_ENTITY_AS_MISSION_ENTITY, &[entity[0], entity[1], 1, 1]);
        let _ = call_native(NAT_SET_ENTITY_INVINCIBLE, &[entity[0], entity[1], 1]);
        let _ = call_native(NAT_FREEZE_ENTITY_POSITION, &[entity[0], entity[1], 1]);
        let _ = call_native(NAT_SET_ENTITY_COLLISION, &[entity[0], entity[1], 0, 0, 0]);
        if CAP_DYNAMIC.load(Ordering::Acquire) {
            let _ = call_native(NAT_SET_ENTITY_DYNAMIC, &[entity[0], entity[1], 0]);
        }
        if CAP_GRAVITY.load(Ordering::Acquire) {
            let _ = call_native(NAT_SET_ENTITY_HAS_GRAVITY, &[entity[0], entity[1], 0]);
        }
        if CAP_TARGETTABLE.load(Ordering::Acquire) {
            let _ = call_native(NAT_SET_OBJECT_TARGETTABLE, &[entity[0], entity[1], 0]);
        }
        let _ = call_native(
            NAT_SET_ENTITY_COORDS,
            &[entity[0], entity[1], pack_xy(pos[0], pos[1]), pos[2].to_bits() as u64, 0, 0, 0, 0, 0],
        );
        let _ = call_native(
            NAT_SET_ENTITY_ROTATION,
            &[entity[0], entity[1], pack_xy(0., 0.), 0u64, 2, 1],
        );
        let _ = call_native(
            NAT_SET_OBJECT_SCALE,
            &[entity[0], entity[1], BACKDROP_SCALE.to_bits() as u64],
        );
        // Keep the verified scorch flag as a harmless darkening pass; the
        // chosen mat is already charcoal from its uniform base-colour texture.
        let _ = call_native(NAT_SET_ENTITY_RENDER_SCORCHED, &[entity[0], entity[1], 1]);
        let _ = call_native(NAT_SET_ENTITY_VISIBLE, &[entity[0], entity[1], 1]);
        let _ = call_native(NAT_SET_ENTITY_ALPHA, &[entity[0], entity[1], 255, 0]);
    }
}

enum BackdropPoll {
    Running,
    Done([u64; 2]),
    Failed(&'static str),
}

unsafe fn poll_backdrop_task(base: usize, task: &mut BackdropTask, now: u64) -> BackdropPoll {
    if let Some(at) = unsafe { resolve_strong(task.tls_slot, task.strong) } {
        let mut q = [0u8; 0x40];
        if unsafe { read_bytes(at, &mut q) } {
            let status = q[0x12];
            if status >= 5 {
                let mut holder = task.holder;
                unsafe { unpin_task(base, &mut holder) };
                let error = u64::from_le_bytes(q[0x20..0x28].try_into().unwrap());
                let entity = [
                    u64::from_le_bytes(q[0x28..0x30].try_into().unwrap()),
                    u64::from_le_bytes(q[0x30..0x38].try_into().unwrap()),
                ];
                if status != 5 || error != 0 || (entity[0] == 0 && entity[1] == 0) {
                    return BackdropPoll::Failed("backdrop_task_refused");
                }
                return BackdropPoll::Done(entity);
            }
        }
    }
    if now.saturating_sub(task.started_ms) >= BACKDROP_TASK_TIMEOUT_MS {
        BackdropPoll::Failed("backdrop_task_timeout")
    } else {
        BackdropPoll::Running
    }
}

unsafe fn ensure_backdrop(
    base: usize,
    rt: &mut Runtime,
    studio: Studio,
    now: u64,
) -> Result<bool, &'static str> {
    if !CAP_BACKDROP.load(Ordering::Acquire) {
        return Err("backdrop_unsupported");
    }
    if SCRIPT_HOOK_STATE.load(Ordering::Acquire) != SCRIPT_HOOK_ON {
        return Err("backdrop_no_script_hook");
    }
    if !rt.backdrop.active {
        rt.backdrop = Backdrop::new();
        rt.backdrop.active = true;
        rt.backdrop.started_ms = now;
    }
    if !rt.backdrop.model_requested {
        let _ = unsafe { call_native(NAT_REQUEST_MODEL, &[BACKDROP_MODEL_HASH]) };
        rt.backdrop.model_requested = true;
        log(format!(
            "weapons: action=preview3d stage=backdrop step=model model={BACKDROP_MODEL_NAME} hash=0x{BACKDROP_MODEL_HASH:016X} texture={BACKDROP_MODEL_TEXTURE_HASH} avg_rgb={:?} result=requested",
            BACKDROP_MODEL_AVG_RGB
        ));
    }
    if !rt.backdrop.model_loaded_logged {
        let loaded = unsafe { call_native(NAT_HAS_MODEL_LOADED, &[BACKDROP_MODEL_HASH]) }
            .is_some_and(|r| r[0] & 0xff != 0);
        if loaded {
            rt.backdrop.model_loaded_logged = true;
            log(format!(
                "weapons: action=preview3d stage=backdrop step=model model={BACKDROP_MODEL_NAME} result=loaded"
            ));
        } else if now.saturating_sub(rt.backdrop.started_ms) >= BACKDROP_TIMEOUT_MS {
            return Err("backdrop_model_timeout");
        } else {
            return Ok(false);
        }
    }
    loop {
        if rt.backdrop.ready {
            // A streamed-out occluder must never leave the live layer open.
            let entity = rt.backdrop.entity.ok_or("backdrop_entity_missing")?;
            if !unsafe { entity_exists(entity) } {
                return Err("backdrop_lost");
            }
            if !rt.backdrop.ready_logged {
                use crate::ui::workbench::{CANVAS, LIVE_ALPHA, LIVE_TINT, WASH};
                rt.backdrop.ready_logged = true;
                let (min_x, max_x, min_y, max_y) = backdrop_footprint(BACKDROP_SCALE);
                log(format!(
                    "weapons: action=preview3d stage=backdrop model={BACKDROP_MODEL_NAME} hash=0x{BACKDROP_MODEL_HASH:016X} texture={BACKDROP_MODEL_TEXTURE_HASH} avg_rgb={:?} occluders=1 scale={BACKDROP_SCALE} coverage_x=({min_x:.0},{max_x:.0}) coverage_y=({min_y:.0},{max_y:.0}) rise={BACKDROP_RISE} surface=ceiling mask=full_client_radial canvas=#{CANVAS:06x} wash=#{WASH:06x} tint=#{LIVE_TINT:06x} center_alpha={LIVE_ALPHA} result=ok",
                    BACKDROP_MODEL_AVG_RGB
                ));
            }
            return Ok(true);
        }
        if let Some(mut task) = rt.backdrop.pending.take() {
            match unsafe { poll_backdrop_task(base, &mut task, now) } {
                BackdropPoll::Running => {
                    rt.backdrop.pending = Some(task);
                    return Ok(false);
                }
                BackdropPoll::Done(entity) => {
                    if !unsafe { entity_exists(entity) } {
                        return Err("backdrop_entity_missing");
                    }
                    let pos = studio.backdrop_pos();
                    unsafe { configure_backdrop_occluder(base, entity, pos) };
                    let bounds = unsafe { measure_entity_bounds(entity) };
                    rt.backdrop.entity = Some(entity);
                    rt.backdrop.ready = true;
                    let (min_x, max_x, min_y, max_y) = backdrop_footprint(BACKDROP_SCALE);
                    log(format!(
                        "weapons: action=preview3d stage=backdrop occluder={} entity=0x{:x}:0x{:x} pos=({:.1},{:.1},{:.1}) yaw=0.00 scale={BACKDROP_SCALE} rise={BACKDROP_RISE} coverage_x=({min_x:.0},{max_x:.0}) coverage_y=({min_y:.0},{max_y:.0}) texture={BACKDROP_MODEL_TEXTURE_HASH} avg_rgb={:?} scorched=true bounds={:?} result=created",
                        BACKDROP_MODEL_NAME,
                        entity[0], entity[1], pos[0], pos[1], pos[2],
                        BACKDROP_MODEL_AVG_RGB,
                        bounds.map(|b| b.half),
                    ));
                    continue;
                }
                BackdropPoll::Failed("backdrop_task_timeout") => {
                    rt.retire_backdrop(task);
                    return Err("backdrop_task_timeout");
                }
                BackdropPoll::Failed(reason) => return Err(reason),
            }
        }
        if !rt.backdrop.want_sent {
            let pos = studio.backdrop_pos();
            if let Some(res) = take_script_object_result() {
                if let ScriptObjectOutcome::Created(task) = res.kind {
                    rt.retire_backdrop(task);
                }
            }
            let generation = SCRIPT_OBJECT_COUNTER
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1)
                .max(1);
            {
                let mut slot = SCRIPT_OBJECT_POS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                *slot = Some(pos);
            }
            SCRIPT_OBJECT_GEN.store(generation, Ordering::Release);
            rt.backdrop.req_generation = generation;
            rt.backdrop.want_sent = true;
            rt.backdrop.request_started_ms = now;
            SCRIPT_OBJECT_WANTED.store(true, Ordering::Release);
            log(format!(
                "weapons: action=preview3d stage=backdrop step=create occluder={} pos=({:.1},{:.1},{:.1}) result=queued",
                BACKDROP_MODEL_NAME, pos[0], pos[1], pos[2]
            ));
        }
        if let Some(res) = take_script_object_result() {
            if res.generation == rt.backdrop.req_generation {
                rt.backdrop.want_sent = false;
                rt.backdrop.req_generation = 0;
                match res.kind {
                    ScriptObjectOutcome::Created(task) => {
                        rt.backdrop.pending = Some(task);
                        continue;
                    }
                    ScriptObjectOutcome::Failed(reason) => return Err(reason),
                }
            } else if let ScriptObjectOutcome::Created(task) = res.kind {
                rt.retire_backdrop(task);
            }
        }
        if now.saturating_sub(rt.backdrop.request_started_ms) >= TOKEN_TIMEOUT_MS {
            SCRIPT_OBJECT_WANTED.store(false, Ordering::Release);
            SCRIPT_OBJECT_GEN.store(0, Ordering::Release);
            rt.backdrop.want_sent = false;
            rt.backdrop.req_generation = 0;
            return Err("backdrop_create_timeout");
        }
        return Ok(false);
    }
}

unsafe fn close_backdrop(base: usize, rt: &mut Runtime) {
    if !rt.backdrop.has_resources() {
        return;
    }
    if rt.backdrop.want_sent {
        SCRIPT_OBJECT_WANTED.store(false, Ordering::Release);
        SCRIPT_OBJECT_GEN.store(0, Ordering::Release);
    }
    if let Some(task) = rt.backdrop.pending.take() {
        rt.retire_backdrop(task);
    }
    if let Some(res) = take_script_object_result() {
        if let ScriptObjectOutcome::Created(task) = res.kind {
            rt.retire_backdrop(task);
        }
    }
    if let Some(entity) = rt.backdrop.entity.take() {
        let outcome = unsafe { queue_delete_entity(rt, entity) };
        log(format!(
            "weapons: action=preview3d stage=backdrop occluder={} entity=0x{:x}:0x{:x} result={}",
            BACKDROP_MODEL_NAME,
            entity[0], entity[1], outcome.as_str()
        ));
    }
    if rt.backdrop.model_requested {
        let _ = unsafe { call_native(NAT_SET_MODEL_AS_NO_LONGER_NEEDED, &[BACKDROP_MODEL_HASH]) };
        log(format!(
            "weapons: action=preview3d stage=backdrop model={BACKDROP_MODEL_NAME} result=model_released"
        ));
    }
    let _ = base;
    rt.backdrop = Backdrop::new();
}

/// Ensures the persistent studio backdrop is ready and opens/polls the fixed
/// camera if needed. Backdrop creation and camera open can run while the
/// weapon task is still preparing so switching/first display is not blocked.
unsafe fn prepare_stage(
    base: usize,
    rt: &mut Runtime,
    studio: Studio,
    now: u64,
) -> Result<bool, &'static str> {
    if let Some(reason) = rt.backdrop_blocked {
        return Err(reason);
    }
    let ready = match unsafe { ensure_backdrop(base, rt, studio, now) } {
        Ok(ready) => ready,
        Err(reason) => {
            READY_WEAPON.store(0, Ordering::Release);
            rt.backdrop_blocked = Some(reason);
            log(format!(
                "weapons: action=preview3d stage=backdrop result=failed reason={reason} cleanup=closing"
            ));
            return Err(reason);
        }
    };
    if !ready {
        return Ok(false);
    }
    if rt.camera.is_none() {
        rt.camera = Some(unsafe { StudioCamera::open(studio)? });
    }
    rt.camera.as_mut().ok_or("camera_create")?.poll(studio, now)
}

unsafe fn present(rt: &mut Runtime, entity: [u64; 2], user: UserPose) -> Result<bool, &'static str> {
    let mut studio = rt.studio.ok_or("no_studio")?;
    let aspect = unsafe { current_aspect() };
    if aspect != studio.metrics.aspect && studio.set_aspect(aspect) {
        rt.studio = Some(studio);
        log(format!(
            "weapons: action=preview3d stage=framing aspect={:.3} vw={:.0} vh={:.0} stage_w={:.0} stage_h={:.0} kw={:.3} kh={:.3} dy={:.3} distance={:.2} fit_margin={FIT_MARGIN} width_fill={:.3} result=resized",
            studio.metrics.aspect, studio.metrics.vw, studio.metrics.vh,
            studio.metrics.stage_w, studio.metrics.stage_h, studio.metrics.kw,
            studio.metrics.kh, studio.metrics.dy, studio.distance, studio.width_fill()
        ));
    }
    let pose = studio.pose(user);
    unsafe {
        update_entity_pose(entity, pose);
        let base = GAME_BASE.load(Ordering::Acquire);
        let now = now_ms();
        if !prepare_stage(base, rt, studio, now)? {
            return Ok(false);
        }
        light_studio(studio, pose, user);
        Ok(true)
    }
}

fn fail_target(rt: &mut Runtime, weapon: u32, sig: u64, reason: &str) {
    READY_WEAPON.store(0, Ordering::Release);
    FAILED_SIG.store(sig, Ordering::Release);
    if rt.logged_failure_sig != sig {
        rt.logged_failure_sig = sig;
        log(format!(
            "weapons: action=preview3d fallback weapon=0x{weapon:08X} sig=0x{sig:016X} reason={reason}"
        ));
    }
    rt.ctrl.on_failed(weapon, sig);
    rt.applied_sig = 0;
    rt.parts_attempts = 0;
    rt.parts_sig = sig;
}

/// Clean failure path: deletes any failed preview entity, retires/cancels
/// pending create work, closes the studio camera and backdrop, then records
/// the fallback signature. Never touches the player entity.
fn fail_stage(
    rt: &mut Runtime,
    base: usize,
    entity: Option<[u64; 2]>,
    weapon: u32,
    sig: u64,
    reason: &str,
) {
    READY_WEAPON.store(0, Ordering::Release);
    let held = rt.ctrl.held_entity();
    let mut targets = [None; 2];
    targets[0] = entity;
    if held.is_some() && held != entity {
        targets[1] = held;
    }
    for target in targets.into_iter().flatten() {
        let outcome = unsafe { queue_delete_entity(rt, target) };
        log(format!(
            "weapons: action=preview3d stage=delete entity=0x{:x}:0x{:x} reason=failed result={}",
            target[0], target[1], outcome.as_str()
        ));
    }
    if let Some(task) = rt.task.take() {
        rt.retire(task);
    }
    SCRIPT_CREATE_WANTED.store(false, Ordering::Release);
    rt.req_generation = 0;
    clear_script_create_request();
    rt.drain_cancelled_create();
    if let Some(camera) = rt.camera.take() {
        unsafe { camera.close() };
    }
    unsafe { close_backdrop(base, rt) };
    rt.studio = None;
    rt.pending_studio = None;
    fail_target(rt, weapon, sig, reason);
}

/// Runs once per game frame on the ViceHook script fiber.
pub unsafe fn tick(_base: usize) {
    if !CAP_READY.load(Ordering::Acquire) {
        return;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    let rt = unsafe { &mut *core::ptr::addr_of_mut!(RUNTIME) };
    unsafe { poll_pending_delete(base, rt) };
    unsafe { poll_retired_tasks(base, rt) };

    let target = if DETACHING.load(Ordering::Acquire) {
        Target::hidden()
    } else {
        read_target()
    };
    if !target.active {
        if FAILED_SIG.swap(0, Ordering::AcqRel) != 0 {
            rt.logged_failure_sig = 0;
        }
        rt.lost_retries = 0;
        SCRIPT_CREATE_WANTED.store(false, Ordering::Release);
        rt.req_generation = 0;
    }
    if !matches!(rt.ctrl.phase, Phase::Preparing { .. })
        && (SCRIPT_CREATE_WANTED.load(Ordering::Acquire) || rt.req_generation != 0)
    {
        clear_script_create_request();
        rt.req_generation = 0;
    }
    if rt.req_generation == 0 {
        rt.drain_cancelled_create();
    }
    let now = now_ms();
    if !rt.backdrop.active {
        rt.drain_stale_object();
    }
    let action = rt.ctrl.step(target, now, REST_DELAY_MS);
    let mut parts_handled_this_tick = false;
    match action {
        Action::None => {}
        Action::StartPrepare { weapon, sig, keep } => {
            let aspect = unsafe { current_aspect() };
            let (studio, mode) = if let Some(prev) = rt.studio {
                (Some(prev.reuse_for(weapon, aspect)), "reused")
            } else {
                (
                    unsafe { call_native(NAT_GET_GAMEPLAY_CAM_COORD, &[]) }
                        .and_then(|r| Studio::new(unpack_vec3(r[0], r[1]), weapon, aspect)),
                    "opened",
                )
            };
            if let Some(s) = studio {
                log(format!(
                    "weapons: action=preview3d stage=studio mode={mode} weapon=0x{weapon:08X} pos=({:.2},{:.2},{:.2}) aspect={:.3} distance={:.2} result=ok",
                    s.pos[0], s.pos[1], s.pos[2], s.metrics.aspect, s.distance
                ));
            }
            if studio.is_none() {
                rt.pending_studio = None;
                fail_stage(rt, base, None, weapon, sig, "no_camera");
            } else if keep.is_some() && rt.studio.is_some() {
                // Keep presenting the previous weapon with its locked studio
                // until the incoming task is ready; only the new create pose
                // uses the pending studio framing.
                rt.pending_studio = studio;
            } else {
                rt.studio = studio;
                rt.pending_studio = None;
            }
            clear_script_create_request();
            rt.req_generation = 0;
        }
        Action::RetireTask => {
            if let Some(task) = rt.task.take() {
                rt.retire(task);
            }
            rt.pending_studio = None;
        }
        Action::TeardownEntity { entity } => {
            READY_WEAPON.store(0, Ordering::Release);
            let outcome = unsafe { queue_delete_entity(rt, entity) };
            log(format!(
                "weapons: action=preview3d stage=delete entity=0x{:x}:0x{:x} result={}",
                entity[0], entity[1], outcome.as_str()
            ));
            if let Some(task) = rt.task.take() {
                rt.retire(task);
            }
            rt.pending_studio = None;
            rt.applied_sig = 0;
        }
        Action::ApplyParts { entity, sig } => {
            parts_handled_this_tick = true;
            if rt.parts_sig != sig {
                rt.parts_sig = sig;
                rt.parts_attempts = 0;
            }
            match unsafe { apply_components(base, entity, &target) } {
                Ok(()) => {
                    rt.applied_sig = sig;
                    rt.parts_attempts = 0;
                    rt.lost_retries = 0;
                    log(format!(
                        "weapons: action=preview3d stage=parts weapon=0x{:08X} entity=0x{:x}:0x{:x} parts={} finish={:?} result=ok",
                        target.build.view.hash,
                        entity[0],
                        entity[1],
                        target.build.parts().len(),
                        target.build.finish
                    ));
                    if rt.logged_finish != target.build.finish {
                        rt.logged_finish = target.build.finish;
                        log(format!(
                            "weapons: action=preview3d stage=finish weapon=0x{:08X} index={:?} result=ok",
                            target.build.view.hash, target.build.finish
                        ));
                    }
                }
                Err(reason) => {
                    rt.parts_attempts = rt.parts_attempts.saturating_add(1);
                    if rt.parts_attempts >= 3 {
                        fail_stage(
                            rt,
                            base,
                            Some(entity),
                            target.build.view.hash,
                            sig,
                            &format!("parts_{reason}"),
                        );
                    } else if rt.parts_attempts == 1 {
                        log(format!(
                            "weapons: action=preview3d stage=parts weapon=0x{:08X} result=retry reason={reason}",
                            target.build.view.hash
                        ));
                    }
                }
            }
        }
    }

    // Preload/poll the persistent studio stage while the weapon task is still
    // preparing/creating so switching is not serialized behind backdrop model
    // load and object creation.
    if target.active && matches!(rt.ctrl.phase, Phase::Preparing { .. } | Phase::Creating { .. }) {
        if let Some(studio) = rt.pending_studio.or(rt.studio) {
            if let Err(reason) = unsafe { prepare_stage(base, rt, studio, now) } {
                if let Phase::Preparing { weapon, sig, .. } | Phase::Creating { weapon, sig, .. } =
                    rt.ctrl.phase
                {
                    fail_stage(rt, base, None, weapon, sig, reason);
                }
            }
        }
    }

    match rt.ctrl.phase {
        Phase::Preparing { weapon, sig, started_ms } if target.active && target.build.view.hash == weapon => {
            let Some(studio) = rt.pending_studio.or(rt.studio) else {
                fail_stage(rt, base, None, weapon, sig, "no_studio");
                return;
            };
            if SCRIPT_HOOK_STATE.load(Ordering::Acquire) == SCRIPT_HOOK_ON {
                if rt.req_generation != 0 {
                    let req_w = SCRIPT_CREATE_WEAPON.load(Ordering::Acquire);
                    let req_sig = SCRIPT_CREATE_SIG.load(Ordering::Acquire);
                    if req_w != weapon || req_sig != sig {
                        SCRIPT_CREATE_WANTED.store(false, Ordering::Release);
                        rt.req_generation = 0;
                    }
                }
                let mut adopted = false;
                if let Some(res) = take_script_create_result() {
                    if rt.req_generation != 0 && res.generation == rt.req_generation {
                        rt.req_generation = 0;
                        match res.kind {
                            ScriptCreateOutcome::Created(task) => {
                                if task.weapon == weapon {
                                    rt.ctrl.on_created(weapon, sig, now_ms());
                                    rt.task = Some(task);
                                    adopted = true;
                                } else {
                                    rt.retire(task);
                                }
                            }
                            ScriptCreateOutcome::Failed(reason) => {
                                if target.active
                                    && target.build.view.hash == weapon
                                    && target.sig() == sig
                                {
                                    fail_stage(rt, base, None, weapon, sig, reason);
                                }
                            }
                            ScriptCreateOutcome::Retry => {}
                        }
                    } else if let ScriptCreateOutcome::Created(task) = res.kind {
                        rt.retire(task);
                    }
                }
                if !adopted && matches!(rt.ctrl.phase, Phase::Preparing { .. }) {
                    let can_publish = rt.req_generation == 0
                        && !SCRIPT_CREATE_WANTED.load(Ordering::Acquire)
                        && !SCRIPT_HOOK_BUSY.load(Ordering::Acquire);
                    if can_publish {
                        // A cancelled hook may have finished during this tick.
                        // Drain its handle before reserving another slot.
                        rt.drain_cancelled_create();
                    }
                    if can_publish && rt.retired.iter().any(|slot| !slot.active) {
                        let valid = unsafe {
                            call_native(NAT_IS_WEAPON_VALID, &[weapon as u64])
                        }
                        .is_some_and(|r| r[0] & 0xff != 0);
                        if !valid {
                            fail_stage(rt, base, None, weapon, sig, "weapon_invalid");
                        } else {
                            let pose = studio.pose(target.pose);
                            {
                                let mut slot = SCRIPT_CREATE_POSE
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner());
                                *slot = Some(pose);
                            }
                            let generation = SCRIPT_REQ_GEN_COUNTER
                                .fetch_add(1, Ordering::AcqRel)
                                .wrapping_add(1)
                                .max(1);
                            let fiber = unsafe { pin_context(base) };
                            SCRIPT_FIBER_TID.store(fiber.tid, Ordering::Release);
                            SCRIPT_FIBER_TABLE.store(fiber.table, Ordering::Release);
                            SCRIPT_CREATE_WEAPON.store(weapon, Ordering::Release);
                            SCRIPT_CREATE_SIG.store(sig, Ordering::Release);
                            SCRIPT_CREATE_GEN.store(generation, Ordering::Release);
                            rt.req_generation = generation;
                            SCRIPT_CREATE_WANTED.store(true, Ordering::Release);
                        }
                    }
                    if now.saturating_sub(started_ms) >= TOKEN_TIMEOUT_MS {
                        SCRIPT_CREATE_WANTED.store(false, Ordering::Release);
                        rt.req_generation = 0;
                        rt.drain_cancelled_create();
                        let reason = if rt.retired.iter().all(|slot| slot.active) {
                            "retire_full"
                        } else {
                            "script_thread_timeout"
                        };
                        fail_stage(rt, base, None, weapon, sig, reason);
                    }
                }
            } else {
                match unsafe { rt.token.poll(base, IMAGE_SIZE.load(Ordering::Acquire)) } {
                    TokenPoll::Found(token) => {
                        match unsafe {
                            create_weapon_object(
                                base,
                                &target,
                                token,
                                rt.token.slot_cache,
                                studio.pose(target.pose),
                                None,
                            )
                        } {
                            Ok(task) => {
                                rt.ctrl.on_created(weapon, sig, now_ms());
                                rt.task = Some(task);
                            }
                            Err(reason) => fail_stage(rt, base, None, weapon, sig, reason),
                        }
                    }
                    TokenPoll::NotFound => {
                        if now.saturating_sub(started_ms) >= 250 {
                            fail_stage(rt, base, None, weapon, sig, "no_task_token");
                        }
                    }
                    TokenPoll::Pending => {
                        if now.saturating_sub(started_ms) >= TOKEN_TIMEOUT_MS {
                            fail_stage(rt, base, None, weapon, sig, "token_timeout");
                        }
                    }
                }
            }
        }
        Phase::Creating { weapon, sig, .. } => {
            match unsafe { poll_active_task(base, rt, now_ms()) } {
                TaskPoll::Running => {}
                TaskPoll::Done(entity) => {
                    if unsafe { entity_exists(entity) } {
                        unsafe { configure_entity(base, entity) };
                        if let Some(old) = rt.ctrl.held_entity() {
                            let outcome = unsafe { queue_delete_entity(rt, old) };
                            log(format!(
                                "weapons: action=preview3d stage=delete entity=0x{:x}:0x{:x} reason=replaced result={}",
                                old[0], old[1], outcome.as_str()
                            ));
                        }
                        if let Some(pending) = rt.pending_studio.take() {
                            rt.studio = Some(pending);
                        }
                        rt.ctrl.on_task_done(weapon, sig, entity);
                        rt.applied_sig = 0;
                        rt.parts_attempts = 0;
                        rt.parts_sig = 0;
                        rt.logged_finish = None;
                        rt.lost_retries = 0;
                        rt.bounds_wait_started = now_ms();
                    } else {
                        fail_stage(rt, base, None, weapon, sig, "entity_missing");
                    }
                }
                TaskPoll::Refused { status, error } => {
                    fail_stage(
                        rt,
                        base,
                        None,
                        weapon,
                        sig,
                        &format!("task_refused_status_{status}_err_{error}"),
                    );
                }
                TaskPoll::TimedOut => fail_stage(rt, base, None, weapon, sig, "task_timeout"),
            }
        }
        Phase::Showing { weapon, sig, entity } if target.active && target.build.view.hash == weapon => {
            if !unsafe { entity_exists(entity) } {
                fail_stage(rt, base, None, weapon, sig, "entity_lost");
            } else {
                if !parts_handled_this_tick && rt.applied_sig != sig {
                    if rt.parts_sig != sig {
                        rt.parts_sig = sig;
                        rt.parts_attempts = 0;
                    }
                    match unsafe { apply_components(base, entity, &target) } {
                        Ok(()) => {
                            rt.applied_sig = sig;
                            rt.parts_attempts = 0;
                            log(format!(
                                "weapons: action=preview3d stage=parts weapon=0x{weapon:08X} entity=0x{:x}:0x{:x} parts={} finish={:?} result=ok",
                                entity[0],
                                entity[1],
                                target.build.parts().len(),
                                target.build.finish
                            ));
                            if rt.logged_finish != target.build.finish {
                                rt.logged_finish = target.build.finish;
                                log(format!(
                                    "weapons: action=preview3d stage=finish weapon=0x{weapon:08X} index={:?} result=ok",
                                    target.build.finish
                                ));
                            }
                        }
                        Err(reason) => {
                            rt.parts_attempts = rt.parts_attempts.saturating_add(1);
                            if rt.parts_attempts >= 3 {
                                fail_stage(
                                    rt,
                                    base,
                                    Some(entity),
                                    weapon,
                                    sig,
                                    &format!("parts_{reason}"),
                                );
                            } else if rt.parts_attempts == 1 {
                                log(format!(
                                    "weapons: action=preview3d stage=parts weapon=0x{weapon:08X} result=retry reason={reason}"
                                ));
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }

    // Present whichever entity is currently visible: either the target once
    // showing, or the previous weapon held on screen during a switch.
    if let Some(show) = rt.ctrl.displayed()
        && target.active
    {
        let is_target = matches!(
            rt.ctrl.phase,
            Phase::Showing { weapon, .. } if weapon == show.weapon
        ) && target.build.view.hash == show.weapon;
        let framed = if is_target {
            framing_ready(rt, show.entity, now_ms(), target.build.view.bits)
        } else {
            true
        };
        if rt.studio.is_some_and(|s| s.weapon == show.weapon) {
            let result = unsafe { present(rt, show.entity, target.pose) };
            match result {
                Ok(true) if is_target && framed && READY_WEAPON.load(Ordering::Acquire) != show.weapon => {
                    READY_WEAPON.store(show.weapon, Ordering::Release);
                    log(format!(
                        "weapons: action=preview3d stage=ready weapon=0x{:08X} entity=0x{:x}:0x{:x} result=ok",
                        show.weapon, show.entity[0], show.entity[1]
                    ));
                }
                Ok(_) => {}
                Err(reason) => {
                    let (fail_weapon, fail_sig) = if is_target {
                        (show.weapon, show.sig)
                    } else {
                        match rt.ctrl.phase {
                            Phase::Preparing { weapon, sig, .. }
                            | Phase::Creating { weapon, sig, .. } => (weapon, sig),
                            _ => (show.weapon, show.sig),
                        }
                    };
                    fail_stage(rt, base, Some(show.entity), fail_weapon, fail_sig, reason);
                }
            }
        }
    }
    let session_active = target.active && !DETACHING.load(Ordering::Acquire);
    if !session_active {
        // Workbench/menu closed (or detaching): close the persistent studio
        // camera, delete the backdrop occluder (verified), release its model
        // and clear session flags.
        READY_WEAPON.store(0, Ordering::Release);
        if let Some(camera) = rt.camera.take() {
            unsafe { camera.close() };
        }
        unsafe { close_backdrop(base, rt) };
        rt.studio = None;
        rt.pending_studio = None;
        rt.backdrop_blocked = None;
    } else if rt.ctrl.active_entity().is_none() {
        // Weapon switch/teardown gap: keep the persistent backdrop and
        // fixed studio camera alive; only the 2D/3D stage availability resets.
        READY_WEAPON.store(0, Ordering::Release);
    }
    LIVE_ENTITY_ACTIVE.store(
        rt.ctrl.active_entity().is_some()
            || rt.pending_delete.iter().any(|p| p.is_some())
            || rt.task.is_some()
            || rt.backdrop.has_resources()
            || rt.camera.is_some(),
        Ordering::Release,
    );
}

// ---------------------------------------------------------------------------
// UI-thread mailbox and camera input
// ---------------------------------------------------------------------------

struct ViewCamera {
    pose: UserPose,
    last_hash: u32,
    last_x: i32,
    last_y: i32,
    r3: bool,
    dragging_left: bool,
    dragging_right: bool,
}

impl ViewCamera {
    const fn new() -> Self {
        Self {
            pose: UserPose { yaw: 0., pitch: 0., zoom: 1., pan_x: 0., pan_y: 0. },
            last_hash: 0,
            last_x: 0,
            last_y: 0,
            r3: false,
            dragging_left: false,
            dragging_right: false,
        }
    }
    fn orbit_pad(&mut self, pad: XInputGamepad, dt_ms: f32) -> bool {
        let pressed = pad.buttons & crate::pad::BTN_RIGHT_THUMB != 0;
        let reset = pressed && !self.r3;
        self.r3 = pressed;
        if reset {
            self.reset();
            return true;
        }
        let x = f32::from(pad.thumb_rx);
        let y = f32::from(pad.thumb_ry);
        let mag = x.hypot(y);
        const DEAD: f32 = 8689.; // XInput right-stick dead zone
        if mag <= DEAD || pressed {
            return false;
        }
        let gain = ((mag - DEAD) / (32767. - DEAD)).min(1.).powf(1.5);
        let step = gain * dt_ms.clamp(0., 50.) * 0.001 / mag;
        self.pose.yaw += x * step * 2.6;
        self.pose.pitch -= y * step * 1.65;
        self.pose = self.pose.clamp();
        true
    }

    fn reset(&mut self) {
        self.pose = UserPose::default();
    }
    fn consume_pointer(&mut self, p: PointerState) {
        self.dragging_left = p.left;
        self.dragging_right = p.right;
        self.last_x = p.x;
        self.last_y = p.y;
    }
}

static UI_CAMERA: std::sync::Mutex<ViewCamera> = std::sync::Mutex::new(ViewCamera::new());

fn apply_pointer(cam: &mut ViewCamera, p: PointerState) {
    if !p.moved && !p.left && !p.right && p.wheel == 0 {
        cam.consume_pointer(p);
        return;
    }
    let dx = if cam.dragging_left || cam.dragging_right {
        (p.x - cam.last_x).clamp(-120, 120) as f32
    } else {
        0.0
    };
    let dy = if cam.dragging_left || cam.dragging_right {
        (p.y - cam.last_y).clamp(-120, 120) as f32
    } else {
        0.0
    };
    if cam.dragging_left && p.left {
        cam.pose.yaw += dx * 0.008;
        cam.pose.pitch += dy * 0.006;
    }
    if cam.dragging_right && p.right {
        cam.pose.pan_x += dx * 0.0018;
        cam.pose.pan_y -= dy * 0.0018;
    }
    if p.wheel != 0 {
        cam.pose.zoom *= (p.wheel as f32 / 120. * 0.12).exp();
    }
    cam.pose = cam.pose.clamp();
    cam.dragging_left = p.left;
    cam.dragging_right = p.right;
    cam.last_x = p.x;
    cam.last_y = p.y;
}

fn write_mailbox(active: bool, build: Build, pose: UserPose, since_ms: u64) {
    W_SEQ.fetch_add(1, Ordering::AcqRel);
    W_ACTIVE.store(active, Ordering::Relaxed);
    W_HASH.store(build.view.hash, Ordering::Relaxed);
    W_BITS.store(build.view.bits, Ordering::Relaxed);
    W_FINISH.store(
        build.finish.map_or(u32::MAX, |v| v as u32),
        Ordering::Relaxed,
    );
    W_SINCE.store(since_ms, Ordering::Relaxed);
    W_YAW.store(pose.yaw.to_bits(), Ordering::Relaxed);
    W_PITCH.store(pose.pitch.to_bits(), Ordering::Relaxed);
    W_ZOOM.store(pose.zoom.to_bits(), Ordering::Relaxed);
    W_PAN_X.store(pose.pan_x.to_bits(), Ordering::Relaxed);
    W_PAN_Y.store(pose.pan_y.to_bits(), Ordering::Relaxed);
    W_SEQ.fetch_add(1, Ordering::Release);
}

/// Pure stage-visibility rule: once any live preview entity is displayed,
/// keep the live stage visible while the next selection prepares/creates (the
/// previous weapon stays rendered until the ready swap). A failed target still
/// drops to the 2D fallback immediately.
fn stage_visible(presented: u32, failed_sig: u64, build: Build) -> bool {
    if presented == 0 {
        return false;
    }
    let hash = build.view.hash;
    if hash == 0 || !WEAPONS.iter().any(|w| w.hash == hash) {
        return false;
    }
    failed_sig != signature(build)
}

pub fn stage_available(build: Build) -> bool {
    if !CAP_READY.load(Ordering::Acquire) || DETACHING.load(Ordering::Acquire) {
        return false;
    }
    stage_visible(
        READY_WEAPON.load(Ordering::Acquire),
        FAILED_SIG.load(Ordering::Acquire),
        build,
    )
}

/// Only workbench targets take exclusive ownership of the gamepad axes.
pub fn owns_axes() -> bool {
    W_ACTIVE.load(Ordering::Acquire)
}

/// Requests the camera pose reset (R key in the workbench).
pub fn request_reset() {
    UI_RESET_REQ.store(true, Ordering::Release);
}

/// Called every UI frame by `tabs::weapons::preview3d_frame`. Returns true when
/// the stage mode (3D vs 2D fallback) changed and a repaint is needed.
pub fn ui_step(
    active: bool,
    build: Build,
    dt_ms: f32,
    pad: XInputGamepad,
    using_pad: &mut bool,
) -> bool {
    let pointer = crate::input_block::pointer_frame();
    let mut cam = UI_CAMERA.lock().unwrap_or_else(|e| e.into_inner());
    if active && build.view.hash != 0 {
        if cam.last_hash != build.view.hash {
            cam.last_hash = build.view.hash;
            cam.reset();
            cam.consume_pointer(pointer);
        }
        if UI_RESET_REQ.swap(false, Ordering::AcqRel) {
            cam.reset();
            cam.consume_pointer(pointer);
        }
        if pointer.left || pointer.right || pointer.wheel != 0 {
            *using_pad = false;
        } else if cam.orbit_pad(pad, dt_ms) {
            *using_pad = true;
        }
        apply_pointer(&mut cam, pointer);
        let sig = signature(build);
        let prev = UI_LAST_SIG.swap(sig, Ordering::AcqRel);
        if prev != sig {
            W_SINCE.store(now_ms(), Ordering::Relaxed);
            FAILED_SIG.store(0, Ordering::Release);
        }
        write_mailbox(true, build, cam.pose, W_SINCE.load(Ordering::Relaxed));
    } else {
        UI_RESET_REQ.store(false, Ordering::Release);
        cam.consume_pointer(pointer);
        cam.last_hash = 0;
        cam.r3 = false;
        UI_LAST_SIG.store(0, Ordering::Release);
        if W_ACTIVE.load(Ordering::Acquire) {
            write_mailbox(false, Build::default(), UserPose::default(), 0);
        }
    }
    let avail = active && stage_available(build);
    let prev = LAST_STAGE_AVAIL.swap(avail, Ordering::AcqRel);
    prev != avail
}

/// Clears UI-side drag/camera state when the menu session closes.
pub fn ui_session_end() {
    let mut cam = UI_CAMERA.lock().unwrap_or_else(|e| e.into_inner());
    cam.consume_pointer(PointerState {
        x: 0, y: 0, left: false, right: false, wheel: 0, moved: false,
    });
    cam.last_hash = 0;
    cam.r3 = false;
    cam.reset();
    UI_RESET_REQ.store(false, Ordering::Release);
    UI_LAST_SIG.store(0, Ordering::Release);
    LAST_STAGE_AVAIL.store(false, Ordering::Release);
    if W_ACTIVE.load(Ordering::Acquire) {
        write_mailbox(false, Build::default(), UserPose::default(), 0);
    }
    crate::input_block::reset_pointer();
}

pub fn hide() {
    if W_ACTIVE.load(Ordering::Acquire) {
        write_mailbox(false, Build::default(), UserPose::default(), 0);
    }
}

// ---------------------------------------------------------------------------
// Unit tests (pure logic, zero game calls)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_selects_spec_branch_with_real_draft_components() {
        let pose = ScenePose { pos: [1., 2., 3.], rot: [0., 0., -1.39] };
        for weapon in [0x63701876, 0x78F78BAD, 0x5EA6E528, 0x42A2194A, 0x298D4E30] {
            let build = Build::stock(weapon);
            let list = create_components(build).unwrap();
            let cells = create_cells(weapon, &list, pose, 30751);
            assert_eq!(cells[0..3], [0; 3]); // including both higher-priority keys
            assert_eq!(cells[3], weapon as u64);
            assert_eq!(cells[4], &list as *const ScriptList as u64);
            assert_eq!(cells[5..8], [0; 3]);
            assert_eq!(unpack_vec3(cells[8], cells[9]), pose.pos);
            assert_eq!(unpack_vec3(cells[10], cells[11]), pose.rot);
            assert_eq!(cells[12..20], [2, 0, 0, 1, 0, 0, 0, 30751]);
            assert!(list.count > 0 && list.count <= 40);
            if weapon == 0x298D4E30 {
                assert!(list.hashes.contains(&0x2B2B_F784));
            }
            let actual: Vec<u32> = list.hashes[..list.count as usize].iter().map(|&v| v as u32).collect();
            assert_eq!(actual, desired_components(weapon, &build.parts(), build.finish));
        }
        let (build, skipped) = Build::from_parts(0x298D4E30, &[0xE353_389D], Some(3));
        assert_eq!(skipped, 0);
        let list = create_components(build).unwrap();
        assert!(list.hashes.contains(&0xE353_389D));
        assert!(!list.hashes.contains(&0x2B2B_F784));
        assert!(list.count > create_components(Build::stock(0x298D4E30)).unwrap().count);
    }

    #[test]
    fn job_refusal_requires_readable_stable_scheduler_and_empty_wire() {
        let snap = SubmitSnapshot {
            manager: 0x10000, sequence: Some(65535), wire: Some(0),
            pool_head: Some(1), storage: Some(0x20000),
        };
        assert_eq!(snap.refusal(snap), Some("job_model_request_rejected"));
        assert_eq!(snap.refusal(SubmitSnapshot { sequence: Some(0), ..snap }), None);
        assert_eq!(snap.refusal(SubmitSnapshot { manager: 0x20000, ..snap }), None);
        assert_eq!(snap.refusal(SubmitSnapshot { wire: Some(1), ..snap }), None);
        assert_eq!(snap.refusal(SubmitSnapshot { wire: None, ..snap }), None);
        assert_eq!(snap.refusal(SubmitSnapshot { sequence: None, ..snap }), None);
        let empty = SubmitSnapshot { pool_head: Some(EMPTY_POOL), ..snap };
        assert_eq!(empty.refusal(empty), Some("job_pool_empty"));
    }

    #[test]
    fn wire_id_matches_weak_task_reference_even_when_another_job_is_last() {
        let mut rows = [[0u32; WIRE_ENTRY_STRIDE / 4]; 2];
        rows[0][1] = 0x0008_1234;
        rows[0][5] = 0xb000_0010;
        rows[1][1] = 0x0008_1235;
        rows[1][5] = 0xb000_0020;
        let weak = [0u64, 0xff00_0000_0012_3400, 0x56780];
        let strong = [0u64, 0x98760];
        let mut heap = [0usize; 0x1630 / 8];
        heap[0x1590 / 8] = weak.as_ptr() as usize;
        heap[0x1598 / 8] = 8 << 32;
        heap[0x1610 / 8] = strong.as_ptr() as usize;
        heap[0x1618 / 8] = 8 << 32;
        let heap = heap.as_ptr() as usize;
        let table = rows.as_ptr() as usize;
        let base = (&table as *const usize as usize) - RVA_WIRE_PTR;
        assert_eq!(unsafe { wire_job(base, 2, heap, 0x123400) }, Some(0x0008_1234));
        assert_eq!(unsafe { wire_job(base, 2, heap, 0x98760) }, None);
        assert_eq!(unsafe { resolve_task_handle(heap, 0xb000_0012) }, Some(0x98760));
    }

    #[test]
    fn create_context_matches_game_handler_abi() {
        assert_eq!(size_of::<CreateCall>(), 24);
        assert_eq!(core::mem::offset_of!(CreateCall, args), 0);
        assert_eq!(core::mem::offset_of!(CreateCall, result), 8);
        assert_eq!(core::mem::offset_of!(CreateCall, arg_count), 0x10);
        assert_eq!(core::mem::offset_of!(CreateCall, return_count), 0x14);
        unsafe extern "win64" fn fake_handler(call: *mut CreateCall) {
            let call = unsafe { &mut *call };
            if call.arg_count == 20 && call.return_count == 4 {
                unsafe { *call.result = *call.args.add(19) };
            }
        }
        let mut args = [0; 20];
        args[19] = 0x1234_5678_9abc;
        assert_eq!(unsafe { call_create_handler(fake_handler, &mut args) }, args[19] as usize);
    }

    #[test]
    fn pin_reports_invalid_returns_separately_from_zero_handle() {
        unsafe extern "C-unwind" fn no_handle(_: *mut TaskHolder, _: *mut core::ffi::c_void) {}
        unsafe extern "C-unwind" fn set_handle(h: *mut TaskHolder, _: *mut core::ffi::c_void) {
            unsafe { (*h).0[0] = 0x1234_5678_b000_38d2 };
        }
        let bytes = [0u8; 0x40];
        let task = bytes.as_ptr() as usize;
        assert_eq!(unsafe { pin_task(set_handle, 0) }, Err("null_task"));
        assert_eq!(unsafe { pin_task(set_handle, 1) }, Err("invalid_task_ptr"));
        assert_eq!(unsafe { pin_task(set_handle, usize::MAX) }, Err("unreadable_task"));
        assert_eq!(unsafe { pin_task(no_handle, task) }, Err("zero_strong_handle"));
        assert_eq!(unsafe { pin_task(set_handle, task) }.unwrap().1, 0xb000_38d2);
    }

    #[test]
    fn cancelled_create_retains_its_pin_until_drained() {
        let mut rt = Runtime::new();
        let task = ActiveTask {
            holder: TaskHolder([0xb000_38d2, 0, 0, 0]),
            strong: 0xb000_38d2, tls_slot: 19, token_slot: 19, pin_slot: 19, title_slot: 19,
            task_ptr: 0x12340, pos: [0.; 3], heading: 0., started_ms: 0, last_diag_ms: 0,
            weapon: 1, sig: 2,
        };
        rt.retire(task);
        assert!(rt.retired[0].active);
        assert_eq!(rt.retired[0].holder, task.holder);
        assert_eq!(rt.retired[0].strong, task.strong);
        assert_eq!(rt.retired[0].tls_slot, 19);
    }

    #[test]
    fn entry_requires_live_vm_and_shared_handle_table() {
        let mut ctx = PinContext {
            title_slot: 19, ctx_slot: 19, ctx: 0x12340, vm: 1, frame: 0x23450,
            owner: 0x34560, handler: 0x45670, table: 0x56780, fiber_table: 0x56780,
            stride: 8, ..Default::default()
        };
        assert_eq!(ctx.check_entry(ctx.ctx), Ok(()));
        assert_eq!(ctx.check_entry(0x99990), Err("no_script_context"));
        ctx.vm = 2;
        assert_eq!(ctx.check_entry(ctx.ctx), Err("no_running_frame"));
        ctx.vm = 1;
        ctx.fiber_table += 8;
        assert_eq!(ctx.check_entry(ctx.ctx), Err("fiber_table_mismatch"));
        ctx.ctx_slot = 0;
        assert_eq!(ctx.check_entry(ctx.ctx), Err("pin_tls_mismatch"));
    }

    #[test]
    fn script_list_layout_matches_game_abi() {
        assert_eq!(core::mem::offset_of!(ScriptList, count), 0x08);
        assert_eq!(core::mem::offset_of!(ScriptList, step), 0x10);
        assert_eq!(core::mem::offset_of!(ScriptList, hashes), 0x28);
        let mut l = ScriptList::new();
        assert!(l.push(0x12345678));
        assert_eq!(l.count, 1);
        assert_eq!(l.step, 8);
    }

    #[test]
    fn studio_is_fixed_and_pose_is_bounded_inside_clip_range() {
        let studio = Studio::new([10., 20., 30.], 0x298D4E30, 16. / 9.).unwrap();
        assert_eq!(studio.pos, [10., 20., 360.]);
        assert!(!studio.matches_view([10., 20., 30.]));
        assert!(!studio.matches_view([10., f32::NAN, 360.]));
        assert!(studio.matches_view([10., 20., 360.01]));
        assert!(Studio::new([f32::NAN, 1., 0.], 0x298D4E30, 16. / 9.).is_none());
        let args = studio.camera_args();
        assert_eq!(unpack_vec3(args[1], args[2]), studio.pos);
        assert_eq!(unpack_vec3(args[3], args[4]), [STUDIO_PITCH, 0., 0.]);
        assert!(STUDIO_PITCH.abs() > STUDIO_FOV.to_radians() / 2.);
        let base = studio.pose(UserPose::default());
        let dx = studio.distance * studio_tan_half_fov() * studio.metrics.dx;
        assert!((base.pos[0] - studio.pos[0] - dx).abs() < 1e-5);
        let orbit = studio.pose(UserPose { yaw: 2., pitch: 0.2, ..Default::default() });
        assert_ne!(base.rot, orbit.rot);
        let depth = |p: ScenePose| (p.pos[1] - studio.pos[1]) * STUDIO_PITCH.cos()
            + (p.pos[2] - studio.pos[2]) * STUDIO_PITCH.sin();
        assert!((depth(base) - studio.distance).abs() < 0.0001);
        for w in WEAPONS {
            let frame = Studio::new(studio.pos, w.hash, 16. / 9.).unwrap();
            assert!(frame.distance / 0.65 + 1.5 < STUDIO_FAR);
            let frame_depth = |p: ScenePose| (p.pos[1] - frame.pos[1]) * STUDIO_PITCH.cos()
                + (p.pos[2] - frame.pos[2]) * STUDIO_PITCH.sin();
            let mut max_rise = 0.0_f32;
            for user in [
                UserPose::default(),
                UserPose { yaw: 1.2, pitch: 0.8, zoom: 0.65, ..Default::default() },
                UserPose { yaw: -1.5, pitch: -0.8, zoom: 0.65, ..Default::default() },
                UserPose { yaw: 2.4, pitch: 0.88, zoom: 0.65, ..Default::default() },
            ] {
                let pose = frame.pose(user);
                let d = frame_depth(pose);
                assert!(
                    d > STUDIO_NEAR && d < STUDIO_FAR - 1.5,
                    "weapon {} pose {user:?} depth {d}",
                    w.hash
                );
                let rise = pose.pos[2] - frame.pos[2] + 1.0;
                max_rise = max_rise.max(rise);
            }
            assert!(
                max_rise < BACKDROP_RISE,
                "weapon at {} can reach the backdrop ceiling ({max_rise})",
                w.hash
            );
        }
        assert!(depth(studio.pose(UserPose { zoom: 2., ..Default::default() })) < depth(base));
        // Reusing a live session keeps the fixed camera/backdrop anchor.
        let reused = studio.reuse_for(0x241C85A2, 16. / 9.);
        assert_eq!(reused.pos, studio.pos);
    }

    #[test]
    fn local_axes_match_camera_pose_at_base() {
        let (sp, cp) = STUDIO_PITCH.sin_cos();
        assert_eq!(rotate_local([1., 0., 0.], STUDIO_PITCH, 0.), [1., 0., 0.]);
        let y = rotate_local([0., 1., 0.], STUDIO_PITCH, 0.);
        let z = rotate_local([0., 0., 1.], STUDIO_PITCH, 0.);
        assert!((y[1] - cp).abs() < 1e-6 && (y[2] - sp).abs() < 1e-6);
        assert!((z[1] + sp).abs() < 1e-6 && (z[2] - cp).abs() < 1e-6);
    }

    #[test]
    fn studio_backdrop_model_hash_and_create_abi_match_game() {
        assert_eq!(
            crate::vehicle_preview::model_hash(BACKDROP_MODEL_NAME),
            BACKDROP_MODEL_HASH
        );
        let cells = backdrop_cells(BACKDROP_MODEL_HASH, [1.5, -2.25, 355.], 0x1234);
        assert_eq!(cells.len(), 11);
        assert_eq!(cells[0], BACKDROP_MODEL_HASH);
        assert_eq!(unpack_vec3(cells[1], cells[2]), [1.5, -2.25, 355.]);
        assert_eq!(cells[3], 0); // network off
        assert_eq!(cells[4], 1); // script host object
        assert_eq!(cells[5], 0); // mandatory unused padding cell at +0x28
        assert_eq!(cells[6..10], [0; 4]);
        assert_eq!(cells[10], 0x1234); // object task token
    }

    #[test]
    fn studio_light_cells_cover_the_weapon_without_reaching_the_ceiling() {
        let center = [10., -20., 370.];
        let (sp, cp) = STUDIO_PITCH.sin_cos();
        let pan = UserPose { pan_y: 1., zoom: 0., ..Default::default() }.clamp();
        for light in STUDIO_LIGHTS {
            let cells = light.cells(center);
            assert_eq!(cells[2..5], light.rgb.map(u64::from));
            assert_eq!(cells[5], LIGHT_RANGE.to_bits() as u64);
            assert_eq!(cells[6], light.intensity.to_bits() as u64);
            let world = unpack_vec3(cells[0], cells[1]);
            let delta = std::array::from_fn(|i| world[i] - center[i]);
            let offset = rotate_local(delta, -STUDIO_PITCH, 0.);
            for i in 0..3 {
                assert!((offset[i] - light.offset[i]).abs() < 0.0001);
            }
            // Enclose a rotating 1.6 m rifle, including rail and magazine.
            let radius = 0.8f32.hypot(0.12).hypot(0.28);
            assert!(offset[0].hypot(offset[1]).hypot(offset[2]) + radius < LIGHT_RANGE);
            for aspect in [0.5, 4. / 3., 16. / 9., 32. / 9., 8.] {
                let up = studio_tan_half_fov() * frame_metrics(aspect).dy + pan.pan_y * PAN_FACTOR;
                let rise = MAX_FIT_DISTANCE / pan.zoom * (sp + cp * up);
                assert!(rise + delta[2] + LIGHT_RANGE < BACKDROP_RISE);
            }
        }
        let [key, fill, catch, rim] = STUDIO_LIGHTS;
        assert!(key.offset[1] < 0. && fill.offset[1] < 0. && catch.offset[1] < 0.);
        assert!(key.offset[0] < 0. && fill.offset[0] > 0.);
        assert!(rim.offset[1] > 0. && rim.offset[2] > 0.);
        assert!(key.intensity > fill.intensity && fill.intensity > catch.intensity);
    }

    #[test]
    fn front_lighting_reaches_both_ends_of_a_long_gun_evenly() {
        // Compare placement on a flat camera-facing test surface using
        // cosine incidence and inverse-square falloff. This estimates
        // relative coverage only; in-game materials and exposure vary.
        let incident = |x: f32| STUDIO_LIGHTS.iter().map(|light| {
            let [lx, ly, lz] = light.offset;
            let d = (lx - x).hypot(ly).hypot(lz);
            light.intensity * (-ly).max(0.) / d.powi(3)
        }).sum::<f32>();
        let center = incident(0.);
        for x in [-0.8, -0.4, 0.4, 0.8] {
            assert!((0.8..1.2).contains(&(incident(x) / center)));
        }
    }

    #[test]
    fn lighting_follows_pan_and_zoom_without_orbiting_with_the_model_origin() {
        let mut studio = Studio::new([2., 4., 30.], 0x298D4E30, 16. / 9.).unwrap();
        studio.bounds.center = [0.21, -0.02, 0.07];
        let default = UserPose::default();
        let base = lighting_center(studio, studio.pose(default), default);
        for zoom in [0.65, 1., 2.3] {
            let user = UserPose { pan_x: 0.2, pan_y: -0.3, zoom, ..default };
            let center = lighting_center(studio, studio.pose(user), user);
            assert_ne!(center, base);
            for yaw in [-2.4, 1.2, std::f32::consts::PI] {
                for pitch in [-MAX_USER_PITCH, 0., MAX_USER_PITCH] {
                    let orbit = UserPose { yaw, pitch, ..user };
                    let rotated = lighting_center(studio, studio.pose(orbit), orbit);
                    assert!(center.iter().zip(rotated).all(|(a, b)| (a - b).abs() < 0.0001));
                }
            }
        }
    }

    #[test]
    fn studio_ceiling_clears_zoomed_out_weapons_at_maximum_pan_and_pitch() {
        // Conservative bound independent of yaw/pitch: even a 3.5 m box
        // (maximum accepted on every axis) stays below the underside.
        let (sp, cp) = STUDIO_PITCH.sin_cos();
        let pan = UserPose { pan_y: 1., zoom: 0., ..Default::default() }.clamp();
        for aspect in [0.5, 4. / 3., 16. / 9., 21. / 9., 32. / 9., 8.] {
            let up = studio_tan_half_fov() * frame_metrics(aspect).dy + pan.pan_y * PAN_FACTOR;
            let height = MAX_FIT_DISTANCE / pan.zoom * (sp + cp * up);
            assert!(height + 1.75 * 3f32.sqrt() < BACKDROP_RISE);
        }
    }

    #[test]
    fn studio_backdrop_ceiling_covers_every_camera_ray_for_all_aspects() {
        let studio = Studio::new([0., 0., 30.], 0x298D4E30, 16. / 9.).unwrap();
        let tan_v = studio_tan_half_fov();
        let (sp, cp) = STUDIO_PITCH.sin_cos();
        assert!(sp - cp * tan_v > 0., "bottom camera ray must point above the horizon");
        let p = studio.pos;
        let c = studio.backdrop_pos();
        let (min_x, max_x, min_y, max_y) = backdrop_footprint(BACKDROP_SCALE);
        assert!((c[2] - p[2] - BACKDROP_RISE).abs() < 1e-4);
        for aspect in [16. / 9., 21. / 9., 4. / 3., 16. / 10., 32. / 9., 8.0, 0.5] {
            for nx in [-1., -0.5, 0., 0.5, 1.] {
                for ny in [-1., 0., 1.] {
                    let dx = nx * tan_v * aspect;
                    let dy = cp + ny * tan_v * (-sp);
                    let dz = sp + ny * tan_v * cp;
                    assert!(dz > 0.);
                    let t = BACKDROP_RISE / dz;
                    let hit = [p[0] + dx * t, p[1] + dy * t, p[2] + dz * t];
                    let lx = hit[0] - c[0];
                    let ly = hit[1] - c[1];
                    assert!(lx >= min_x && lx <= max_x, "aspect {aspect} ray {nx},{ny} misses x coverage {lx}");
                    assert!(ly >= min_y && ly <= max_y, "aspect {aspect} ray {nx},{ny} misses y coverage {ly}");
                    assert!((hit[2] - (p[2] + BACKDROP_RISE)).abs() < 1e-3);
                    let ray_len = t * (dx * dx + dy * dy + dz * dz).sqrt();
                    assert!(ray_len < STUDIO_FAR, "aspect {aspect} ray {nx},{ny} beyond far clip {ray_len}");
                }
            }
        }
    }

    #[test]
    fn local_bounds_parsing_rejects_invalid_and_keeps_valid_boxes() {
        let ok = parse_local_bounds([-0.5, -0.08, -0.2, 0.], [0.5, 0.08, 0.2, 0.])
            .expect("valid symmetric bounds");
        assert_eq!(ok.center, [0., 0., 0.]);
        assert_eq!(ok.half, [0.5, 0.08, 0.2]);
        let reversed = parse_local_bounds([0.2, 0.1, 0.4, 0.], [-0.4, -0.1, -0.1, 0.])
            .expect("reversed min/max normalises");
        assert!((reversed.center[0] + 0.1).abs() < 1e-6);
        assert!(parse_local_bounds([0., 0., 0., 0.], [0., 0., 0., 0.]).is_none());
        assert!(parse_local_bounds([f32::NAN, 0., 0., 0.], [1., 1., 1., 0.]).is_none());
        assert!(parse_local_bounds([10., 0., 0., 0.], [11., 1., 1., 0.]).is_none());
    }

    #[test]
    fn framing_metrics_match_workbench_stage_rect() {
        // V3 workbench::layout at 1600x900, x=447.6..1210.8, y=106..764.
        let m = frame_metrics(16. / 9.);
        assert_eq!((m.vw, m.vh), (1600., 900.));
        assert!((m.stage_w - 763.2).abs() < 0.1);
        assert!((m.stage_h - 658.).abs() < 0.1);
        assert!((m.kw - m.stage_w / m.vh).abs() < 1e-6);
        assert!((m.kh - m.stage_h / m.vh).abs() < 1e-6);
        assert!((m.dx - 58.4 / 900.).abs() < 1e-6);
        assert!((m.dy - 30. / 900.).abs() < 1e-6);
        // 1280x960 is the 4:3 virtual design space 1360x1020.
        let c = frame_metrics(4. / 3.);
        assert_eq!((c.vw, c.vh), (1360., 1020.));
        assert!((c.stage_w - 640.79).abs() < 0.1);
        assert!((c.stage_h - 745.73).abs() < 0.1);
        // 2560x1080 -> virtual 2133.33 x 900.
        let wide = frame_metrics(2560. / 1080.);
        assert!((wide.vh - 900.).abs() < 1e-4);
        assert!((wide.vw - 2133.333).abs() < 0.01);
        assert!(wide.kw > m.kw && (wide.kh - m.kh).abs() < 1e-6);
    }

    fn project_bounds_corners(
        studio: Studio,
        bounds: LocalBounds,
        user: UserPose,
    ) -> ([f32; 2], [f32; 2]) {
        let pose = studio.pose(user);
        let m = studio.metrics;
        let (sp, cp) = STUDIO_PITCH.sin_cos();
        let tan = studio_tan_half_fov();
        let tilt = STUDIO_PITCH + user.pitch;
        let mut min = [f32::MAX; 2];
        let mut max = [f32::MIN; 2];
        for sx in [-1., 1.] {
            for sy in [-1., 1.] {
                for sz in [-1., 1.] {
                    let c = [
                        bounds.center[0] + sx * bounds.half[0],
                        bounds.center[1] + sy * bounds.half[1],
                        bounds.center[2] + sz * bounds.half[2],
                    ];
                    let off = rotate_local(c, tilt, user.yaw);
                    let rel = [
                        pose.pos[0] + off[0] - studio.pos[0],
                        pose.pos[1] + off[1] - studio.pos[1],
                        pose.pos[2] + off[2] - studio.pos[2],
                    ];
                    let depth = rel[1] * cp + rel[2] * sp;
                    assert!((STUDIO_NEAR..STUDIO_FAR).contains(&depth));
                    let up = rel[1] * (-sp) + rel[2] * cp;
                    let x = rel[0] / (depth * tan * m.aspect);
                    let y = up / (depth * tan);
                    min[0] = min[0].min(x);
                    max[0] = max[0].max(x);
                    min[1] = min[1].min(y);
                    max[1] = max[1].max(y);
                }
            }
        }
        (min, max)
    }

    #[test]
    fn framing_fits_full_weapon_in_stage_for_all_aspects_and_orbits() {
        let aspects = [16. / 9., 21. / 9., 4. / 3., 16. / 10., 32. / 9., 1.6];
        let boxes = [
            LocalBounds { center: [0., 0., 0.], half: [0.64, 0.10, 0.22] }, // rifle fallback
            LocalBounds { center: [0.08, 0.01, -0.02], half: [0.52, 0.07, 0.16] }, // measured long gun
            LocalBounds { center: [-0.04, 0., 0.01], half: [0.24, 0.07, 0.16] }, // handgun
            LocalBounds { center: [0., 0., 0.], half: [0.80, 0.14, 0.30] }, // heavy upper bound
        ];
        let poses = [
            UserPose::default(),
            UserPose { yaw: 0.7, pitch: 0.4, ..Default::default() },
            UserPose { yaw: 2.4, pitch: -0.6, ..Default::default() },
            UserPose { yaw: -1.2, pitch: 0.8, ..Default::default() },
        ];
        for aspect in aspects {
            for bounds in boxes {
                let mut studio = Studio::new([7., -3., 20.], 0x298D4E30, aspect).unwrap();
                studio.lock_framing(Some(bounds), 0);
                let m = studio.metrics;
                let cx_ndc = m.dx / m.aspect;
                let half_ndc_x = m.kw / m.aspect;
                let half_ndc_y = m.kh;
                for user in poses {
                    let (min, max) = project_bounds_corners(studio, bounds, user);
                    assert!(
                        min[0] >= cx_ndc - half_ndc_x * 0.995 && max[0] <= cx_ndc + half_ndc_x * 0.995,
                        "aspect {aspect} x clipped {:?} {:?} bounds {bounds:?} pose {user:?}",
                        (min[0], max[0]),
                        (half_ndc_x, half_ndc_y)
                    );
                    assert!(
                        min[1] >= m.dy - half_ndc_y * 0.995 && max[1] <= m.dy + half_ndc_y * 0.995,
                        "aspect {aspect} y clipped {:?} {:?} bounds {bounds:?} pose {user:?}",
                        (min[1], max[1]),
                        (m.dy - half_ndc_y, m.dy + half_ndc_y)
                    );
                    // The locked envelope pivot sits on the stage centre.
                    let twist = UserPose { yaw: user.yaw + 1.0, ..user };
                    let pose = studio.pose(twist);
                    let off = rotate_local(studio.bounds.center, STUDIO_PITCH + twist.pitch, twist.yaw);
                    let rel = [
                        pose.pos[0] + off[0] - studio.pos[0],
                        pose.pos[1] + off[1] - studio.pos[1],
                        pose.pos[2] + off[2] - studio.pos[2],
                    ];
                    let depth = rel[1] * STUDIO_PITCH.cos() + rel[2] * STUDIO_PITCH.sin();
                    let up = rel[1] * (-STUDIO_PITCH.sin()) + rel[2] * STUDIO_PITCH.cos();
                    let cx = rel[0] / (depth * studio_tan_half_fov() * m.aspect);
                    let cy = up / (depth * studio_tan_half_fov());
                    assert!((cx - cx_ndc).abs() < 1e-4, "bounds centre not horizontally centred: {cx}");
                    assert!((cy - m.dy).abs() < 1e-4, "bounds centre not at stage y: {cy} vs {}", m.dy);
                }
            }
        }
    }

    #[test]
    fn measured_stock_silhouette_fills_hero_width() {
        // Project the starting *model*, never the padded envelope or the
        // shorter screen axis. Include a short FRA box on an ultrawide.
        for aspect in [16. / 9., 21. / 9., 2560. / 1080., 4. / 3., 16. / 10., 5. / 4., 1.] {
            for (weapon, half) in [
                (0xD20C_3144, [0.46, 0.05, 0.15]),
                (0xD20C_3144, [0.32, 0.04, 0.12]),
                (0x298D_4E30, [0.52, 0.07, 0.16]),
                (0x241C_85A2, [0.34, 0.06, 0.14]),
                (0x6370_1876, [0.12, 0.03, 0.07]),
            ] {
                let mut studio = Studio::new([7., -3., 20.], weapon, aspect).unwrap();
                let base = LocalBounds { center: [0.08, 0.01, -0.02], half };
                studio.lock_framing(Some(base), Build::stock(weapon).view.bits);
                let m = studio.metrics;
                let (min, max) = project_bounds_corners(studio, base, UserPose::default());
                let fill = (max[0] - min[0]) * m.aspect / (2. * m.kw);
                assert!((0.65..=0.80).contains(&fill), "{weapon:x} aspect {aspect} fill {fill}");
                assert!((studio.width_fill() - fill).abs() < 0.001);
                assert!(((min[0] + max[0]) * 0.5 * m.aspect - m.dx).abs() < m.kw * 0.30);
            }
        }
    }

    #[test]
    fn opening_draft_reserves_only_the_remaining_barrel_and_muzzle_length() {
        let duke = 0x298D_4E30;
        let base = LocalBounds { center: [0.08, 0.01, -0.02], half: [0.40, 0.06, 0.14] };
        let reach = |parts: &[u32]| {
            let (draft, rejected) = Build::from_parts(duke, parts, None);
            assert_eq!(rejected, 0);
            let envelope = base.attachment_envelope(draft.view);
            envelope.center[0] + envelope.half[0] - base.center[0] - base.half[0]
        };
        // 7, 16.5 (stock) and 18 inch barrels with a 20 cm muzzle allowance.
        assert!((reach(&[0x0D9E_E64F, 0x390B_62C5]) - (11. * 0.0254 + 0.20)).abs() < 1e-5);
        assert!((reach(&[]) - (1.5 * 0.0254 + 0.20)).abs() < 1e-5);
        assert!(reach(&[0xDBB9_0284, 0x8A8D_1D4B, 0xF70A_EB6B]).abs() < 1e-5);
    }

    #[test]
    fn parts_and_finishes_keep_the_same_camera_pivot_and_pose() {
        let weapon = 0x298D_4E30; // Duke 556, including barrel, both grips and muzzle choices
        let entity = [0x11, 0x22];
        let mut rt = Runtime::new();
        let mut initial = Studio::new([7., -3., 20.], weapon, 16. / 9.).unwrap();
        let base = LocalBounds { center: [0.08, 0.01, -0.02], half: [0.52, 0.07, 0.16] };
        initial.lock_framing(Some(base), 0);
        assert_eq!(initial.base, base);
        assert_eq!(initial.framing, Framing::Measured);
        rt.studio = Some(initial);
        let mut draft = target(weapon, 0, 100, 1);
        rt.ctrl.on_task_done(weapon, draft.sig(), entity);
        let count = draft.build.view.choices().len();
        for i in 0..count + finish_meta::COUNT + 1 {
            if i < count {
                draft.build.view.bits = 1 << i;
            } else {
                draft.build.view.bits = 0;
                draft.build.finish = (i - count).checked_sub(1);
            }
            let sig = draft.sig();
            assert_eq!(rt.ctrl.step(draft, 200, REST_DELAY_MS), Action::ApplyParts { entity, sig });
            assert!(framing_ready(&mut rt, entity, 200, draft.build.view.bits));
            let studio = rt.studio.as_mut().unwrap();
            // Even a delayed box from a rebuilt model must be ignored.
            studio.lock_framing(Some(LocalBounds {
                center: [0.21, -0.02, -0.07], half: [0.65, 0.10, 0.21],
            }), draft.build.view.bits);
            assert_eq!(studio.camera_args(), initial.camera_args());
            assert_eq!(studio.distance, initial.distance);
            assert_eq!(studio.bounds, initial.bounds);
            for user in [
                UserPose::default(),
                UserPose { yaw: 2.4, pitch: -0.65, zoom: 1.6, pan_x: 0.1, pan_y: -0.05 },
            ] {
                assert_eq!(studio.pose(user), initial.pose(user));
            }
        }
    }

    #[test]
    fn framing_stays_locked_through_resize_and_resets_on_weapon_switch() {
        let weapon = 0x298D_4E30;
        let mut frame = Studio::new([1., 2., 3.], weapon, 16. / 9.).unwrap();
        let sample = LocalBounds { center: [0.11, 0.01, -0.03], half: [0.46, 0.07, 0.16] };
        for source in [None, Some(sample)] {
            frame.lock_framing(source, 0);
            let locked = frame;
            frame.lock_framing(Some(sample), 0);
            assert_eq!(frame, locked);
            assert_eq!(frame.reuse_for(weapon, 16. / 9.), locked);
            assert!(frame.set_aspect(4. / 3.));
            assert_ne!(frame.distance, locked.distance);
            assert_eq!(frame.bounds, locked.bounds);
            assert_eq!(frame.framing, locked.framing);
            assert!(!frame.set_aspect(4. / 3.));
            let next = frame.reuse_for(0x6370_1876, 16. / 9.);
            assert_eq!(next.framing, Framing::Pending);
            assert_eq!(next.pos, locked.pos);
            assert_ne!(next.bounds, locked.bounds);
            frame = next.reuse_for(weapon, 16. / 9.);
        }
    }

    #[test]
    fn extended_builds_clear_the_stage_throughout_the_orbit() {
        // Include combined muzzle, barrel, optic, light and mag growth.
        // Sweep mirrored grip-relative boxes and the entire reserved volume.
        for (weapon, half, extension, parts) in [
            (0xD20C_3144, [0.46, 0.05, 0.15], 0.22, &[][..]),
            (0x298D_4E30, [0.52, 0.07, 0.16], 0.278, &[]),
            (0x298D_4E30, [0.30, 0.06, 0.15], 0.479, &[0x0D9E_E64F, 0x390B_62C5]),
            (0x241C_85A2, [0.34, 0.06, 0.14], 0.256, &[]),
            (0x6370_1876, [0.12, 0.03, 0.07], 0.10, &[]),
        ] {
            let (draft, rejected) = Build::from_parts(weapon, parts, None);
            assert_eq!(rejected, 0);
            let bits = draft.view.bits;
            for aspect in [16. / 9., 21. / 9., 4. / 3., 16. / 10., 5. / 4., 1.] {
                for side in [-1., 1.] {
                    let mut studio = Studio::new([7., -3., 20.], weapon, aspect).unwrap();
                    let base = LocalBounds { center: [side * 0.08, 0.01, -0.02], half };
                    studio.lock_framing(Some(base), bits);
                    let m = studio.metrics;
                    let (dy, top, bottom) = if weapon == 0x6370_1876 {
                        (0.008, 0.022, 0.03)
                    } else {
                        (0.02, 0.055, 0.08)
                    };
                    let loaded = LocalBounds {
                        center: [base.center[0] + side * extension / 2., 0.01, -0.02 + (top - bottom) / 2.],
                        half: [half[0] + extension / 2., half[1] + dy, half[2] + (top + bottom) / 2.],
                    };
                    for axis in 0..3 {
                        let shift = (loaded.center[axis] - studio.bounds.center[axis]).abs();
                        assert!(shift + loaded.half[axis] <= studio.bounds.half[axis] + 1e-5,
                            "{weapon:x} axis {axis} {loaded:?} {:?}", studio.bounds);
                    }
                    for yaw in 0..72 {
                        for pitch in -4..=4 {
                            let user = UserPose {
                                yaw: (yaw as f32 * 5.).to_radians(),
                                pitch: pitch as f32 * MAX_USER_PITCH / 4.,
                                ..Default::default()
                            };
                            let (min, max) = project_bounds_corners(studio, studio.bounds, user);
                            for [x, y] in [min, max] {
                                assert!((x * aspect - m.dx).abs() <= m.kw * (ORBIT_MARGIN + 0.001),
                                    "x clipped {weapon:x} {aspect} {user:?} {loaded:?}");
                                assert!((y - m.dy).abs() <= m.kh * (ORBIT_MARGIN + 0.001),
                                    "y clipped {weapon:x} {aspect} {user:?} {loaded:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn delete_outcome_labels_never_overstate_success() {
        assert_eq!(DeleteOutcome::Absent.as_str(), "absent");
        assert_eq!(DeleteOutcome::Deleted.as_str(), "deleted_verified");
        assert_eq!(DeleteOutcome::Queued.as_str(), "queued");
        assert_eq!(DeleteOutcome::QueueFull.as_str(), "hidden_queue_full");
    }

    #[test]
    fn studio_waits_for_render_and_fails_closed_on_timeout_or_takeover() {
        let mut cam = StudioCamera { handle: 1, started: 10, ready: false };
        assert_eq!(cam.observe(false, 20), Ok(false));
        assert_eq!(cam.observe(false, 10 + CAMERA_TIMEOUT_MS), Err("camera_timeout"));
        assert_eq!(cam.observe(true, 900), Ok(true));
        assert_eq!(cam.observe(false, 910), Err("camera_lost"));
    }

    #[test]
    fn right_stick_has_radial_deadzone_continuous_yaw_and_r3_reset() {
        let mut cam = ViewCamera::new();
        let left = XInputGamepad {
            thumb_lx: i16::MAX, thumb_ly: i16::MIN,
            buttons: crate::pad::BTN_LEFT_THUMB, ..Default::default()
        };
        assert!(!cam.orbit_pad(left, 16.));
        assert_eq!(cam.pose, UserPose::default());
        let mut pad = XInputGamepad { thumb_rx: 4000, thumb_ry: -4000, ..Default::default() };
        assert!(!cam.orbit_pad(pad, 16.));
        pad.thumb_rx = i16::MAX;
        pad.thumb_ry = 0;
        for _ in 0..100 {
            assert!(cam.orbit_pad(pad, 16.));
        }
        assert!((cam.pose.yaw - 4.16).abs() < 0.001);
        pad.thumb_ry = i16::MIN;
        cam.orbit_pad(pad, 1000.);
        assert!(cam.pose.pitch > 0. && cam.pose.pitch < 0.09);
        let before = cam.pose;
        assert!(!cam.orbit_pad(left, 16.));
        assert_eq!(cam.pose, before);
        pad.buttons = crate::pad::BTN_RIGHT_THUMB;
        assert!(cam.orbit_pad(pad, 16.));
        assert_eq!(cam.pose, UserPose::default());
        assert!(!cam.orbit_pad(pad, 16.));
        assert_eq!(cam.pose, UserPose::default());
    }

    #[test]
    fn desired_components_include_stock_custom_and_finish_then_delta() {
        let duke = 0x298D_4E30u32;
        let stock = desired_components(duke, &[], Some(0));
        assert!(!stock.is_empty());
        let custom = desired_components(duke, &[0x23EA_9F82], None);
        assert!(custom.contains(&0x23EA_9F82));
        // A finish adds finish component hashes on top of stock.
        let gold = desired_components(duke, &[], Some(3));
        assert!(gold.len() > stock.len());
        let (add, remove) = component_delta(&stock, &gold);
        assert!(!add.is_empty());
        assert!(remove.is_empty());
        let (add2, remove2) = component_delta(&gold, &stock);
        assert!(add2.is_empty());
        assert!(!remove2.is_empty());
        assert!(universe_components(duke, View { hash: duke, bits: 0 }.choices()).len() > 50);
    }

    fn target(weapon: u32, bits: u64, since: u64, seq: u64) -> Target {
        Target {
            active: true,
            build: Build { view: View { hash: weapon, bits }, finish: Some(0) },
            pose: UserPose::default(),
            since_ms: since,
            seq,
        }
    }

    #[test]
    fn controller_debounces_creates_and_replaces_without_stacking() {
        let mut c = Controller::new();
        let a = 0x298D_4E30u32;
        let b = 0x241C_85A2u32;
        let ta = target(a, 0, 1000, 1);
        assert_eq!(c.step(ta, 1000 + REST_DELAY_MS / 2, REST_DELAY_MS), Action::None);
        match c.step(ta, 1000 + REST_DELAY_MS, REST_DELAY_MS) {
            Action::StartPrepare { weapon: w, .. } => assert_eq!(w, a),
            other => panic!("expected prepare, got {other:?}"),
        }
        let sig = ta.sig();
        c.on_created(a, sig, 1200);
        assert_eq!(c.step(ta, 1210, REST_DELAY_MS), Action::None);
        c.on_task_done(a, sig, [0x11, 0x22]);
        assert_eq!(c.active_entity(), Some([0x11, 0x22]));
        // Draft change for the same weapon asks for parts, no teardown.
        let changed = target(a, 1 << 3, 1300, 2);
        assert!(matches!(
            c.step(changed, 1310, REST_DELAY_MS),
            Action::ApplyParts { entity: [0x11, 0x22], .. }
        ));
        // Switch keeps the previous live weapon on screen through debounce and
        // create; it is only retired when the new task is ready.
        let tb = target(b, 0, 1400, 3);
        assert_eq!(c.step(tb, 1410, REST_DELAY_MS), Action::None);
        assert_eq!(c.active_entity(), Some([0x11, 0x22]));
        match c.step(tb, 1400 + REST_DELAY_MS, REST_DELAY_MS) {
            Action::StartPrepare { weapon: w, keep, .. } => {
                assert_eq!(w, 0x241C_85A2);
                assert_eq!(keep, Some([0x11, 0x22]));
            }
            other => panic!("expected prepare keeping previous, got {other:?}"),
        }
        assert_eq!(c.active_entity(), Some([0x11, 0x22]));
        c.on_created(b, tb.sig(), 1460);
        assert_eq!(c.active_entity(), Some([0x11, 0x22]));
        c.on_task_done(b, tb.sig(), [0x33, 0x44]);
        assert_eq!(c.active_entity(), Some([0x33, 0x44]));
        assert_eq!(c.held_entity(), None);
        assert_eq!(
            c.step(Target::hidden(), 1500, REST_DELAY_MS),
            Action::TeardownEntity { entity: [0x33, 0x44] }
        );
    }

    #[test]
    fn controller_keeps_previous_through_cancel_and_tears_it_down_on_hide() {
        let mut c = Controller::new();
        let a = 0x298D_4E30u32;
        let b = 0x241C_85A2u32;
        let d = 0x5875_B5DCu32;
        let ta = target(a, 0, 0, 1);
        assert!(matches!(
            c.step(ta, REST_DELAY_MS, REST_DELAY_MS),
            Action::StartPrepare { .. }
        ));
        c.on_created(a, ta.sig(), 100);
        c.on_task_done(a, ta.sig(), [0x11, 0x22]);
        let tb = target(b, 0, 1000, 2);
        assert!(matches!(
            c.step(tb, 1000 + REST_DELAY_MS, REST_DELAY_MS),
            Action::StartPrepare { weapon: 0x241C_85A2, keep: Some([0x11, 0x22]), .. }
        ));
        c.on_created(b, tb.sig(), 1100);
        // Changing target while creating cancels the incoming task but keeps
        // the previous entity displayed through debounce and next prepare.
        let td = target(d, 0, 1200, 3);
        assert_eq!(c.step(td, 1210, REST_DELAY_MS), Action::RetireTask);
        assert_eq!(c.active_entity(), Some([0x11, 0x22]));
        assert_eq!(c.step(td, 1200 + REST_DELAY_MS / 2, REST_DELAY_MS), Action::None);
        assert!(matches!(
            c.step(td, 1200 + REST_DELAY_MS, REST_DELAY_MS),
            Action::StartPrepare { weapon: 0x5875_B5DC, keep: Some([0x11, 0x22]), .. }
        ));
        // Hiding while the incoming create is in flight retires via teardown.
        c.on_created(d, td.sig(), 1300);
        assert_eq!(
            c.step(Target::hidden(), 1310, REST_DELAY_MS),
            Action::TeardownEntity { entity: [0x11, 0x22] }
        );
        assert_eq!(c.active_entity(), None);
    }

    #[test]
    fn stage_visibility_holds_previous_weapon_until_failure_or_ready() {
        let a = 0x298D_4E30u32;
        let b = 0x241C_85A2u32;
        let ba = target(a, 0, 0, 1).build;
        let bb = target(b, 0, 0, 2).build;
        // No live entity yet: stay on 2D art.
        assert!(!stage_visible(0, 0, bb));
        // A is presented; selecting B keeps the live stage (previous A) visible.
        assert!(stage_visible(a, 0, ba));
        assert!(stage_visible(a, 0, bb));
        // B failed: drop to the 2D fallback for B; A itself stays visible if a
        // still-alive entity matches its signature.
        assert!(!stage_visible(a, signature(bb), bb));
        assert!(stage_visible(a, signature(bb), ba));
        // A failed target clears the presented weapon as well.
        assert!(!stage_visible(0, signature(bb), bb));
    }

    #[test]
    fn controller_hide_retires_or_deletes_and_failed_blocks_same_sig() {
        let mut c = Controller::new();
        let a = 0x298D_4E30u32;
        let ta = target(a, 0, 0, 1);
        assert!(matches!(
            c.step(ta, REST_DELAY_MS, REST_DELAY_MS),
            Action::StartPrepare { .. }
        ));
        c.on_created(a, ta.sig(), 200);
        let hidden = Target::hidden();
        assert_eq!(c.step(hidden, 210, REST_DELAY_MS), Action::RetireTask);
        assert_eq!(c.step(hidden, 220, REST_DELAY_MS), Action::None);
        // Failed signature blocks retry until target changes; hide clears it.
        let failed = Target { active: true, ..ta };
        c.on_failed(a, failed.sig());
        assert_eq!(c.step(failed, 5000, REST_DELAY_MS), Action::None);
        assert_eq!(c.step(Target::hidden(), 5010, REST_DELAY_MS), Action::None);
        let changed = target(a, 1 << 2, 5100, 2);
        assert_eq!(c.step(changed, 5100, REST_DELAY_MS), Action::None);
        assert!(matches!(
            c.step(changed, 5100 + REST_DELAY_MS, REST_DELAY_MS),
            Action::StartPrepare { .. }
        ));
    }

    #[test]
    fn pointer_drag_and_wheel_clamp_camera() {
        let mut cam = ViewCamera::new();
        cam.consume_pointer(PointerState { x: 10, y: 10, left: false, right: false, wheel: 0, moved: false });
        cam.dragging_left = true;
        apply_pointer(&mut cam, PointerState { x: 30, y: 20, left: true, right: false, wheel: 0, moved: true });
        assert!(cam.pose.yaw > 0.0);
        assert!(cam.pose.pitch > 0.0);
        cam.dragging_left = false;
        cam.dragging_right = true;
        apply_pointer(&mut cam, PointerState { x: 40, y: 30, left: false, right: true, wheel: 0, moved: true });
        assert!(cam.pose.pan_x > 0. && cam.pose.pan_y < 0.);
        apply_pointer(&mut cam, PointerState { wheel: 120, ..Default::default() });
        assert!((1.12..1.14).contains(&cam.pose.zoom));
        apply_pointer(&mut cam, PointerState { x: 40, y: 30, left: false, right: true, wheel: 12000, moved: false });
        assert_eq!(cam.pose.zoom, 2.3);
        apply_pointer(&mut cam, PointerState { x: 40, y: 30, left: false, right: true, wheel: -12000, moved: false });
        assert_eq!(cam.pose.zoom, 0.65);
    }
}
