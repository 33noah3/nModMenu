//! Self-contained 3D vehicle preview module for GTA VI 1.0.2.1 (via ViceHook.dll).
//!
//! Callers on the UI thread invoke [`show`] when a vehicle row is focused and [`hide`] when focus
//! leaves a vehicle row or when the menu closes. All game/native calls run on the ViceHook script
//! fiber inside [`tick`].
#![allow(dead_code)]

use crate::{log, spawn_placement::{self, NativeVector, Placement}};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use windows::{
    Win32::{
        Foundation::HMODULE,
        System::{LibraryLoader::GetProcAddress, Performance::*},
    },
    core::s,
};

// ---------------------------------------------------------------------------
// Script native hashes (GTA VI build 1.0.2.1, verified in game_scarlett_master.exe)
// ---------------------------------------------------------------------------

// Required natives (preview stays off and logs one line if any is missing).
const NAT_REQUEST_MODEL: u64 = 0x9DB9_03CF_05D7_01C5; // thunk 0x04461060 (u64 model)
const NAT_HAS_MODEL_LOADED: u64 = 0x622A_2E49_ED7C_4747; // thunk 0x044695e0 (u64 model) -> bool
const NAT_SET_MODEL_AS_NO_LONGER_NEEDED: u64 = 0xD742_B065_B526_9106; // thunk 0x04460770 (u64 model)
const NAT_IS_MODEL_VALID: u64 = 0xF848_F103_C6D3_7271; // thunk 0x0445f9b0 (u64 model) -> bool
const NAT_IS_MODEL_A_VEHICLE: u64 = 0xD218_24F5_CAB0_9D98; // thunk 0x04460540 (u64 model) -> bool
const NAT_VI_CREATE_VEHICLE_ASYNC: u64 = 0xE964_9529_58DE_F7B3; // thunk 0x04a80260 (used via ViceHook spawnVehicle)
const NAT_DELETE_VEHICLE: u64 = 0x73B5_8F07_1DF5_6F62; // thunk 0x04a80530 (*mut [u64; 2])
const NAT_DOES_ENTITY_EXIST: u64 = 0xD1F0_E988_2BD4_2914; // thunk 0x03c07510 (ent[2]) -> bool
const NAT_SET_ENTITY_AS_MISSION_ENTITY: u64 = 0xF7D1_A791_23E6_3D77; // thunk 0x03c12f00 (ent[2], b, b)
const NAT_SET_ENTITY_COLLISION: u64 = 0xF6BA_C473_0990_7DF6; // thunk 0x03c134d0 (ent[2], b, b, b)
const NAT_FREEZE_ENTITY_POSITION: u64 = 0x294E_68AB_8261_0485; // thunk 0x03c08a00 (ent[2], b)
const NAT_SET_VEHICLE_DOORS_LOCKED: u64 = 0xF8A2_AA26_6908_7595; // thunk 0x04a92fe0 (ent[2], i32)
const NAT_SET_VEHICLE_ENGINE_ON: u64 = 0x3465_D187_49B3_05EB; // thunk 0x04a93160 (ent[2], b, b, b)

// Optional enhancement natives (probed once; skipped gracefully if absent).
const NAT_DELETE_ENTITY: u64 = 0x42E6_5B68_B32C_7387; // thunk 0x03c06ff0 (*mut [u64; 2])
const NAT_SET_ENTITY_AS_NO_LONGER_NEEDED: u64 = 0xE9D4_698B_B68E_2D07; // thunk 0x03c13010 (*mut [u64; 2])
const NAT_IS_ENTITY_A_MISSION_ENTITY: u64 = 0xB24B_442E_EC7E_6F09; // thunk 0x03c0d820 (ent[2]) -> bool
const NAT_IS_ENTITY_VISIBLE: u64 = 0x805B_FB35_0036_9134; // thunk 0x03c0e7d0 (ent[2]) -> bool
const NAT_SET_ENTITY_VISIBLE: u64 = 0x37B2_7ED0_E86B_4B03; // thunk 0x03c14f80 (ent[2], bool)
const NAT_SET_ENTITY_COMPLETELY_DISABLE_COLLISION: u64 = 0xB7EC_78A5_1FA7_F137; // thunk 0x03c13540 (ent[2], b, b)
const NAT_SET_ENTITY_INVINCIBLE: u64 = 0x3BD9_0347_5A3C_78C9; // thunk 0x03c14370 (ent[2], b)
const NAT_SET_VEHICLE_UNDRIVEABLE: u64 = 0x8EC5_D56B_9177_B454; // thunk 0x04a94da0 (ent[2], b)
const NAT_SET_ENTITY_HEADING: u64 = 0xBA3B_9AE4_30D4_63F9; // thunk 0x03c13b80 (ent[2], f32)
const NAT_SET_ENTITY_COORDS_NO_OFFSET: u64 = 0x53E2_5C7A_DC65_CCAE; // thunk 0x03c136d0 (ent[2], vec[2], b, b, b, f32)
const NAT_SET_VEHICLE_ON_GROUND_PROPERLY: u64 = 0xFE1F_80AD_8D9C_CCDA; // thunk 0x04a94020 (ent[2], b, i32, b) -> bool
const NAT_GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD: u64 = spawn_placement::GROUND; // thunk 0x03e85910 (vec[2], *mut f32, *mut Vec4) -> bool
const NAT_GET_MODEL_DIMENSIONS: u64 = 0x2FAB_5818_2347_222A; // thunk 0x03e867b0 (u64 model, *mut Vec4, *mut Vec4)
const NAT_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77; // () -> ent[2]
const NAT_GET_ENTITY_COORDS: u64 = 0x6C66_0BB2_5792_A0F9; // thunk 0x03c09d00 (ent[2], b) -> packed vec4

/// Time a vehicle row must stay focused before its model is requested (ms).
pub const REST_DELAY_MS: u64 = 250;
/// Maximum time to wait for `HAS_MODEL_LOADED` before aborting and releasing the model (ms).
pub const MODEL_TIMEOUT_MS: u64 = 3_000;
/// Delay before retrying with `DELETE_ENTITY` if a deferred `DELETE_VEHICLE` still exists (ms).
const DELETE_RETRY_MS: u64 = 200;
const DELETE_RETRY_TICKS: u32 = 2;
/// Maximum time to wait for GTA VI's deferred vehicle deletion ring buffer to drain (ms).
const DELETE_TIMEOUT_MS: u64 = 750;
const DELETE_TIMEOUT_TICKS: u32 = 5;

/// Door lock state 2 (`VEHICLELOCK_LOCKED`): prevents the player from entering the preview car.
const DOOR_LOCK_LOCKED: u64 = 2;

/// Five plain vehicle names from GTA VI 1.0.2.1 game data (`vehicles.txt`) whose
/// 64-bit MurmurHash3 model keys also appear in `game_scarlett_master.exe` `.text`
/// (used only by the `vehpreview` test feature).
#[cfg(feature = "vehpreview")]
pub const TEST_VEHICLES: [(&str, &str); 5] = [
    ("Akane", "akane"),
    ("Stanier G2", "stanierg2"),
    ("Blast", "blast"),
    ("Sanchez", "sanchez"),
    ("Ambulance", "ambulance"),
];

