use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicUsize, Ordering};

use super::config;
use super::win32::{
    self, CloseHandle, CreateToolhelp32Snapshot, FlushInstructionCache, GetCurrentProcess,
    GetLastError, INVALID_HANDLE_VALUE, MEM_COMMIT, MEM_FREE, MEM_RESERVE,
    MEMORY_BASIC_INFORMATION, MODULEENTRY32W, Module32FirstW, Module32NextW, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_READWRITE, ReadProcessMemory, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32, VirtualAlloc, VirtualProtect, VirtualQuery,
};

/// Minimum PE `SizeOfImage` used to identify `game_scarlett_master.exe` (`0x0b06d000`).
const MIN_GAME_IMAGE_SIZE: u32 = 0x0abc_e3a0;

// ---------------------------------------------------------------------------
// Verified RVAs and original bytes for retail build 1.0.2.1 (preferred base 0x140000000)
// ---------------------------------------------------------------------------

/// `LOCAL_PLAYER` (`CPed*` global).
pub const RVA_LOCAL_PLAYER: usize = 0x0ab5_6e38;

/// Site 1: `HAS_VISIBLE_SLUNG_WEAPON` (`HasVisibleSlungWeapon(CPed* rcx) -> bool`)
/// Checks back/shoulder long-gun slots 9 & 10. Feeds perception bit 13 (`0x00128ae1`),
/// `CEventShockingVisibleWeapon::vt[8]` (`0x01f98a35`), police/witness warning speech
/// (`0x02d4a93e`), AI threat (`0x02ddd89b`), and ped ambient reaction (`0x04ef5605`).
pub const RVA_HAS_VISIBLE_SLUNG_WEAPON: usize = 0x04ef_6470;
pub const VERIFY_HAS_VISIBLE_SLUNG_WEAPON: [u8; 14] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, // push rsi; sub rsp, 0x20 (5 bytes replaced)
    0x48, 0x89, 0xCE, // mov rsi, rcx
    0x48, 0x8B, 0x49, 0x20, // mov rcx, [rcx + 0x20]
    0x41, 0xB8, // mov r8d, ...
];
const REPLACE_HAS_VISIBLE_SLUNG_WEAPON_LEN: usize = 5;

/// Sites 2 & 3: Back-slot visibility calls inside `POPULATE_PED_VIS_WEAPON_FLAGS` (`0x04fd57e0`).
/// Only slots 10 (`0x04fd5992`) and 9 (`0x04fd5a30`) call `0x04ef64c0(entityMgr, pedHandle, slot)`.
/// Redirecting only these two call sites hides slung back guns for `LOCAL_PLAYER` while leaving
/// hand slot 0 (`0x04fd5851`) and carried-object check `[weaponMgr + 0x668]` (`0x04fd586b`)
/// completely vanilla. Callee-saved `r15` holds `CPed*` at both call sites.
pub const RVA_POPULATE_VIS_SLOT_10: usize = 0x04fd_5992;
pub const VERIFY_POPULATE_VIS_SLOT_10: [u8; 5] = [0xE8, 0x29, 0x0B, 0xF2, 0xFF];

pub const RVA_POPULATE_VIS_SLOT_9: usize = 0x04fd_5a30;
pub const VERIFY_POPULATE_VIS_SLOT_9: [u8; 5] = [0xE8, 0x8B, 0x0A, 0xF2, 0xFF];

/// Read-only helper target called by Sites 2 & 3 (`IsWeaponSlotVisible(entityMgr, pedHandle, slot) -> bool`).
pub const RVA_HELPER_IS_SLOT_VISIBLE: usize = 0x04ef_64c0;
pub const VERIFY_HELPER_IS_SLOT_VISIBLE: [u8; 12] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, // push rsi; push rdi; sub rsp, 0x28
    0x45, 0x31, 0xC9, // xor r9d, r9d
    0x44, 0x89, 0xC6, // mov esi, r8d
];

/// Site 6: the `jmp 0x4ef64c0` tail inside `IS_WEAPON_SLOT_VISIBLE`
/// (`0x0213bf50`, script native `0x04a89390`, hash `0xf7b925104d03c73f`).
/// At `0x0213bf8e` RAX holds the resolved `CPed*` and RCX/EDX/R8D already hold the
/// three helper arguments. The sole direct caller of `0x0213bf50` is the native thunk,
/// so a script thread is always current for this path.
pub const RVA_NATIVE_SLOT_VISIBLE: usize = 0x0213_bf8e;
pub const VERIFY_NATIVE_SLOT_VISIBLE: [u8; 5] = [0xE9, 0x2D, 0xA5, 0xDB, 0x02];
const REPLACE_NATIVE_SLOT_VISIBLE_LEN: usize = 5;

/// Log-only site: `GET_PED_WEAPON_ENTITY_IN_SLOT(rcx = out, rdx = ped, r8d = slot)`
/// (`0x0213ce40`, script native `0x04a82850`). 6 bytes replaced:
/// `push rsi; push rdi; sub rsp, 0x28` - an instruction boundary with no RIP-relative
/// operand, no stack arguments and no branch target inside the replaced range.
pub const RVA_NATIVE_GET_WEAPON_ENTITY_IN_SLOT: usize = 0x0213_ce40;
pub const VERIFY_NATIVE_GET_WEAPON_ENTITY_IN_SLOT: [u8; 6] =
    [0x56, 0x57, 0x48, 0x83, 0xEC, 0x28];
const REPLACE_NATIVE_GET_WEAPON_ENTITY_IN_SLOT_LEN: usize = 6;

/// Log-only site: `GET_PED_WEAPON_GUID_IN_SLOT(rcx = ped, rdx = out, r8d = slot,
/// r9d = flag)` (`0x01079670`, script native `0x04a853e0`). 5 bytes replaced:
/// `push r14; push rsi; push rdi; push rbx` - an instruction boundary with no
/// RIP-relative operand, no stack arguments and no branch target inside.
pub const RVA_NATIVE_GET_WEAPON_GUID_IN_SLOT: usize = 0x0107_9670;
pub const VERIFY_NATIVE_GET_WEAPON_GUID_IN_SLOT: [u8; 5] = [0x41, 0x56, 0x56, 0x57, 0x53];
const REPLACE_NATIVE_GET_WEAPON_GUID_IN_SLOT_LEN: usize = 5;