type NativeInitFn = unsafe extern "C-unwind" fn(u64);
type NativePush64Fn = unsafe extern "C-unwind" fn(u64);
type NativeCallFn = unsafe extern "C-unwind" fn() -> *mut u64;
type NativeExistsFn = unsafe extern "C-unwind" fn(u64) -> u8;
/// ViceHook.dll `spawnVehicle(u64 modelHash, Vector3 coords, float heading, u64 outEntity[2]) -> int`.
/// Wraps `VI_CREATE_VEHICLE_ASYNC` with non-networked creation flags and polls the async task.
type SpawnVehicleFn = unsafe extern "C-unwind" fn(u64, *const NativeVector, f32, *mut [u64; 2]) -> i32;

/// 16-byte aligned 4-float vector required by SSE/AVX `vmovaps` writes inside
/// `GET_MODEL_DIMENSIONS` (0x020a1740) and `GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD`.
#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct AlignedVec4([f32; 4]);

// ViceHook function pointers (resolved once during `init`).
static NAT_INIT: AtomicUsize = AtomicUsize::new(0);
static NAT_PUSH: AtomicUsize = AtomicUsize::new(0);
static NAT_CALL: AtomicUsize = AtomicUsize::new(0);
static NAT_EXISTS: AtomicUsize = AtomicUsize::new(0);
static VH_SPAWN_VEHICLE: AtomicUsize = AtomicUsize::new(0);

// Capability bitflags probed once during `init`.
static CAP_READY: AtomicBool = AtomicBool::new(false);
static CAP_DELETE_ENTITY: AtomicBool = AtomicBool::new(false);
static CAP_RELEASE_ENTITY: AtomicBool = AtomicBool::new(false);
static CAP_IS_MISSION_ENTITY: AtomicBool = AtomicBool::new(false);
static CAP_IS_VISIBLE: AtomicBool = AtomicBool::new(false);
static CAP_SET_VISIBLE: AtomicBool = AtomicBool::new(false);
static CAP_DISABLE_COLLISION: AtomicBool = AtomicBool::new(false);
static CAP_INVINCIBLE: AtomicBool = AtomicBool::new(false);
static CAP_UNDRIVEABLE: AtomicBool = AtomicBool::new(false);
static CAP_HEADING: AtomicBool = AtomicBool::new(false);
static CAP_COORDS_NO_OFFSET: AtomicBool = AtomicBool::new(false);
static CAP_ON_GROUND: AtomicBool = AtomicBool::new(false);
static CAP_GROUND_Z: AtomicBool = AtomicBool::new(false);
static CAP_MODEL_DIMS: AtomicBool = AtomicBool::new(false);
static CAP_PLAYER_COORDS: AtomicBool = AtomicBool::new(false);
static INIT_DONE: AtomicBool = AtomicBool::new(false);

// Lock-free UI-thread -> script-fiber request mailbox.
static DESIRED_MODEL: AtomicU64 = AtomicU64::new(0);
static DESIRED_AT_MS: AtomicU64 = AtomicU64::new(0);
static DESIRED_SEQ: AtomicU64 = AtomicU64::new(0);
static DETACHING: AtomicBool = AtomicBool::new(false);
// Mirror of whether a preview vehicle currently exists (for detach diagnostics).
static LIVE_VEHICLE_ACTIVE: AtomicBool = AtomicBool::new(false);

// Monotonic millisecond clock using QueryPerformanceCounter.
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
    let origin = match CLOCK_ORIGIN.compare_exchange(0, cur.max(1), Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => cur.max(1),
        Err(prev) => prev,
    };
    cur.saturating_sub(origin).saturating_mul(1_000) / freq
}

// ---------------------------------------------------------------------------
// GTA VI 64-bit model key hashing (MurmurHash3 x64 128-bit, seed 0, low 64 bits)
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[inline]
const fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    k ^= k >> 33;
    k = k.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    k ^= k >> 33;
    k
}

/// Computes GTA VI's 64-bit model key (low 64 bits of MurmurHash3_x64_128, seed 0,
/// ASCII-lowercased). Verified against hardcoded model keys in `game_scarlett_master.exe`
/// (e.g. `"comet"` -> `0xc39f87f8ecbda3fb`, `"gauntlet"` -> `0xefb66e4c27a507ed`).
#[allow(dead_code)]
pub fn model_hash(name: &str) -> u64 {
    const C1: u64 = 0x87C3_7B91_1142_53D5;
    const C2: u64 = 0x4CF5_AD43_2745_937F;

    let bytes = name.as_bytes();
    let len = bytes.len();
    let nblocks = len / 16;
    let mut h1: u64 = 0;
    let mut h2: u64 = 0;

    let mut i = 0usize;
    while i < nblocks {
        let off = i * 16;
        let mut k1 = 0u64;
        let mut k2 = 0u64;
        let mut b = 0usize;
        while b < 8 {
            k1 |= (bytes[off + b].to_ascii_lowercase() as u64) << (b * 8);
            k2 |= (bytes[off + 8 + b].to_ascii_lowercase() as u64) << (b * 8);
            b += 1;
        }

        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
        h1 = h1
            .rotate_left(27)
            .wrapping_add(h2)
            .wrapping_mul(5)
            .wrapping_add(0x52DC_E729);

        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
        h2 = h2
            .rotate_left(31)
            .wrapping_add(h1)
            .wrapping_mul(5)
            .wrapping_add(0x3849_5AB5);
        i += 1;
    }

    let tail = &bytes[nblocks * 16..];
    let mut k1 = 0u64;
    let mut k2 = 0u64;
    let tl = tail.len();
    if tl >= 15 {
        k2 ^= (tail[14].to_ascii_lowercase() as u64) << 48;
    }
    if tl >= 14 {
        k2 ^= (tail[13].to_ascii_lowercase() as u64) << 40;
    }
    if tl >= 13 {
        k2 ^= (tail[12].to_ascii_lowercase() as u64) << 32;
    }
    if tl >= 12 {
        k2 ^= (tail[11].to_ascii_lowercase() as u64) << 24;
    }
    if tl >= 11 {
        k2 ^= (tail[10].to_ascii_lowercase() as u64) << 16;
    }
    if tl >= 10 {
        k2 ^= (tail[9].to_ascii_lowercase() as u64) << 8;
    }
    if tl >= 9 {
        k2 ^= tail[8].to_ascii_lowercase() as u64;
        k2 = k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 ^= k2;
    }
    if tl >= 8 {
        k1 ^= (tail[7].to_ascii_lowercase() as u64) << 56;
    }
    if tl >= 7 {
        k1 ^= (tail[6].to_ascii_lowercase() as u64) << 48;
    }
    if tl >= 6 {
        k1 ^= (tail[5].to_ascii_lowercase() as u64) << 40;
    }
    if tl >= 5 {
        k1 ^= (tail[4].to_ascii_lowercase() as u64) << 32;
    }
    if tl >= 4 {
        k1 ^= (tail[3].to_ascii_lowercase() as u64) << 24;
    }
    if tl >= 3 {
        k1 ^= (tail[2].to_ascii_lowercase() as u64) << 16;
    }
    if tl >= 2 {
        k1 ^= (tail[1].to_ascii_lowercase() as u64) << 8;
    }
    if tl >= 1 {
        k1 ^= tail[0].to_ascii_lowercase() as u64;
        k1 = k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 ^= k1;
    }

    h1 ^= len as u64;
    h2 ^= len as u64;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix64(h1);
    h2 = fmix64(h2);
    h1.wrapping_add(h2)
}

// ---------------------------------------------------------------------------
// Public UI-thread & lifecycle API
// ---------------------------------------------------------------------------

/// Single-writer seqlock publish from the UI thread: odd sequence means a write is in
/// progress, even means `DESIRED_MODEL`/`DESIRED_AT_MS` form a consistent target.
fn write_target(model: u64, since_ms: u64) {
    DESIRED_SEQ.fetch_add(1, Ordering::AcqRel);
    DESIRED_MODEL.store(model, Ordering::Relaxed);
    DESIRED_AT_MS.store(since_ms, Ordering::Relaxed);
    DESIRED_SEQ.fetch_add(1, Ordering::Release);
}

/// Requests a 3D preview of `model_hash` (64-bit GTA VI model key, see [`model_hash`]).
/// Safe to call from the UI thread. Calling again with the same hash is a no-op so the
/// 250 ms rest timer is not reset unnecessarily.
#[allow(dead_code)]
pub fn show(model: u64) {
    if model == 0 {
        hide();
        return;
    }
    if DESIRED_MODEL.load(Ordering::Acquire) == model {
        return;
    }
    write_target(model, now_ms());
}

/// Requests immediate deletion of any active preview vehicle and release of its model.
/// Safe to call from the UI thread when leaving a vehicle row or closing the menu.
pub fn hide() {
    if DESIRED_MODEL.load(Ordering::Acquire) != 0 {
        write_target(0, now_ms());
    }
}

/// Called from `DllMain(DLL_PROCESS_DETACH)`.
/// Marks preview hidden and signals detach without touching game code under the Windows loader lock.
pub fn on_detach() {
    DETACHING.store(true, Ordering::Release);
    if LIVE_VEHICLE_ACTIVE.load(Ordering::Acquire) {
        // shortcut: DllMain cannot safely run game natives under loader lock; if the menu was
        // still open on detach, log that cleanup was interrupted so it is never silent.
        // Upgrade when ViceHook adds a pre-unload plugin callback.
        log("vehicle_preview: detach while a preview vehicle was still active (hidden flagged)");
    }
}

/// Returns `true` when ViceHook exports and all required natives were found during [`init`].
#[allow(dead_code)]
pub fn is_available() -> bool {
    CAP_READY.load(Ordering::Acquire)
}

/// Resolves ViceHook exports and probes all preview natives once.
/// Called from `sound::init` when ViceHook attaches.
pub unsafe fn init(vh: HMODULE) {
    if INIT_DONE.swap(true, Ordering::AcqRel) {
        return;
    }

    let init_fn = GetProcAddress(vh, s!("nativeInit")).map(|f| f as usize).unwrap_or(0);
    let push_fn = GetProcAddress(vh, s!("nativePush64")).map(|f| f as usize).unwrap_or(0);
    let call_fn = GetProcAddress(vh, s!("nativeCall")).map(|f| f as usize).unwrap_or(0);
    let exists_fn = GetProcAddress(vh, s!("nativeExists")).map(|f| f as usize).unwrap_or(0);
    let spawn_fn = GetProcAddress(vh, s!("spawnVehicle")).map(|f| f as usize).unwrap_or(0);

    if init_fn == 0 || push_fn == 0 || call_fn == 0 || exists_fn == 0 || spawn_fn == 0 {
        log("vehicle_preview: disabled (ViceHook missing required export: nativeInit/nativePush64/nativeCall/nativeExists/spawnVehicle)");
        return;
    }

    NAT_INIT.store(init_fn, Ordering::Release);
    NAT_PUSH.store(push_fn, Ordering::Release);
    NAT_CALL.store(call_fn, Ordering::Release);
    NAT_EXISTS.store(exists_fn, Ordering::Release);
    VH_SPAWN_VEHICLE.store(spawn_fn, Ordering::Release);

    let required: [(&str, u64); 13] = [
        ("REQUEST_MODEL", NAT_REQUEST_MODEL),
        ("HAS_MODEL_LOADED", NAT_HAS_MODEL_LOADED),
        ("SET_MODEL_AS_NO_LONGER_NEEDED", NAT_SET_MODEL_AS_NO_LONGER_NEEDED),
        ("IS_MODEL_VALID", NAT_IS_MODEL_VALID),
        ("IS_MODEL_A_VEHICLE", NAT_IS_MODEL_A_VEHICLE),
        ("VI_CREATE_VEHICLE_ASYNC", NAT_VI_CREATE_VEHICLE_ASYNC),
        ("DELETE_VEHICLE", NAT_DELETE_VEHICLE),
        ("DOES_ENTITY_EXIST", NAT_DOES_ENTITY_EXIST),
        ("SET_ENTITY_AS_MISSION_ENTITY", NAT_SET_ENTITY_AS_MISSION_ENTITY),
        ("SET_ENTITY_COLLISION", NAT_SET_ENTITY_COLLISION),
        ("FREEZE_ENTITY_POSITION", NAT_FREEZE_ENTITY_POSITION),
        ("SET_VEHICLE_DOORS_LOCKED", NAT_SET_VEHICLE_DOORS_LOCKED),
        ("SET_VEHICLE_ENGINE_ON", NAT_SET_VEHICLE_ENGINE_ON),
    ];

    for (name, hash) in required {
        if !native_exists(hash) {
            log(format!(
                "vehicle_preview: disabled (missing required native {name} 0x{hash:016x})"
            ));
            return;
        }
    }

    CAP_DELETE_ENTITY.store(native_exists(NAT_DELETE_ENTITY), Ordering::Release);
    CAP_RELEASE_ENTITY.store(native_exists(NAT_SET_ENTITY_AS_NO_LONGER_NEEDED), Ordering::Release);
    CAP_IS_MISSION_ENTITY.store(
        native_exists(NAT_IS_ENTITY_A_MISSION_ENTITY),
        Ordering::Release,
    );
    CAP_IS_VISIBLE.store(native_exists(NAT_IS_ENTITY_VISIBLE), Ordering::Release);
    CAP_SET_VISIBLE.store(native_exists(NAT_SET_ENTITY_VISIBLE), Ordering::Release);
    CAP_DISABLE_COLLISION.store(
        native_exists(NAT_SET_ENTITY_COMPLETELY_DISABLE_COLLISION),
        Ordering::Release,
    );
    CAP_INVINCIBLE.store(native_exists(NAT_SET_ENTITY_INVINCIBLE), Ordering::Release);
    CAP_UNDRIVEABLE.store(native_exists(NAT_SET_VEHICLE_UNDRIVEABLE), Ordering::Release);
    CAP_HEADING.store(native_exists(NAT_SET_ENTITY_HEADING), Ordering::Release);
    CAP_COORDS_NO_OFFSET.store(native_exists(NAT_SET_ENTITY_COORDS_NO_OFFSET), Ordering::Release);
    CAP_ON_GROUND.store(native_exists(NAT_SET_VEHICLE_ON_GROUND_PROPERLY), Ordering::Release);
    CAP_GROUND_Z.store(
        native_exists(NAT_GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD),
        Ordering::Release,
    );
    CAP_MODEL_DIMS.store(native_exists(NAT_GET_MODEL_DIMENSIONS), Ordering::Release);
    CAP_PLAYER_COORDS.store(
        native_exists(NAT_PLAYER_PED_ID) && native_exists(NAT_GET_ENTITY_COORDS),
        Ordering::Release,
    );
    drive::init(vh);
    CAP_READY.store(true, Ordering::Release);

    log(format!(
        "vehicle_preview: ready (ground_z={} dims={} on_ground={} undriveable={})",
        CAP_GROUND_Z.load(Ordering::Acquire),
        CAP_MODEL_DIMS.load(Ordering::Acquire),
        CAP_ON_GROUND.load(Ordering::Acquire),
        CAP_UNDRIVEABLE.load(Ordering::Acquire),
    ));
}