/// Read-only helper: `0x04f61e80(out_thread_id)` writes the current script thread id,
/// or 0 when this thread runs no script.
pub const RVA_GET_SCR_THREAD_ID: usize = 0x04f6_1e80;
pub const VERIFY_GET_SCR_THREAD_ID: [u8; 12] =
    [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x7C, 0x24, 0x2C];

/// Read-only helper: `0x020f36c0()` returns the current script name hash in EAX.
/// It dereferences the thread object without a null check, so it is only called after
/// `RVA_GET_SCR_THREAD_ID` reported a non-zero id. `0x04f61f00` (its `gs:[0x58]` read) is
/// deliberately NOT verified: VODKA rewrites that load to a call at start-up.
pub const RVA_SCRIPT_HASH: usize = 0x020f_36c0;
pub const VERIFY_SCRIPT_HASH: [u8; 12] =
    [0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x74, 0x24, 0x2C, 0x48, 0x89];

// ---------------------------------------------------------------------------
// Runtime state & rate-limited suppression logging
// ---------------------------------------------------------------------------

const RVA_OTHER_VISIBLE: usize = 0x0559_7700;
const VERIFY_OTHER_VISIBLE: [u8; 15] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce, 0x48, 0x89, 0xd1, 0x4c, 0x89, 0xc7,
];
const VISIBLE_LEN: usize = 6;
const RVA_SLOT_TRACE: usize = 0x050e_0d8f;
// Include the caller's handle load and this setup in the preflight below.
const VERIFY_SLOT_TRACE: [u8; 5] = [0xe8, 0xfc, 0x06, 0x00, 0x00];
const RVA_SLOT_ARGS: usize = 0x050e_0d86;
const VERIFY_SLOT_ARGS: [u8; 9] = [0x8b, 0x90, 0x9c, 0x00, 0x00, 0x00, 0x48, 0x89, 0xf1];
const RVA_SLOT_LOOKUP: usize = 0x050e_1490;
const VERIFY_SLOT_LOOKUP: [u8; 10] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0x89, 0xd1];
static ORIG_OTHER_VISIBLE: AtomicUsize = AtomicUsize::new(0);

fn due(last: &AtomicI64, now: i64, interval: i64) -> bool {
    let old = last.load(Ordering::Relaxed);
    (old == 0 || now.saturating_sub(old) >= interval)
        && last.compare_exchange(old, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

fn log_due(last: &AtomicI64) -> bool {
    due(last, win32::qpc_now(), win32::qpc_freq_i64().saturating_mul(SUPPRESS_LOG_INTERVAL_SECS))
}

fn other_visible(result: usize, enabled: bool, mode: u8, actor: i32, slot: i32,
                 local: usize, primary: usize, secondary: usize) -> bool {
    result as u8 != 0 && enabled && mode == 1 && actor == 1 && matches!(slot, 9 | 10)
        && ptr_ok(local) && secondary == local && primary != local
}

// vt+0x58 receives (condition, weapon data, context). Only AL is defined on
// every path. Preserve the entire machine result on all passthrough paths.
unsafe extern "win64" fn hook_other_visible(this: usize, data: usize, ctx: usize) -> usize {
    let orig: unsafe extern "win64" fn(usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIG_OTHER_VISIBLE.load(Ordering::Acquire)) };
    let result = unsafe { orig(this, data, ctx) };
    let enabled = config::is_enabled();
    if result as u8 == 0 || !enabled || !ptr_ok(ctx) {
        return result;
    }
    let mode = unsafe { *((this + 0x30) as *const u8) };
    let actor = unsafe { *((this + 0x10) as *const i32) };
    let slot = unsafe { *((this + 0x1c) as *const i32) };
    if mode != 1 || actor != 1 || !matches!(slot, 9 | 10) {
        return result;
    }
    // 04e6ea20 indexes the context directly for actors 0 and 1.
    let primary = unsafe { ((ctx + 0x20) as *const usize).read_unaligned() };
    let secondary = unsafe { ((ctx + 0x28) as *const usize).read_unaligned() };
    let local = unsafe { read_local_player(GAME_BASE.load(Ordering::Acquire)) };
    if other_visible(result, enabled, mode, actor, slot, local, primary, secondary) {
        static LAST: [AtomicI64; 2] = [const { AtomicI64::new(0) }; 2];
        if log_due(&LAST[(slot - 9) as usize]) {
            super::log::log_info!("SUPPRESSED: CCond_05597700 slot={slot} actor={actor}");
        }
        return 0;
    }
    result
}

// Never evict a live key. If the bounded table fills, skip new diagnostics.
struct Trace {
    key: AtomicU64,
    last: AtomicI64,
}

unsafe fn trace_slot(vt: usize, actor: i32, slot: i32, entry: usize) {
    static TABLE: [Trace; 256] = [const {
        Trace { key: AtomicU64::new(0), last: AtomicI64::new(0) }
    }; 256];
    if !(1..0x8000_0000).contains(&vt) || !matches!(slot, 9 | 10) {
        return;
    }
    let key = (vt as u64) << 33 | (actor as u32 as u64) << 1 | (slot - 9) as u64;
    let start = (vt >> 3) ^ (actor as usize).wrapping_mul(31) ^ slot as usize;
    for i in 0..TABLE.len() {
        let row = &TABLE[start.wrapping_add(i) % TABLE.len()];
        if let Err(k) = row.key.compare_exchange(0, key, Ordering::Relaxed, Ordering::Relaxed) {
            if k != key {
                continue;
            }
        }
        if log_due(&row.last) {
            // Same sentinel the caller checks immediately on return.
            let occupied = unsafe { *((entry + 0x20) as *const i32) != -1 };
            super::log::log_info!("TRACE: CCond_050e1490 actor={actor} vtable_rva={vt:#010x} slot={slot} occupied={occupied}");
        }
        break;
    }
}

// R8 is relay metadata copied from RAX before the original two-argument call.
unsafe extern "win64" fn hook_slot_trace(this: usize, handle: u32, ped: usize) -> usize {
    let base = GAME_BASE.load(Ordering::Acquire);
    let orig: unsafe extern "win64" fn(usize, u32) -> usize =
        unsafe { std::mem::transmute(base + RVA_SLOT_LOOKUP) };
    let entry = unsafe { orig(this, handle) };
    if ptr_ok(ped) && ped == unsafe { read_local_player(base) } && ptr_ok(entry) {
        let slot = unsafe { *((this + 0x1c) as *const i32) };
        let actor = unsafe { *((this + 0x10) as *const i32) };
        let vt = unsafe { (this as *const usize).read_unaligned() };
        unsafe { trace_slot(vt.wrapping_sub(base), actor, slot, entry) };
    }
    entry
}

static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_HAS_VISIBLE_SLUNG: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_WEAPON_ENTITY_IN_SLOT: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_WEAPON_GUID_IN_SLOT: AtomicUsize = AtomicUsize::new(0);

const SITE_COUNT: usize = 2;
const SITE_NAMES: [&str; SITE_COUNT] = [
    "HAS_VISIBLE_SLUNG_WEAPON",
    "POPULATE_PED_VIS_WEAPON_FLAGS",
];
const SITE_SLUNG: usize = 0;
const SITE_PED_PROFILE_BACK: usize = 1;

static SUPPRESS_COUNTS: [AtomicU64; SITE_COUNT] = [const { AtomicU64::new(0) }; SITE_COUNT];
static SUPPRESS_LAST_QPC: [AtomicI64; SITE_COUNT] = [const { AtomicI64::new(0) }; SITE_COUNT];

/// Minimum interval between suppression log lines per site (5 seconds).
const SUPPRESS_LOG_INTERVAL_SECS: i64 = 5;

fn record_suppression(site_idx: usize) {
    SUPPRESS_COUNTS[site_idx].fetch_add(1, Ordering::Relaxed);
    let now = win32::qpc_now();
    let last = SUPPRESS_LAST_QPC[site_idx].load(Ordering::Relaxed);
    let interval = win32::qpc_freq_i64().saturating_mul(SUPPRESS_LOG_INTERVAL_SECS);
    if last == 0 || now.saturating_sub(last) >= interval {
        if SUPPRESS_LAST_QPC[site_idx]
            .compare_exchange(last, now, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            let hits = SUPPRESS_COUNTS[site_idx].swap(0, Ordering::Relaxed).max(1);
            super::log::log_info!("SUPPRESSED: {} (hits={hits})", SITE_NAMES[site_idx]);
        }
    }
}

/// Pure decision function for back-slung long-gun suppression.
/// Suppresses only when the original reported a visible slung weapon, the mod is enabled,
/// and the queried ped is `LOCAL_PLAYER` (including while wanted — concealed means concealed).
#[inline]
pub fn should_suppress_back_weapon(
    original_was_true: bool,
    enabled: bool,
    is_local_player: bool,
) -> bool {
    original_was_true && enabled && is_local_player
}

/// Pure decision for the script native `IS_WEAPON_SLOT_VISIBLE` (`0x0213bf50`).
/// Only back slots 9 & 10 of `LOCAL_PLAYER` are concealed; hand slot 0 and every other
/// slot, ped, disabled state or false original answer pass through untouched.
#[inline]
pub fn should_suppress_native_slot_visible(
    original_was_true: bool,
    enabled: bool,
    slot: i32,
    is_local_player: bool,
) -> bool {
    original_was_true && enabled && matches!(slot, 9 | 10) && is_local_player
}

#[derive(Clone, Copy)]
pub struct GameModule {
    pub base: usize,
    pub size_of_image: u32,
    pub timestamp: u32,
}

#[inline]
fn ptr_ok(p: usize) -> bool {
    p >= 0x1_0000 && (p >> 47) == 0 && (p & 3) == 0
}

#[inline]
unsafe fn read_local_player(base: usize) -> usize {
    if base == 0 {
        return 0;
    }
    let ped = unsafe { ((base + RVA_LOCAL_PLAYER) as *const usize).read_volatile() };
    if ptr_ok(ped) { ped } else { 0 }
}

/// Current script name hash, or 0 when this thread runs no script.
/// `0x04f61e80` writes 0 when no `scrThread` is current; `0x020f36c0` would dereference a
/// null thread object, so it is only called after a non-zero thread id was reported.
#[inline]
unsafe fn current_script_hash(base: usize) -> u32 {
    if base == 0 {
        return 0;
    }
    let mut tid = 0u32;
    let get_tid: unsafe extern "win64" fn(*mut u32) =
        unsafe { std::mem::transmute(base + RVA_GET_SCR_THREAD_ID) };
    unsafe { get_tid(&mut tid) };
    if tid == 0 {
        return 0;
    }
    let hash: unsafe extern "win64" fn() -> u32 =
        unsafe { std::mem::transmute(base + RVA_SCRIPT_HASH) };
    unsafe { hash() }
}

fn safe_read(addr: usize, out: &mut [u8]) -> bool {
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            out.as_mut_ptr() as *mut c_void,
            out.len(),
            &mut read,
        )
    };
    ok != 0 && read == out.len()
}

fn check_pe64_game(base: usize) -> Option<GameModule> {
    let mut dos = [0u8; 0x40];
    if !safe_read(base, &mut dos) || dos[0] != b'M' || dos[1] != b'Z' {
        return None;
    }
    let e_lfanew = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]) as usize;
    if !(0x40..=0x1000).contains(&e_lfanew) {
        return None;
    }
    let mut nt = [0u8; 0x60];
    if !safe_read(base + e_lfanew, &mut nt) || &nt[0..4] != b"PE\0\0" {
        return None;
    }
    let machine = u16::from_le_bytes([nt[4], nt[5]]);
    let timestamp = u32::from_le_bytes([nt[8], nt[9], nt[10], nt[11]]);
    let magic = u16::from_le_bytes([nt[0x18], nt[0x19]]);
    let size_of_image = u32::from_le_bytes([nt[0x50], nt[0x51], nt[0x52], nt[0x53]]);
    if machine == 0x8664 && magic == 0x020B && size_of_image >= MIN_GAME_IMAGE_SIZE {
        Some(GameModule { base, size_of_image, timestamp })
    } else {
        None
    }
}