// ---------------------------------------------------------------------------
// Pure state machine (tested offline — zero game calls)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    /// Model was requested at `started_ms`, polling `HAS_MODEL_LOADED`.
    Loading { model: u64, started_ms: u64 },
    /// One preview vehicle is currently alive in the world.
    Showing { model: u64, entity: [u64; 2] },
    /// Load/spawn failed or timed out for `(model, seq)`; don't retry until selection changes.
    Failed { model: u64, seq: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    model: u64,
    since_ms: u64,
    seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepAction {
    None,
    DeleteAndRelease { entity: [u64; 2], model: u64 },
    ReleaseModel(u64),
    RequestModel(u64),
    PollAndSpawn { model: u64, seq: u64 },
}

#[derive(Clone, Copy, Debug)]
struct Controller {
    phase: Phase,
    rest_delay_ms: u64,
    timeout_ms: u64,
}

impl Controller {
    const fn new(rest_delay_ms: u64, timeout_ms: u64) -> Self {
        Self {
            phase: Phase::Idle,
            rest_delay_ms,
            timeout_ms,
        }
    }

    fn active_entity(&self) -> Option<[u64; 2]> {
        match self.phase {
            Phase::Showing { entity, .. } => Some(entity),
            _ => None,
        }
    }

    /// Decides the single next action for this tick without performing side effects.
    /// Guarantee: at most one model is loaded and at most one vehicle exists at any time.
    fn step(&mut self, target: Target, now_ms: u64) -> StepAction {
        // 1. Hide requested: tear down immediately with zero rest delay.
        if target.model == 0 {
            return match self.phase {
                Phase::Idle => StepAction::None,
                Phase::Failed { .. } => {
                    self.phase = Phase::Idle;
                    StepAction::None
                }
                Phase::Loading { model, .. } => {
                    self.phase = Phase::Idle;
                    StepAction::ReleaseModel(model)
                }
                Phase::Showing { model, entity } => {
                    self.phase = Phase::Idle;
                    StepAction::DeleteAndRelease { entity, model }
                }
            };
        }

        // 2. Active state handling.
        match self.phase {
            Phase::Showing { model, entity } => {
                if model == target.model {
                    return StepAction::None;
                }
                // Wait for the new row to rest before replacing the currently visible vehicle.
                if now_ms.saturating_sub(target.since_ms) < self.rest_delay_ms {
                    return StepAction::None;
                }
                // Delete old vehicle first; next tick will request the new model.
                self.phase = Phase::Idle;
                StepAction::DeleteAndRelease { entity, model }
            }
            Phase::Loading { model, started_ms } => {
                if model != target.model {
                    // User scrolled away mid-load: release the stale request immediately.
                    self.phase = Phase::Idle;
                    return StepAction::ReleaseModel(model);
                }
                if now_ms.saturating_sub(started_ms) >= self.timeout_ms {
                    self.phase = Phase::Failed {
                        model,
                        seq: target.seq,
                    };
                    return StepAction::ReleaseModel(model);
                }
                StepAction::PollAndSpawn {
                    model,
                    seq: target.seq,
                }
            }
            Phase::Failed { model, seq } => {
                if model == target.model && seq == target.seq {
                    return StepAction::None;
                }
                self.phase = Phase::Idle;
                self.step(target, now_ms)
            }
            Phase::Idle => {
                if now_ms.saturating_sub(target.since_ms) < self.rest_delay_ms {
                    return StepAction::None;
                }
                self.phase = Phase::Loading {
                    model: target.model,
                    started_ms: now_ms,
                };
                StepAction::RequestModel(target.model)
            }
        }
    }

    fn on_request_rejected(&mut self, model: u64, seq: u64) {
        self.phase = Phase::Failed { model, seq };
    }

    /// Records the result of `spawnVehicle`. Returns `Some(entity)` if the target changed while
    /// `spawnVehicle` was in-flight so the caller deletes the stale vehicle immediately.
    fn on_spawn_finished(
        &mut self,
        spawned_model: u64,
        spawned_seq: u64,
        entity: Option<[u64; 2]>,
        latest_target: Target,
    ) -> Option<[u64; 2]> {
        match entity {
            Some(ent) if latest_target.model == spawned_model && latest_target.seq == spawned_seq => {
                self.phase = Phase::Showing {
                    model: spawned_model,
                    entity: ent,
                };
                None
            }
            Some(ent) => {
                // Target changed or hide() was called while spawnVehicle was waiting.
                self.phase = Phase::Idle;
                Some(ent)
            }
            None => {
                self.phase = Phase::Failed {
                    model: spawned_model,
                    seq: spawned_seq,
                };
                None
            }
        }
    }
}

// Single-threaded state owned exclusively by the ViceHook script fiber.
// No Drop types, no panics, no allocations live across game calls.
static mut FIBER_CTRL: Controller = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
static mut FIBER_PENDING_DELETE: Option<PendingDelete> = None;

/// Tracks a vehicle whose `DELETE_VEHICLE` call was queued into GTA VI's deferred
/// deletion ring buffer (`0x009ea7e0`), so `DOES_ENTITY_EXIST` is verified on
/// subsequent ticks instead of falsely flagging same-tick existence as failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingDelete {
    entity: [u64; 2],
    requested_ms: u64,
    ticks: u32,
    retried_entity: bool,
    mission_before: Option<bool>,
    mission_after: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeletePoll {
    Idle,
    Cleared,
    Waiting,
    RetryDeleteEntity([u64; 2]),
    TimedOut(PendingDelete),
}

fn step_pending_delete(
    slot: &mut Option<PendingDelete>,
    exists: bool,
    now: u64,
) -> DeletePoll {
    let Some(mut pending) = *slot else {
        return DeletePoll::Idle;
    };
    if !exists {
        *slot = None;
        return DeletePoll::Cleared;
    }
    pending.ticks = pending.ticks.saturating_add(1);
    let elapsed = now.saturating_sub(pending.requested_ms);
    if !pending.retried_entity && pending.ticks >= DELETE_RETRY_TICKS && elapsed >= DELETE_RETRY_MS
    {
        pending.retried_entity = true;
        *slot = Some(pending);
        return DeletePoll::RetryDeleteEntity(pending.entity);
    }
    if pending.ticks >= DELETE_TIMEOUT_TICKS && elapsed >= DELETE_TIMEOUT_MS {
        *slot = None;
        return DeletePoll::TimedOut(pending);
    }
    *slot = Some(pending);
    DeletePoll::Waiting
}

// ---------------------------------------------------------------------------
// ViceHook script fiber helpers (no Drop values across game calls)
// ---------------------------------------------------------------------------

unsafe fn native_exists(hash: u64) -> bool {
    let f = NAT_EXISTS.load(Ordering::Acquire);
    if f == 0 {
        return true;
    }
    let exists: NativeExistsFn = core::mem::transmute(f);
    exists(hash) != 0
}

unsafe fn call_native(hash: u64, args: &[u64]) -> Option<[u64; 2]> {
    let init_addr = NAT_INIT.load(Ordering::Acquire);
    let push_addr = NAT_PUSH.load(Ordering::Acquire);
    let call_addr = NAT_CALL.load(Ordering::Acquire);
    if init_addr == 0 || push_addr == 0 || call_addr == 0 {
        return None;
    }
    let init_fn: NativeInitFn = core::mem::transmute(init_addr);
    let push_fn: NativePush64Fn = core::mem::transmute(push_addr);
    let call_fn: NativeCallFn = core::mem::transmute(call_addr);

    init_fn(hash);
    for &a in args {
        push_fn(a);
    }
    let ret = call_fn();
    if ret.is_null() {
        return None;
    }
    Some([*ret, *ret.add(1)])
}

#[inline]
fn pack_vec3(v: [f32; 3]) -> [u64; 2] {
    let lo = (v[0].to_bits() as u64) | ((v[1].to_bits() as u64) << 32);
    let hi = v[2].to_bits() as u64;
    [lo, hi]
}

#[inline]
fn unpack_vec3(raw: [u64; 2]) -> [f32; 3] {
    let x = f32::from_bits(raw[0] as u32);
    let y = f32::from_bits((raw[0] >> 32) as u32);
    let z = f32::from_bits(raw[1] as u32);
    [x, y, z]
}

fn read_target() -> Target {
    // Seqlock read: retry while a UI-thread publish is in progress or overlapped this read.
    loop {
        let seq = DESIRED_SEQ.load(Ordering::Acquire);
        if seq & 1 != 0 {
            core::hint::spin_loop();
            continue;
        }
        let model = DESIRED_MODEL.load(Ordering::Relaxed);
        let since_ms = DESIRED_AT_MS.load(Ordering::Relaxed);
        if DESIRED_SEQ.load(Ordering::Acquire) == seq {
            return Target {
                model,
                since_ms,
                seq,
            };
        }
        core::hint::spin_loop();
    }
}

unsafe fn entity_exists(ent: [u64; 2]) -> bool {
    if ent[0] == 0 && ent[1] == 0 {
        return false;
    }
    call_native(NAT_DOES_ENTITY_EXIST, &[ent[0], ent[1]]).is_some_and(|r| r[0] != 0)
}

unsafe fn is_mission_entity(ent: [u64; 2]) -> Option<bool> {
    if !CAP_IS_MISSION_ENTITY.load(Ordering::Acquire) {
        return None;
    }
    call_native(NAT_IS_ENTITY_A_MISSION_ENTITY, &[ent[0], ent[1]]).map(|r| r[0] != 0)
}

/// Queues deletion of a preview vehicle on the script fiber.
///
/// GTA VI's `DELETE_VEHICLE` (`0x009ea7e0`) marks bit 0 of `[vehData+0x6a4]` and pushes the
/// vehicle into a deferred deletion ring buffer, so `DOES_ENTITY_EXIST` remains `true` for the
/// rest of the current frame. Callers therefore track completion via [`PendingDelete`] on
/// subsequent ticks instead of treating same-tick existence as failure.
unsafe fn request_delete_preview_vehicle(mut ent: [u64; 2]) -> Option<PendingDelete> {
    if ent[0] == 0 && ent[1] == 0 {
        return None;
    }
    if !entity_exists(ent) {
        return None;
    }
    let orig = ent;
    let mission_before = is_mission_entity(orig);
    let _ = call_native(NAT_SET_ENTITY_AS_MISSION_ENTITY, &[orig[0], orig[1], 1, 1]);
    let mission_after = is_mission_entity(orig);
    let _ = call_native(NAT_DELETE_VEHICLE, &[(&mut ent as *mut [u64; 2]) as u64]);

    if !entity_exists(orig) {
        return None;
    }
    Some(PendingDelete {
        entity: orig,
        requested_ms: now_ms(),
        ticks: 0,
        retried_entity: false,
        mission_before,
        mission_after,
    })
}

/// Advances deferred deletion verification once per script fiber tick.
/// Returns `true` while a previously deleted vehicle is still draining from the pool.
unsafe fn poll_pending_delete(slot: &mut Option<PendingDelete>) -> bool {
    let Some(cur) = *slot else {
        return false;
    };
    let exists = entity_exists(cur.entity);
    match step_pending_delete(slot, exists, now_ms()) {
        DeletePoll::Idle | DeletePoll::Cleared => false,
        DeletePoll::Waiting => true,
        DeletePoll::RetryDeleteEntity(orig) => {
            // Re-assert mission ownership in case ViceHook's elected thread changed, then retry.
            let _ = call_native(NAT_SET_ENTITY_AS_MISSION_ENTITY, &[orig[0], orig[1], 1, 1]);
            if CAP_DELETE_ENTITY.load(Ordering::Acquire) {
                let mut ent2 = orig;
                let _ = call_native(NAT_DELETE_ENTITY, &[(&mut ent2 as *mut [u64; 2]) as u64]);
            } else {
                let mut ent2 = orig;
                let _ = call_native(NAT_DELETE_VEHICLE, &[(&mut ent2 as *mut [u64; 2]) as u64]);
            }
            if !entity_exists(orig) {
                *slot = None;
                return false;
            }
            true
        }
        DeletePoll::TimedOut(failed) => {
            let mission_now = is_mission_entity(failed.entity);
            let mut released = false;
            if CAP_RELEASE_ENTITY.load(Ordering::Acquire) {
                let mut ent3 = failed.entity;
                let _ = call_native(
                    NAT_SET_ENTITY_AS_NO_LONGER_NEEDED,
                    &[(&mut ent3 as *mut [u64; 2]) as u64],
                );
                released = true;
            }
            let elapsed = now_ms().saturating_sub(failed.requested_ms);
            log(format!(
                "vehicle_preview: delete failed handle=0x{:x}:0x{:x} reason=still_exists_after_{}ms_{}ticks mission_before={:?} mission_after={:?} mission_now={:?} delete_entity_retried={} released={}",
                failed.entity[0],
                failed.entity[1],
                elapsed,
                failed.ticks,
                failed.mission_before,
                failed.mission_after,
                mission_now,
                failed.retried_entity,
                released,
            ));
            false
        }
    }
}

unsafe fn delete_preview_vehicle_queued(ent: [u64; 2], slot: &mut Option<PendingDelete>) {
    if let Some(prev) = *slot {
        if prev.entity != ent && entity_exists(prev.entity) && CAP_RELEASE_ENTITY.load(Ordering::Acquire) {
            let mut old = prev.entity;
            let _ = call_native(
                NAT_SET_ENTITY_AS_NO_LONGER_NEEDED,
                &[(&mut old as *mut [u64; 2]) as u64],
            );
        }
        *slot = None;
    }
    *slot = request_delete_preview_vehicle(ent);
}

unsafe fn release_model(model: u64) {
    if model != 0 {
        let _ = call_native(NAT_SET_MODEL_AS_NO_LONGER_NEEDED, &[model]);
    }
}

unsafe fn model_dimensions(model: u64) -> Option<([f32; 3], [f32; 3])> {
    if CAP_MODEL_DIMS.load(Ordering::Acquire) {
        let mut min_v = AlignedVec4::default();
        let mut max_v = AlignedVec4::default();
        let _ = call_native(
            NAT_GET_MODEL_DIMENSIONS,
            &[
                model,
                (&mut min_v as *mut AlignedVec4) as u64,
                (&mut max_v as *mut AlignedVec4) as u64,
            ],
        );
        if min_v.0[0..3].iter().all(|v| v.is_finite())
            && max_v.0[0..3].iter().all(|v| v.is_finite())
            && (max_v.0[1] - min_v.0[1]).abs() > 0.1
        {
            Some((
                [min_v.0[0], min_v.0[1], min_v.0[2]],
                [max_v.0[0], max_v.0[1], max_v.0[2]],
            ))
        } else {
            None
        }
    } else {
        None
    }
}

unsafe fn entity_position(ent: [u64; 2]) -> Option<[f32; 3]> {
    Some(unpack_vec3(call_native(NAT_GET_ENTITY_COORDS, &[ent[0], ent[1], 0])?))
}

// Both preview and committed vehicles use the character's transform, including
// when the driver seat is requested. Camera orbit must not affect placement.
unsafe fn vehicle_placement(model: u64) -> Option<([u64; 2], Placement)> {
    if !CAP_PLAYER_COORDS.load(Ordering::Acquire) {
        return None;
    }
    let ped = call_native(NAT_PLAYER_PED_ID, &[]).filter(|e| entity_exists(*e))?;
    let (distance, lift) = spawn_placement::vehicle_offsets(model_dimensions(model));
    let place = spawn_placement::query(ped, entity_position(ped)?, distance, 0., lift, |hash, args| {
        if native_exists(hash) { call_native(hash, args) } else { None }
    })?;
    Some((ped, place))
}

unsafe fn ground_vehicle(ent: [u64; 2]) -> Option<bool> {
    if !CAP_ON_GROUND.load(Ordering::Acquire) {
        return None;
    }
    call_native(NAT_SET_VEHICLE_ON_GROUND_PROPERLY, &[ent[0], ent[1], 0, 0, 0])
        .map(|r| r[0] as u32 != 0)
}

unsafe fn configure_preview_vehicle(ent: [u64; 2], placement: Placement) -> Option<bool> {
    let _ = call_native(NAT_SET_ENTITY_AS_MISSION_ENTITY, &[ent[0], ent[1], 1, 1]);
    if CAP_INVINCIBLE.load(Ordering::Acquire) {
        let _ = call_native(NAT_SET_ENTITY_INVINCIBLE, &[ent[0], ent[1], 1]);
    }
    let _ = call_native(NAT_SET_VEHICLE_DOORS_LOCKED, &[ent[0], ent[1], DOOR_LOCK_LOCKED]);
    if CAP_UNDRIVEABLE.load(Ordering::Acquire) {
        let _ = call_native(NAT_SET_VEHICLE_UNDRIVEABLE, &[ent[0], ent[1], 1]);
    }
    // Engine off immediately, disable auto-start.
    let _ = call_native(NAT_SET_VEHICLE_ENGINE_ON, &[ent[0], ent[1], 0, 1, 1]);
    if CAP_HEADING.load(Ordering::Acquire) {
        let _ = call_native(
            NAT_SET_ENTITY_HEADING,
            &[ent[0], ent[1], placement.heading.to_bits() as u64],
        );
    }
    if CAP_COORDS_NO_OFFSET.load(Ordering::Acquire) {
        let p = pack_vec3(placement.pos);
        let _ = call_native(
            NAT_SET_ENTITY_COORDS_NO_OFFSET,
            &[ent[0], ent[1], p[0], p[1], 0, 0, 0, 0.0f32.to_bits() as u64],
        );
    }
    // Snap wheels onto terrain before disabling collision and freezing.
    let snap = ground_vehicle(ent);
    // Re-apply heading after ground snap in case ground placement nudged yaw.
    if CAP_HEADING.load(Ordering::Acquire) {
        let _ = call_native(
            NAT_SET_ENTITY_HEADING,
            &[ent[0], ent[1], placement.heading.to_bits() as u64],
        );
    }
    // No collision and frozen in place.
    let _ = call_native(NAT_SET_ENTITY_COLLISION, &[ent[0], ent[1], 0, 0, 0]);
    if CAP_DISABLE_COLLISION.load(Ordering::Acquire) {
        let _ = call_native(
            NAT_SET_ENTITY_COMPLETELY_DISABLE_COLLISION,
            &[ent[0], ent[1], 1, 1],
        );
    }
    let _ = call_native(NAT_FREEZE_ENTITY_POSITION, &[ent[0], ent[1], 1]);
    snap
}

#[path = "tabs/vehicles/drive.rs"]
mod drive;
pub use drive::{seat_available, spawn, spawn_saved, watchdog};

/// Runs once per ViceHook script fiber tick (called from `sound::fiber_main`).
pub unsafe fn tick() {
    if !CAP_READY.load(Ordering::Acquire) {
        return;
    }

    let ctrl = &mut *core::ptr::addr_of_mut!(FIBER_CTRL);
    let pending_del = &mut *core::ptr::addr_of_mut!(FIBER_PENDING_DELETE);

    // Always advance deferred deletion checks first so vehicles drain cleanly.
    let delete_draining = poll_pending_delete(pending_del);

    if !DETACHING.load(Ordering::Acquire) && drive::poll(ctrl, pending_del) {
        LIVE_VEHICLE_ACTIVE.store(
            ctrl.active_entity().is_some() || pending_del.is_some(),
            Ordering::Release,
        );
        return;
    }
    if delete_draining && !DETACHING.load(Ordering::Acquire) {
        LIVE_VEHICLE_ACTIVE.store(true, Ordering::Release);
        return;
    }
    let target = if DETACHING.load(Ordering::Acquire) {
        Target {
            model: 0,
            since_ms: 0,
            seq: 0,
        }
    } else {
        read_target()
    };

    let action = ctrl.step(target, now_ms());
    match action {
        StepAction::None => {}
        StepAction::DeleteAndRelease { entity, model } => {
            delete_preview_vehicle_queued(entity, pending_del);
            release_model(model);
        }
        StepAction::ReleaseModel(model) => {
            release_model(model);
        }
        StepAction::RequestModel(model) => {
            let valid = call_native(NAT_IS_MODEL_VALID, &[model]).is_some_and(|r| r[0] != 0);
            let is_veh = valid
                && call_native(NAT_IS_MODEL_A_VEHICLE, &[model]).is_some_and(|r| r[0] != 0);
            if !is_veh {
                ctrl.on_request_rejected(model, target.seq);
                log(format!(
                    "vehicle_preview: model 0x{model:016x} is not a valid vehicle (valid={valid})"
                ));
            } else {
                let _ = call_native(NAT_REQUEST_MODEL, &[model]);
            }
        }
        StepAction::PollAndSpawn { model, seq } => {
            let loaded =
                call_native(NAT_HAS_MODEL_LOADED, &[model]).is_some_and(|r| r[0] != 0);
            if !loaded {
                return;
            }
            let Some((_, placement)) = vehicle_placement(model) else {
                log(format!("vehicle place kind=preview model={model:#x} result=invalid_transform"));
                release_model(model);
                ctrl.on_request_rejected(model, seq);
                return;
            };
            let spawn_addr = VH_SPAWN_VEHICLE.load(Ordering::Acquire);
            if spawn_addr == 0 {
                release_model(model);
                ctrl.on_request_rejected(model, seq);
                return;
            }
            let spawn_fn: SpawnVehicleFn = core::mem::transmute(spawn_addr);
            let mut ent = [0u64; 2];
            let ok = spawn_fn(model, &placement.pos.into(), placement.heading, &mut ent) != 0
                && (ent[0] != 0 || ent[1] != 0);

            // Re-read desired target after spawnVehicle (it yields via scriptWait while polling).
            let latest = if DETACHING.load(Ordering::Acquire) {
                Target {
                    model: 0,
                    since_ms: 0,
                    seq: 0,
                }
            } else {
                read_target()
            };

            let spawned = ok.then_some(ent);
            if let Some(stale) = ctrl.on_spawn_finished(model, seq, spawned, latest) {
                log(format!(
                    "vehicle place kind=preview {} model={model:#x} result=stale",
                    placement.report(entity_position(stale))
                ));
                delete_preview_vehicle_queued(stale, pending_del);
                release_model(model);
            } else if ok {
                let snap = configure_preview_vehicle(ent, placement);
                crate::vehicle_tools::garage::queue_tracker_removal(ent, model, "preview");
                log(format!(
                    "vehicle place kind=preview {} model={model:#x} snap={snap:?} result=ok",
                    placement.report(entity_position(ent))
                ));
            } else {
                release_model(model);
                log(format!(
                    "vehicle place kind=preview {} model={model:#x} result=failed", placement.report(None)
                ));
            }
        }
    }

    LIVE_VEHICLE_ACTIVE.store(
        ctrl.active_entity().is_some() || pending_del.is_some(),
        Ordering::Release,
    );
}

// ---------------------------------------------------------------------------
// Unit tests (pure logic, zero game calls)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn murmur3_matches_game_binary_hashes() {
        // Every expected hash below is verified verbatim in game_scarlett_master.exe .text.
        // The five test-page vehicles are also in GTA VI's vehicles.txt model list.
        assert_eq!(model_hash("akane"), 0x81C1_7FD1_616D_25F4);
        assert_eq!(model_hash("stanierg2"), 0xBF0A_70C5_2349_C98F);
        assert_eq!(model_hash("StanierG2"), 0xBF0A_70C5_2349_C98F);
        assert_eq!(model_hash("blast"), 0xFDA9_BEA1_D416_F987);
        assert_eq!(model_hash("sanchez"), 0x10D3_23D5_55AC_74DB);
        assert_eq!(model_hash("ambulance"), 0x3B06_70BE_A710_2573);
        assert_eq!(model_hash("comet"), 0xC39F_87F8_ECBD_A3FB);
        assert_eq!(model_hash("gauntlet"), 0xEFB6_6E4C_27A5_07ED);
        assert_eq!(model_hash("buzzard"), 0x964E_35F7_7D2E_6F77);
        assert_eq!(model_hash("rhino"), 0x833F_7939_ECB6_A4E3);
    }

    #[test]
    fn rest_delay_waits_250ms_before_request() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("comet");
        let t = Target {
            model: a,
            since_ms: 1000,
            seq: 1,
        };
        assert_eq!(c.step(t, 1000), StepAction::None);
        assert_eq!(c.step(t, 1249), StepAction::None);
        assert_eq!(c.step(t, 1250), StepAction::RequestModel(a));
        assert_eq!(
            c.step(t, 1260),
            StepAction::PollAndSpawn { model: a, seq: 1 }
        );
    }

    #[test]
    fn fast_scrolling_never_stacks_requests_or_cars() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("comet");
        let b = model_hash("gauntlet");
        let d = model_hash("sanchez");

        // Rapidly scroll A -> B -> D every 80 ms: neither A nor B should ever be requested.
        assert_eq!(
            c.step(Target { model: a, since_ms: 0, seq: 1 }, 50),
            StepAction::None
        );
        assert_eq!(
            c.step(Target { model: b, since_ms: 80, seq: 2 }, 150),
            StepAction::None
        );
        assert_eq!(
            c.step(Target { model: d, since_ms: 160, seq: 3 }, 350),
            StepAction::None
        );
        assert_eq!(
            c.step(Target { model: d, since_ms: 160, seq: 3 }, 410),
            StepAction::RequestModel(d)
        );
    }

    #[test]
    fn switch_mid_load_releases_old_model_and_waits() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("comet");
        let b = model_hash("gauntlet");

        let ta = Target { model: a, since_ms: 0, seq: 1 };
        assert_eq!(c.step(ta, 250), StepAction::RequestModel(a));

        // User scrolls to B while A is still loading: A is released immediately, B waits 250 ms.
        let tb = Target { model: b, since_ms: 300, seq: 2 };
        assert_eq!(c.step(tb, 310), StepAction::ReleaseModel(a));
        assert_eq!(c.step(tb, 549), StepAction::None);
        assert_eq!(c.step(tb, 550), StepAction::RequestModel(b));
    }

    #[test]
    fn replace_deletes_old_before_spawning_new() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("comet");
        let b = model_hash("gauntlet");
        let ent_a = [0x1111, 0x2222];

        let ta = Target { model: a, since_ms: 0, seq: 1 };
        assert_eq!(c.step(ta, 250), StepAction::RequestModel(a));
        assert_eq!(c.step(ta, 270), StepAction::PollAndSpawn { model: a, seq: 1 });
        assert_eq!(c.on_spawn_finished(a, 1, Some(ent_a), ta), None);
        assert_eq!(c.active_entity(), Some(ent_a));

        // Selecting B waits 250 ms, then deletes A before requesting B (never 2 vehicles at once).
        let tb = Target { model: b, since_ms: 500, seq: 2 };
        assert_eq!(c.step(tb, 700), StepAction::None);
        assert_eq!(
            c.step(tb, 750),
            StepAction::DeleteAndRelease {
                entity: ent_a,
                model: a
            }
        );
        assert_eq!(c.active_entity(), None);
        assert_eq!(c.step(tb, 760), StepAction::RequestModel(b));
    }

    #[test]
    fn hide_on_close_deletes_and_releases_immediately() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("comet");
        let ent_a = [0xAAAA, 0xBBBB];
        let ta = Target { model: a, since_ms: 0, seq: 1 };

        assert_eq!(c.step(ta, 250), StepAction::RequestModel(a));
        assert_eq!(c.on_spawn_finished(a, 1, Some(ent_a), ta), None);

        // Hide arrives at t=260: immediate teardown, zero delay.
        let hidden = Target { model: 0, since_ms: 260, seq: 2 };
        assert_eq!(
            c.step(hidden, 260),
            StepAction::DeleteAndRelease {
                entity: ent_a,
                model: a
            }
        );
        assert_eq!(c.active_entity(), None);
        assert_eq!(c.step(hidden, 300), StepAction::None);
    }

    #[test]
    fn hide_while_loading_releases_model_immediately() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("akane");
        let ta = Target { model: a, since_ms: 0, seq: 2 };
        assert_eq!(c.step(ta, 250), StepAction::RequestModel(a));

        let hidden = Target { model: 0, since_ms: 260, seq: 4 };
        assert_eq!(c.step(hidden, 260), StepAction::ReleaseModel(a));
        assert_eq!(c.active_entity(), None);
        assert_eq!(c.step(hidden, 300), StepAction::None);
    }

    #[test]
    fn rejected_model_is_not_retried_until_selection_changes() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("akane");
        let b = model_hash("blast");
        let ta = Target { model: a, since_ms: 0, seq: 2 };
        assert_eq!(c.step(ta, 250), StepAction::RequestModel(a));
        c.on_request_rejected(a, 2);

        assert_eq!(c.step(ta, 5000), StepAction::None);

        let tb = Target { model: b, since_ms: 5100, seq: 4 };
        assert_eq!(c.step(tb, 5349), StepAction::None);
        assert_eq!(c.step(tb, 5350), StepAction::RequestModel(b));
    }

    #[test]
    fn in_flight_spawn_cancelled_by_hide_or_scroll() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("comet");
        let b = model_hash("gauntlet");
        let ent_a = [0xDEAD, 0xBEEF];
        let ta = Target { model: a, since_ms: 0, seq: 1 };

        assert_eq!(c.step(ta, 250), StepAction::RequestModel(a));
        // Menu closed while spawnVehicle was yielding: entity must be returned for immediate delete.
        let hidden = Target { model: 0, since_ms: 260, seq: 2 };
        assert_eq!(c.on_spawn_finished(a, 1, Some(ent_a), hidden), Some(ent_a));
        assert_eq!(c.active_entity(), None);

        // Same if user scrolled to B while spawnVehicle(A) was yielding.
        assert_eq!(c.step(ta, 500), StepAction::RequestModel(a));
        let tb = Target { model: b, since_ms: 510, seq: 3 };
        assert_eq!(c.on_spawn_finished(a, 1, Some(ent_a), tb), Some(ent_a));
        assert_eq!(c.active_entity(), None);
    }

    #[test]
    fn model_load_timeout_releases_and_does_not_loop() {
        let mut c = Controller::new(REST_DELAY_MS, MODEL_TIMEOUT_MS);
        let a = model_hash("comet");
        let b = model_hash("gauntlet");
        let ta = Target { model: a, since_ms: 0, seq: 1 };

        assert_eq!(c.step(ta, 250), StepAction::RequestModel(a));
        assert_eq!(c.step(ta, 3249), StepAction::PollAndSpawn { model: a, seq: 1 });
        assert_eq!(c.step(ta, 3250), StepAction::ReleaseModel(a));
        // Stays failed until selection changes.
        assert_eq!(c.step(ta, 5000), StepAction::None);

        let tb = Target { model: b, since_ms: 5100, seq: 2 };
        assert_eq!(c.step(tb, 5350), StepAction::RequestModel(b));
    }

    #[test]
    fn deferred_delete_clears_next_tick_without_false_failure() {
        let mut slot = Some(PendingDelete {
            entity: [0x11, 0x22],
            requested_ms: 1000,
            ticks: 0,
            retried_entity: false,
            mission_before: Some(true),
            mission_after: Some(true),
        });
        // Same-frame / early check still exists -> Waiting (no error, no retry yet).
        assert_eq!(step_pending_delete(&mut slot, true, 1050), DeletePoll::Waiting);
        assert!(slot.is_some());
        // Next frame engine drains deferred queue -> Cleared silently.
        assert_eq!(step_pending_delete(&mut slot, false, 1100), DeletePoll::Cleared);
        assert!(slot.is_none());
    }

    #[test]
    fn stuck_delete_retries_delete_entity_then_times_out_once() {
        let ent = [0xAA, 0xBB];
        let mut slot = Some(PendingDelete {
            entity: ent,
            requested_ms: 1000,
            ticks: 0,
            retried_entity: false,
            mission_before: Some(false),
            mission_after: Some(true),
        });
        assert_eq!(step_pending_delete(&mut slot, true, 1100), DeletePoll::Waiting);
        // After >= 2 ticks and >= 200ms -> retries DELETE_ENTITY once.
        assert_eq!(
            step_pending_delete(&mut slot, true, 1250),
            DeletePoll::RetryDeleteEntity(ent)
        );
        assert_eq!(step_pending_delete(&mut slot, true, 1450), DeletePoll::Waiting);
        assert_eq!(step_pending_delete(&mut slot, true, 1650), DeletePoll::Waiting);
        // After >= 5 ticks and >= 750ms -> TimedOut once and clears slot.
        match step_pending_delete(&mut slot, true, 1800) {
            DeletePoll::TimedOut(p) => {
                assert_eq!(p.entity, ent);
                assert!(p.retried_entity);
                assert_eq!(p.ticks, 5);
            }
            other => panic!("expected TimedOut, got {other:?}"),
        }
        assert!(slot.is_none());
        assert_eq!(step_pending_delete(&mut slot, true, 2000), DeletePoll::Idle);
    }

    #[cfg(feature = "vehpreview")]
    #[test]
    fn vehpreview_test_page_navigation_and_selection() {
        use crate::{keys::*, menu::*};
        use crate::tabs::vehicle_preview::VEH_PREVIEW_PAGE;
        let mut m = Menu::fake();
        m.init_veh_preview();
        assert!(m.has_veh_preview());
        assert_eq!(m.preview_selection(), None);

        // Last home row enters VEH_PREVIEW_PAGE.
        let last = m.count() - 1;
        m.row = last;
        assert!(!m.press(ENTER));
        assert_eq!(m.page, VEH_PREVIEW_PAGE);
        assert_eq!(m.page_name(), "Vehicle Preview");
        assert!(!crate::ui::scene(&m, "F8").is_empty());
        assert_eq!(m.count(), TEST_VEHICLES.len());
        assert_eq!(m.preview_selection(), Some(model_hash(TEST_VEHICLES[0].1)));

        // Scrolling updates preview_selection across all 5 vehicles.
        for &(_, model_name) in &TEST_VEHICLES[1..] {
            assert!(!m.press(DOWN));
            assert_eq!(m.preview_selection(), Some(model_hash(model_name)));
        }

        // Leaving page clears preview_selection and returns to the Home row.
        assert!(!m.press(BACK));
        assert_eq!(m.page, 0);
        assert_eq!(m.row, last);
        assert_eq!(m.preview_selection(), None);
    }
}