pub fn find_game_module() -> Option<GameModule> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return None;
    }
    let mut me: MODULEENTRY32W = unsafe { std::mem::zeroed() };
    me.dwSize = std::mem::size_of::<MODULEENTRY32W>() as u32;
    let mut found = None;
    if unsafe { Module32FirstW(snap, &mut me) } != 0 {
        loop {
            let base = me.modBaseAddr as usize;
            if base != 0 && me.modBaseSize >= MIN_GAME_IMAGE_SIZE {
                if let Some(gm) = check_pe64_game(base) {
                    found = Some(gm);
                    break;
                }
            }
            if unsafe { Module32NextW(snap, &mut me) } == 0 {
                break;
            }
        }
    }
    unsafe { CloseHandle(snap) };
    found
}

// ---------------------------------------------------------------------------
// Hook callbacks (always call original FIRST so logs reflect actual detections)
// ---------------------------------------------------------------------------

unsafe extern "win64" fn hook_has_visible_slung_weapon(ped: usize) -> u8 {
    let orig_addr = ORIG_HAS_VISIBLE_SLUNG.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "win64" fn(usize) -> u8 = unsafe { std::mem::transmute(orig_addr) };
    let res = unsafe { orig(ped) };
    if res == 0 {
        return 0;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    let is_local = ptr_ok(ped) && base != 0 && ped == unsafe { read_local_player(base) };
    if should_suppress_back_weapon(true, config::is_enabled(), is_local) {
        record_suppression(SITE_SLUNG);
        0
    } else {
        res
    }
}

/// Call-site hook for Sites 2 & 3 (`0x04fd5992` slot 10, `0x04fd5a30` slot 9 inside `0x04fd57e0`).
/// Relay stub copies callee-saved `r15` (`CPed*`) into volatile `r9` (`4D 89 F9`).
unsafe extern "win64" fn hook_is_back_slot_visible(
    entity_mgr: usize,
    ped_handle: u32,
    slot: u32,
    ped: usize,
) -> u8 {
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return 0;
    }
    let orig: unsafe extern "win64" fn(usize, u32, u32) -> u8 =
        unsafe { std::mem::transmute(base + RVA_HELPER_IS_SLOT_VISIBLE) };
    let res = unsafe { orig(entity_mgr, ped_handle, slot) };
    if res == 0 {
        return 0;
    }
    let is_local = ptr_ok(ped) && ped == unsafe { read_local_player(base) };
    if should_suppress_back_weapon(true, config::is_enabled(), is_local) {
        record_suppression(SITE_PED_PROFILE_BACK);
        0
    } else {
        res
    }
}

/// Site 6 relay hook (`0x0213bf8e`, `IS_WEAPON_SLOT_VISIBLE`).
/// The relay stub copies the live `CPed*` from RAX into volatile `r9` (`49 89 C1`); the
/// helper arguments are already in RCX/EDX/R8D. The original helper runs first so the log
/// reflects the vanilla answer. Only back slots 9/10 of `LOCAL_PLAYER` become false.
unsafe extern "win64" fn hook_native_slot_visible(
    entity_mgr: usize,
    ped_handle: u32,
    slot: u32,
    ped: usize,
) -> u8 {
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return 0;
    }
    let orig: unsafe extern "win64" fn(usize, u32, u32) -> u8 =
        unsafe { std::mem::transmute(base + RVA_HELPER_IS_SLOT_VISIBLE) };
    let res = unsafe { orig(entity_mgr, ped_handle, slot) };
    if res == 0 {
        return 0;
    }
    let slot = slot as i32;
    if !matches!(slot, 9 | 10) {
        return res;
    }
    let is_local = ptr_ok(ped) && ped == unsafe { read_local_player(base) };
    if !is_local {
        return res;
    }
    let enabled = config::is_enabled();
    if should_suppress_native_slot_visible(true, enabled, slot, true) {
        static LAST: [AtomicI64; 2] = [const { AtomicI64::new(0) }; 2];
        if log_due(&LAST[(slot - 9) as usize]) {
            let hash = unsafe { current_script_hash(base) };
            super::log::log_info!(
                "SUPPRESSED: Native_IS_WEAPON_SLOT_VISIBLE slot={slot} script={hash:#010x}"
            );
        }
        0
    } else {
        if !enabled {
            static LAST_OFF: [AtomicI64; 2] = [const { AtomicI64::new(0) }; 2];
            if log_due(&LAST_OFF[(slot - 9) as usize]) {
                let hash = unsafe { current_script_hash(base) };
                super::log::log_info!(
                    "TRACE: Native_IS_WEAPON_SLOT_VISIBLE slot={slot} script={hash:#010x}"
                );
            }
        }
        res
    }
}

/// Log-only site (`0x0213ce40`, native `GET_PED_WEAPON_ENTITY_IN_SLOT(out, ped, slot)`).
/// Never alters arguments or the machine result; logs the local player's back slots only.
unsafe extern "win64" fn hook_native_get_weapon_entity_in_slot(
    out: usize,
    ped: usize,
    slot: u32,
) -> usize {
    let orig_addr = ORIG_GET_WEAPON_ENTITY_IN_SLOT.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "win64" fn(usize, usize, u32) -> usize =
        unsafe { std::mem::transmute(orig_addr) };
    let res = unsafe { orig(out, ped, slot) };
    let slot = slot as i32;
    if !matches!(slot, 9 | 10) {
        return res;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    if ptr_ok(ped) && ped == unsafe { read_local_player(base) } {
        static LAST: [AtomicI64; 2] = [const { AtomicI64::new(0) }; 2];
        if log_due(&LAST[(slot - 9) as usize]) {
            let hash = unsafe { current_script_hash(base) };
            super::log::log_info!(
                "TRACE: Native_GET_PED_WEAPON_ENTITY_IN_SLOT slot={slot} script={hash:#010x}"
            );
        }
    }
    res
}

/// Log-only site (`0x01079670`, native `GET_PED_WEAPON_GUID_IN_SLOT(ped, out, slot, flag)`).
/// Never alters arguments or the machine result; logs the local player's back slots only.
unsafe extern "win64" fn hook_native_get_weapon_guid_in_slot(
    ped: usize,
    out: usize,
    slot: u32,
    flag: u32,
) -> usize {
    let orig_addr = ORIG_GET_WEAPON_GUID_IN_SLOT.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "win64" fn(usize, usize, u32, u32) -> usize =
        unsafe { std::mem::transmute(orig_addr) };
    let res = unsafe { orig(ped, out, slot, flag) };
    let slot = slot as i32;
    if !matches!(slot, 9 | 10) {
        return res;
    }
    let base = GAME_BASE.load(Ordering::Acquire);
    if ptr_ok(ped) && ped == unsafe { read_local_player(base) } {
        static LAST: [AtomicI64; 2] = [const { AtomicI64::new(0) }; 2];
        if log_due(&LAST[(slot - 9) as usize]) {
            let hash = unsafe { current_script_hash(base) };
            super::log::log_info!(
                "TRACE: Native_GET_PED_WEAPON_GUID_IN_SLOT slot={slot} script={hash:#010x}"
            );
        }
    }
    res
}

// ---------------------------------------------------------------------------
// Trampoline arena & atomic patching
// ---------------------------------------------------------------------------

fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut u8> {
    const GRANULARITY: usize = 0x10000;
    const MAX_DIST: usize = 0x7000_0000;

    let try_range = |start: usize, end: usize| -> Option<*mut u8> {
        let mut cur = (start + GRANULARITY - 1) & !(GRANULARITY - 1);
        while cur < end {
            let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let got = unsafe {
                VirtualQuery(
                    cur as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if got == 0 || mbi.RegionSize == 0 {
                break;
            }
            let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
            if mbi.State == MEM_FREE {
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

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4], String> {
    let diff = to as i64 - from_end as i64;
    i32::try_from(diff)
        .map(i32::to_le_bytes)
        .map_err(|_| format!("rel32 out of range: from {from_end:#x} to {to:#x}"))
}

fn emit_abs_jmp(prefix: &[u8], target: usize) -> Vec<u8> {
    let mut c = Vec::with_capacity(prefix.len() + 14);
    c.extend_from_slice(prefix);
    c.extend([0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
    c.extend((target as u64).to_le_bytes());
    c
}

fn hex_bytes(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

struct CodeArena {
    base: *mut u8,
    offset: usize,
    cap: usize,
}

impl CodeArena {
    fn emit(&mut self, bytes: &[u8]) -> Result<usize, String> {
        let aligned = (self.offset + 15) & !15;
        if aligned + bytes.len() > self.cap {
            return Err("trampoline arena full".into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.base.add(aligned), bytes.len());
        }
        self.offset = aligned + bytes.len();
        Ok(self.base as usize + aligned)
    }
}

fn verify_bytes(name: &str, base: usize, rva: usize, expected: &[u8]) -> Result<(), String> {
    let addr = base + rva;
    let mut actual = vec![0u8; expected.len()];
    if !safe_read(addr, &mut actual) {
        return Err(format!("{name} @ RVA {rva:#x}: failed to read memory at {addr:#x}"));
    }
    if actual.as_slice() != expected {
        return Err(format!(
            "{name} @ RVA {rva:#x}: byte mismatch (expected [{}], found [{}])",
            hex_bytes(expected),
            hex_bytes(&actual)
        ));
    }
    Ok(())
}

unsafe fn write_patch_bytes(name: &str, addr: usize, patch: &[u8]) -> Result<(), String> {
    assert!(patch.len() <= 8);
    let mut cur = [0u8; 8];
    if !safe_read(addr, &mut cur) {
        return Err(format!("{name}: failed to read 8 bytes at {addr:#x}"));
    }
    cur[..patch.len()].copy_from_slice(patch);
    let patched_u64 = u64::from_le_bytes(cur);

    let mut old_prot = 0u32;
    if unsafe { VirtualProtect(addr as *mut c_void, 8, PAGE_EXECUTE_READWRITE, &mut old_prot) } == 0
    {
        return Err(format!(
            "{name}: VirtualProtect(RWX) failed (err={})",
            unsafe { GetLastError() }
        ));
    }
    unsafe {
        (addr as *mut u64).write_unaligned(patched_u64);
        let mut tmp = 0u32;
        VirtualProtect(addr as *mut c_void, 8, old_prot, &mut tmp);
        FlushInstructionCache(GetCurrentProcess(), addr as *const c_void, 8);
    }
    Ok(())
}

struct PendingPatch {
    name: &'static str,
    rva: usize,
    bytes: Vec<u8>,
}

/// Phase 1: Verifies every patch site and helper prologue BEFORE modifying any game code.
/// On any mismatch, logs the error and applies nothing.
/// Phase 2: Allocates RX trampolines, precomputes all rel32 patches, then writes every site.
pub fn install_all(gm: GameModule) -> bool {
    let base = gm.base;
    super::log::log_info!(
        "found game image: base={base:#x} SizeOfImage={:#x} TimeDateStamp={:#x}",
        gm.size_of_image,
        gm.timestamp
    );

    // -----------------------------------------------------------------------
    // Phase 1: All-or-nothing byte verification across all sites and dependencies
    // -----------------------------------------------------------------------
    let checks: [(&str, usize, &[u8]); 13] = [
        ("OTHER_VISIBLE", RVA_OTHER_VISIBLE, &VERIFY_OTHER_VISIBLE),
        ("SLOT_TRACE", RVA_SLOT_TRACE, &VERIFY_SLOT_TRACE),
        ("SLOT_ARGS", RVA_SLOT_ARGS, &VERIFY_SLOT_ARGS),
        ("SLOT_LOOKUP", RVA_SLOT_LOOKUP, &VERIFY_SLOT_LOOKUP),
        ("HAS_VISIBLE_SLUNG_WEAPON", RVA_HAS_VISIBLE_SLUNG_WEAPON, &VERIFY_HAS_VISIBLE_SLUNG_WEAPON),
        ("POPULATE_VIS_SLOT_10", RVA_POPULATE_VIS_SLOT_10, &VERIFY_POPULATE_VIS_SLOT_10),
        ("POPULATE_VIS_SLOT_9", RVA_POPULATE_VIS_SLOT_9, &VERIFY_POPULATE_VIS_SLOT_9),
        ("HELPER_IS_SLOT_VISIBLE", RVA_HELPER_IS_SLOT_VISIBLE, &VERIFY_HELPER_IS_SLOT_VISIBLE),
        ("NATIVE_SLOT_VISIBLE", RVA_NATIVE_SLOT_VISIBLE, &VERIFY_NATIVE_SLOT_VISIBLE),
        ("NATIVE_GET_WEAPON_ENTITY_IN_SLOT", RVA_NATIVE_GET_WEAPON_ENTITY_IN_SLOT, &VERIFY_NATIVE_GET_WEAPON_ENTITY_IN_SLOT),
        ("NATIVE_GET_WEAPON_GUID_IN_SLOT", RVA_NATIVE_GET_WEAPON_GUID_IN_SLOT, &VERIFY_NATIVE_GET_WEAPON_GUID_IN_SLOT),
        ("GET_SCR_THREAD_ID", RVA_GET_SCR_THREAD_ID, &VERIFY_GET_SCR_THREAD_ID),
        ("SCRIPT_HASH", RVA_SCRIPT_HASH, &VERIFY_SCRIPT_HASH),
    ];

    let mut failed = false;
    for (name, rva, expected) in checks {
        if let Err(e) = verify_bytes(name, base, rva, expected) {
            super::log::log_info!("VERIFY FAILED: {e}");
            failed = true;
        }
    }
    if failed {
        super::log::log_info!("ABORT: one or more byte checks failed; NO patches were applied.");
        return false;
    }
    super::log::log_info!("verified original bytes for all eight patch sites and dependencies");

    // -----------------------------------------------------------------------
    // Phase 2: Build trampolines/relays and precompute all rel32 patch bytes
    // -----------------------------------------------------------------------
    let Some(page) = alloc_near_page(base, gm.size_of_image as usize) else {
        super::log::log_info!(
            "ABORT: failed to allocate trampoline page within rel32 reach of {base:#x}; NO patches were applied."
        );
        return false;
    };
    let mut arena = CodeArena { base: page, offset: 0, cap: 0x1000 };

    let slung_tramp = arena
        .emit(&emit_abs_jmp(
            &VERIFY_HAS_VISIBLE_SLUNG_WEAPON[..REPLACE_HAS_VISIBLE_SLUNG_WEAPON_LEN],
            base + RVA_HAS_VISIBLE_SLUNG_WEAPON + REPLACE_HAS_VISIBLE_SLUNG_WEAPON_LEN,
        ))
        .unwrap();
    let slung_relay = arena
        .emit(&emit_abs_jmp(&[], hook_has_visible_slung_weapon as *const () as usize))
        .unwrap();

    // Sites 2 & 3 (`0x04fd5992`, `0x04fd5a30` inside `0x04fd57e0`) hold `CPed*` in callee-saved `r15`:
    //   4D 89 F9  mov r9, r15
    let back_slot_relay = arena
        .emit(&emit_abs_jmp(&[0x4D, 0x89, 0xF9], hook_is_back_slot_visible as *const () as usize))
        .unwrap();

    let visible_tramp = arena.emit(&emit_abs_jmp(
        &VERIFY_OTHER_VISIBLE[..VISIBLE_LEN], base + RVA_OTHER_VISIBLE + VISIBLE_LEN,
    )).unwrap();
    let visible_relay = arena.emit(&emit_abs_jmp(
        &[], hook_other_visible as *const () as usize,
    )).unwrap();
    let trace_relay = arena.emit(&emit_abs_jmp(
        &[0x49, 0x89, 0xc0], // mov r8,rax
        hook_slot_trace as *const () as usize,
    )).unwrap();

    // Site 6 (`0x0213bf8e`) already has `CPed*` in RAX:
    //   49 89 C1  mov r9, rax
    let native_visible_relay = arena.emit(&emit_abs_jmp(
        &[0x49, 0x89, 0xC1],
        hook_native_slot_visible as *const () as usize,
    )).unwrap();

    // Log-only prologue hook for `GET_PED_WEAPON_ENTITY_IN_SLOT` (`0x0213ce40`, 6 bytes).
    let entity_tramp = arena.emit(&emit_abs_jmp(
        &VERIFY_NATIVE_GET_WEAPON_ENTITY_IN_SLOT[..REPLACE_NATIVE_GET_WEAPON_ENTITY_IN_SLOT_LEN],
        base + RVA_NATIVE_GET_WEAPON_ENTITY_IN_SLOT
            + REPLACE_NATIVE_GET_WEAPON_ENTITY_IN_SLOT_LEN,
    )).unwrap();
    let entity_relay = arena.emit(&emit_abs_jmp(
        &[],
        hook_native_get_weapon_entity_in_slot as *const () as usize,
    )).unwrap();

    // Log-only prologue hook for `GET_PED_WEAPON_GUID_IN_SLOT` (`0x01079670`, 5 bytes).
    let guid_tramp = arena.emit(&emit_abs_jmp(
        &VERIFY_NATIVE_GET_WEAPON_GUID_IN_SLOT[..REPLACE_NATIVE_GET_WEAPON_GUID_IN_SLOT_LEN],
        base + RVA_NATIVE_GET_WEAPON_GUID_IN_SLOT
            + REPLACE_NATIVE_GET_WEAPON_GUID_IN_SLOT_LEN,
    )).unwrap();
    let guid_relay = arena.emit(&emit_abs_jmp(
        &[],
        hook_native_get_weapon_guid_in_slot as *const () as usize,
    )).unwrap();

    let build_jmp = |name: &'static str, rva: usize, replace_len: usize, target: usize| -> Result<PendingPatch, String> {
        let mut bytes = vec![0x90u8; replace_len];
        bytes[0] = 0xE9;
        let r = rel32(base + rva + 5, target)?;
        bytes[1..5].copy_from_slice(&r);
        Ok(PendingPatch { name, rva, bytes })
    };
    let build_call = |name: &'static str, rva: usize, target: usize| -> Result<PendingPatch, String> {
        let mut bytes = vec![0u8; 5];
        bytes[0] = 0xE8;
        let r = rel32(base + rva + 5, target)?;
        bytes[1..5].copy_from_slice(&r);
        Ok(PendingPatch { name, rva, bytes })
    };

    let patches = match (|| -> Result<Vec<PendingPatch>, String> {
        Ok(vec![
            build_jmp(
                "HAS_VISIBLE_SLUNG_WEAPON",
                RVA_HAS_VISIBLE_SLUNG_WEAPON,
                REPLACE_HAS_VISIBLE_SLUNG_WEAPON_LEN,
                slung_relay,
            )?,
            build_call("POPULATE_VIS_SLOT_10", RVA_POPULATE_VIS_SLOT_10, back_slot_relay)?,
            build_call("POPULATE_VIS_SLOT_9", RVA_POPULATE_VIS_SLOT_9, back_slot_relay)?,
            build_jmp("OTHER_VISIBLE", RVA_OTHER_VISIBLE, VISIBLE_LEN, visible_relay)?,
            build_call("SLOT_TRACE", RVA_SLOT_TRACE, trace_relay)?,
            build_jmp(
                "NATIVE_SLOT_VISIBLE",
                RVA_NATIVE_SLOT_VISIBLE,
                REPLACE_NATIVE_SLOT_VISIBLE_LEN,
                native_visible_relay,
            )?,
            build_jmp(
                "NATIVE_GET_WEAPON_ENTITY_IN_SLOT",
                RVA_NATIVE_GET_WEAPON_ENTITY_IN_SLOT,
                REPLACE_NATIVE_GET_WEAPON_ENTITY_IN_SLOT_LEN,
                entity_relay,
            )?,
            build_jmp(
                "NATIVE_GET_WEAPON_GUID_IN_SLOT",
                RVA_NATIVE_GET_WEAPON_GUID_IN_SLOT,
                REPLACE_NATIVE_GET_WEAPON_GUID_IN_SLOT_LEN,
                guid_relay,
            )?,
        ])
    })() {
        Ok(v) => v,
        Err(e) => {
            super::log::log_info!("ABORT: {e}; NO patches were applied.");
            return false;
        }
    };

    // Publish trampoline pointer and lock the arena RX before patching any game site.
    GAME_BASE.store(base, Ordering::Release);
    win32::qpc_freq_i64();
    ORIG_OTHER_VISIBLE.store(visible_tramp, Ordering::Release);
    ORIG_HAS_VISIBLE_SLUNG.store(slung_tramp, Ordering::Release);
    ORIG_GET_WEAPON_ENTITY_IN_SLOT.store(entity_tramp, Ordering::Release);
    ORIG_GET_WEAPON_GUID_IN_SLOT.store(guid_tramp, Ordering::Release);

    let mut old_prot = 0u32;
    if unsafe { VirtualProtect(page as *mut c_void, 0x1000, PAGE_EXECUTE_READ, &mut old_prot) } == 0
    {
        super::log::log_info!(
            "ABORT: VirtualProtect(RX) on trampoline page failed (err={}); NO patches were applied.",
            unsafe { GetLastError() }
        );
        return false;
    }
    unsafe { FlushInstructionCache(GetCurrentProcess(), page as *const c_void, arena.offset) };
    super::log::log_info!(
        "allocated trampoline page at {:#x} ({} bytes used)",
        page as usize,
        arena.offset
    );

    for p in &patches {
        match unsafe { write_patch_bytes(p.name, base + p.rva, &p.bytes) } {
            Ok(()) => super::log::log_info!("PATCH APPLIED: {} @ RVA {:#x}", p.name, p.rva),
            Err(e) => {
                super::log::log_info!("PATCH FAILED: {e}");
                return false;
            }
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel32_math() {
        assert_eq!(rel32(0x14000_0005, 0x14000_0015).unwrap(), 0x10i32.to_le_bytes());
        assert_eq!(rel32(0x14000_0015, 0x14000_0005).unwrap(), (-0x10i32).to_le_bytes());
        assert!(rel32(0x1_0000_0000, 0x3_0000_0000).is_err());
    }

    #[test]
    fn abs_jmp_stub_encoding() {
        let stub = emit_abs_jmp(&[0x4D, 0x89, 0xF9], 0x1122_3344_5566_7788);
        assert_eq!(&stub[0..3], &[0x4D, 0x89, 0xF9]);
        assert_eq!(&stub[3..9], &[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(&stub[9..17], &0x1122_3344_5566_7788u64.to_le_bytes());
    }

    #[test]
    fn back_weapon_suppression_decision() {
        // Original returned false (no slung weapon) -> never suppress.
        assert!(!should_suppress_back_weapon(false, true, true));
        // Mod disabled or non-player ped -> never suppress.
        assert!(!should_suppress_back_weapon(true, false, true));
        assert!(!should_suppress_back_weapon(true, true, false));
        assert!(!should_suppress_back_weapon(true, false, false));
        // Original returned true for LOCAL_PLAYER while enabled -> suppress.
        assert!(should_suppress_back_weapon(true, true, true));
    }

    #[test]
    fn native_slot_visible_decision_over_all_slots() {
        for slot in -1..=18 {
            for enabled in [false, true] {
                for is_local in [false, true] {
                    for original in [false, true] {
                        let want =
                            original && enabled && (slot == 9 || slot == 10) && is_local;
                        assert_eq!(
                            should_suppress_native_slot_visible(original, enabled, slot, is_local),
                            want,
                            "slot={slot} enabled={enabled} local={is_local} original={original}"
                        );
                    }
                }
            }
        }
        // Hand slot 0 and every other slot stay vanilla even for the local player.
        for slot in [-1, 0, 1, 2, 3, 4, 8, 11, 18] {
            assert!(!should_suppress_native_slot_visible(true, true, slot, true));
        }
        assert!(should_suppress_native_slot_visible(true, true, 9, true));
        assert!(should_suppress_native_slot_visible(true, true, 10, true));
    }

    #[test]
    fn only_secondary_player_visible_back_slots() {
        for slot in -1..=18 {
            for actor in -1..=4 {
                for mode in 0..=2 {
                    assert_eq!(other_visible(1, true, mode, actor, slot, 0x10000, 0x20000, 0x10000),
                               actor == 1 && mode == 1 && (slot == 9 || slot == 10));
                }
            }
        }
        let p = 0x10000;
        assert!(!other_visible(0x100, true, 1, 1, 9, p, 0, p));
        assert!(!other_visible(1, false, 1, 1, 9, p, 0, p));
        assert!(!other_visible(1, true, 1, 1, 9, p, p, p));
        assert!(!other_visible(1, true, 1, 1, 9, p, 0, p + 8));
        assert!(!other_visible(1, true, 1, 1, 9, 0, p, 0));
    }

    #[test]
    fn forwards_three_arguments_and_full_machine_result() {
        unsafe extern "win64" fn echo(a: usize, b: usize, c: usize) -> usize {
            (a ^ b ^ c) << 8 // false in AL, with nonzero upper bits
        }
        let old = ORIG_OTHER_VISIBLE.swap(echo as *const () as usize, Ordering::AcqRel);
        let got = unsafe { hook_other_visible(0x10, 0x200, 0x4000_0000_0000) };
        ORIG_OTHER_VISIBLE.store(old, Ordering::Release);
        assert_eq!(got, 0x0040_0000_0002_1000);
    }

    #[test]
    fn log_only_hooks_forward_back_slots_and_full_machine_result() {
        // `GAME_BASE` is 0 in tests, so `read_local_player` returns 0 and no game memory is read.
        unsafe extern "win64" fn fake_entity(out: usize, ped: usize, slot: u32) -> usize {
            assert_eq!((out, ped, slot), (0x1_0000, 0x2_0000, 10));
            0xFFFF_FFFF_8000_0001 // AL = 1, upper RAX deliberately nonzero
        }
        unsafe extern "win64" fn fake_guid(ped: usize, out: usize, slot: u32, flag: u32) -> usize {
            assert_eq!((ped, out, slot, flag), (0x2_0000, 0x1_0000, 9, 1));
            0xFFFF_FFFF_8000_0001
        }

        let old = ORIG_GET_WEAPON_ENTITY_IN_SLOT.swap(fake_entity as *const () as usize, Ordering::AcqRel);
        let got = unsafe { hook_native_get_weapon_entity_in_slot(0x1_0000, 0x2_0000, 10) };
        ORIG_GET_WEAPON_ENTITY_IN_SLOT.store(old, Ordering::Release);
        assert_eq!(got, 0xFFFF_FFFF_8000_0001);

        let old = ORIG_GET_WEAPON_GUID_IN_SLOT.swap(fake_guid as *const () as usize, Ordering::AcqRel);
        let got = unsafe { hook_native_get_weapon_guid_in_slot(0x2_0000, 0x1_0000, 9, 1) };
        ORIG_GET_WEAPON_GUID_IN_SLOT.store(old, Ordering::Release);
        assert_eq!(got, 0xFFFF_FFFF_8000_0001);
    }

    #[test]
    fn separate_log_windows() {
        let a = AtomicI64::new(0);
        let b = AtomicI64::new(0);
        assert!(due(&a, 100, 50));
        assert!(!due(&a, 149, 50));
        assert!(due(&b, 149, 50));
        assert!(due(&a, 150, 50));
    }

    #[test]
    fn no_overlap_with_freecam_or_weatherfix() {
        let ours: [(usize, usize); 8] = [
            (RVA_OTHER_VISIBLE, VISIBLE_LEN),
            (RVA_SLOT_TRACE, 5),
            (RVA_HAS_VISIBLE_SLUNG_WEAPON, REPLACE_HAS_VISIBLE_SLUNG_WEAPON_LEN),
            (RVA_POPULATE_VIS_SLOT_10, 5),
            (RVA_POPULATE_VIS_SLOT_9, 5),
            (RVA_NATIVE_SLOT_VISIBLE, REPLACE_NATIVE_SLOT_VISIBLE_LEN),
            (
                RVA_NATIVE_GET_WEAPON_ENTITY_IN_SLOT,
                REPLACE_NATIVE_GET_WEAPON_ENTITY_IN_SLOT_LEN,
            ),
            (
                RVA_NATIVE_GET_WEAPON_GUID_IN_SLOT,
                REPLACE_NATIVE_GET_WEAPON_GUID_IN_SLOT_LEN,
            ),
        ];
        let others: [(usize, usize); 17] = [
            // Freecam
            (0x00c6_cb20, 5),
            (0x0087_4e80, 7),
            (0x0044_f2b0, 5),
            (0x0221_1b40, 5),
            (0x0221_1be0, 7),
            (0x043a_1c30, 6),
            (0x0322_0cd3, 5),
            (0x0420_a142, 5),
            // WeatherFix
            (0x00b0_c9bd, 5),
            (0x0237_0f50, 16),
            // clothing-mod (clothing-mod/sites.rs)
            (0x027a_5c41, 8),
            (0x027a_5e5c, 8),
            (0x0279_1fe3, 8),
            (0x0279_1ff8, 8),
            (0x03ae_a300, 8),
            (0x035b_3d85, 8),
            (0x003b_13e7, 8),
        ];
        for (a_start, a_len) in ours {
            let a_end = a_start + a_len;
            for (b_start, b_len) in others {
                let b_end = b_start + b_len;
                assert!(
                    a_end <= b_start || b_end <= a_start,
                    "overlap between {a_start:#x}..{a_end:#x} and {b_start:#x}..{b_end:#x}"
                );
            }
        }
    }
}
