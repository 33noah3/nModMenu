#![allow(clashing_extern_declarations)]
//! Per-frame hold for the population density multipliers.
//!
//! The game resets the four `*_THIS_FRAME` vehicle/ped density globals in two
//! callbacks each frame (`0x2E26C50` -> `0x95C690` and `0x3922DD0` ->
//! `0x62F2A0`). ModMenu's ViceHook fiber only ticks 20-40 times per second, so
//! calling the native setters there cannot hold a target across every frame.
//!
//! Instead install two small entry detours on the reset helpers. Each hook runs
//! the original reset first, then overwrites the specific globals used for the
//! current switches. The patched sites are verifier-checked against build
//! 1.0.2.1 (PE timestamp 1794606036).

use std::{
    ffi::c_void,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
};

use crate::log;

// Game build 1.0.2.1 RVAs and verified code prologues.
const RVA_VEHICLE_RESET: usize = 0x095c690;
const VEHICLE_RESET_LEN: usize = 10;
const VEHICLE_RESET_VERIFY: [u8; VEHICLE_RESET_LEN] = [
    0x48, 0x83, 0xec, 0x38, // sub rsp, 0x38
    0xc5, 0xf8, 0x29, 0x74, 0x24, 0x20, // vmovaps [rsp+0x20], xmm6
];

const RVA_PED_RESET: usize = 0x062f2a0;
const PED_RESET_LEN: usize = 9;
const PED_RESET_VERIFY: [u8; PED_RESET_LEN] = [
    0x48, 0x83, 0xec, 0x28, // sub rsp, 0x28
    0xe8, 0x57, 0x00, 0x00, 0x00, // call 0x62f300
];
const RVA_PED_RESET_TARGET: usize = 0x062f300;

// Zero-density guards for generators that do not read a raw zero multiplier
// directly: 0x3110A40 clamps the traffic density level to a minimum of one and
// uses the fallback table built by 0x5572550 when density is near zero, and
// 0x4EA8400 is the ambient ped spawn probability product. Both prologues are
// position independent (pushes and stack allocation only), so they can be
// copied to a trampoline without relocating RIP-relative operands.
//
// Return values from static build 1.0.2.1 disassembly (PE timestamp 1794606036):
// * 0x3110A40 (entered via thunk 0x3110a30, which loads ecx/edx from a
//   two-int struct) is void: the `ret` at 0x311139c leaves eax holding a
//   scratch global flag byte (read at 0x311112a9), and the epilogue tail-jump
//   at 0x3111132a goes to the void helper 0x31113a0 (`ret` at 0x311117d1).
//   Skipping the whole update while TARGET_RANDOM is exactly 0.0f keeps the
//   clamp at 0x31110e61 and the fallback table from running; returning eax=0
//   from the skip is valid for this void callback.
// * 0x4EA8400 returns f32 in xmm0 (`vmovaps xmm0, xmm6` at 0x4ea84cf, `ret`
//   at 0x4ea84e1). Its callers at 0x4ea820f and 0x4ea8310 multiply the result
//   into the spawn weight and skip when it is <= 0.0 (e.g. `vucomiss` /
//   `jae` at 0x4ea7c16); the state index pointer arg is pre-checked to <= 0xf
//   in the caller (0x4ea8155) before the call, so skipping leaves a valid
//   index and returning 0.0f32 (`xorps xmm0, xmm0`) is a valid zero-weight skip.
const RVA_TRAFFIC_PLAN: usize = 0x03110a40;
const TRAFFIC_PLAN_VERIFY: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const RVA_PED_PROBABILITY: usize = 0x04ea8400;
const PED_PROBABILITY_VERIFY: [u8; 8] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x58];

// Live DWORDs written by the native setters and read by the population paths.
const RANDOM_DENSITY_RVA: usize = 0x0a4a7d14; // SET_RANDOM/SET_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME
const VEHICLE_EXTRA_DENSITY_RVA: usize = 0x0a4a7d18; // reset with random; read by 0x3110b65
const PARKED_DENSITY_RVA: usize = 0x0a4a7d20; // SET_PARKED_VEHICLE_DENSITY_MULTIPLIER_THIS_FRAME
const PED_BLOCK_RVA: usize = 0x06dd5880; // 8 floats reset by 0x62f310 every frame
// Slot 3 belongs to scenario NPCs. Leave it to the original per-frame reset.
const PED_SLOTS: [usize; 7] = [0, 1, 2, 4, 5, 6, 7];

const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_READWRITE: u32 = 0x04;
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_FREE: u32 = 0x10000;

const INACTIVE: u32 = u32::MAX;

static INSTALL_LOCK: Mutex<()> = Mutex::new(());
static INSTALLED: AtomicBool = AtomicBool::new(false);
static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEHICLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED: AtomicUsize = AtomicUsize::new(0);
static ORIG_TRAFFIC_PLAN: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_PROBABILITY: AtomicUsize = AtomicUsize::new(0);

static TARGET_RANDOM: AtomicU32 = AtomicU32::new(INACTIVE);
static TARGET_PARKED: AtomicU32 = AtomicU32::new(INACTIVE);
static TARGET_PED: AtomicU32 = AtomicU32::new(INACTIVE);

static VEHICLE_CALLS: AtomicU64 = AtomicU64::new(0);
static VEHICLE_APPLIED: AtomicU64 = AtomicU64::new(0);
static PED_CALLS: AtomicU64 = AtomicU64::new(0);
static PED_APPLIED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub installed: bool,
    pub vehicle_calls: u64,
    pub vehicle_applied: u64,
    pub ped_calls: u64,
    pub ped_applied: u64,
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

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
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
    fn VirtualProtect(
        address: *mut c_void,
        size: usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn FlushInstructionCache(process: *mut c_void, address: *const c_void, size: usize) -> i32;
    fn ReadProcessMemory(
        process: *mut c_void,
        source: *const c_void,
        dest: *mut c_void,
        len: usize,
        read: *mut usize,
    ) -> i32;
}

fn read_bytes(addr: usize, out: &mut [u8]) -> bool {
    let mut read = 0usize;
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            out.as_mut_ptr() as *mut c_void,
            out.len(),
            &mut read,
        ) != 0
            && read == out.len()
    }
}

/// Checks that both reset prologues are still the exact expected bytes.
/// This is a patch-site guard, not a build-version heuristic.
pub fn probe(base: usize, size: usize) -> Result<(), &'static str> {
    if base < 0x10000 {
        return Err("invalid game base");
    }
    for (rva, expected) in [
        (RVA_VEHICLE_RESET, &VEHICLE_RESET_VERIFY[..]),
        (RVA_PED_RESET, &PED_RESET_VERIFY[..]),
    ] {
        if size != 0 && rva.checked_add(expected.len()).is_none_or(|end| end > size) {
            return Err("density hook site outside image");
        }
        let mut seen = [0u8; 10];
        let Some(dst) = seen.get_mut(..expected.len()) else {
            return Err("invalid verify length");
        };
        if !read_bytes(base + rva, dst) {
            return Err("density hook site unreadable");
        }
        if dst != expected {
            let seen = dst.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let want = expected
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            log(format!(
                "world density probe mismatch rva=0x{rva:x} seen={seen} expected={want}"
            ));
            return Err("density hook site bytes mismatch");
        }
    }
    Ok(())
}

fn rel32(from_end: usize, to: usize) -> Option<[u8; 4]> {
    let diff = to as i64 - from_end as i64;
    i32::try_from(diff).ok().map(i32::to_le_bytes)
}

/// `jmp qword ptr [rip+0]` followed by the absolute target. Does not touch
/// registers or flags.
fn abs_jmp(to: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(14);
    out.extend([0xff, 0x25, 0x00, 0x00, 0x00, 0x00]);
    out.extend((to as u64).to_le_bytes());
    out
}

// Zero-density relay stub layout (offsets in bytes). The non-zero path
// restores rax and flags and tail-jumps to the trampoline without touching
// the stack, so the copied game prologue sees the original call untouched.
const GUARD_STUB_LEN: usize = 48;
const GUARD_STUB_CHECK_SLOT: usize = 32;
const GUARD_STUB_TRAMP_SLOT: usize = 40;

/// Builds the hand-written relay stub for the two zero-density guards:
///
/// ```text
/// 00: 50                   push rax
/// 01: 9c                   pushfq
/// 02: 48 8b 05 17 00 00 00 mov rax, [rip+0x17]   ; check pointer at 0x20
/// 09: 83 38 00             cmp dword ptr [rax], 0 ; AtomicU32 f32 bits == 0.0
/// 0c: 75 0a                jne 0x18
/// 0e: 48 83 c4 10          add rsp, 0x10
/// 12: 31 c0                xor eax, eax
/// 14: 0f 57 c0             xorps xmm0, xmm0
/// 17: c3                   ret                     ; skip: return 0 / 0.0
/// 18: 9d                   popfq
/// 19: 58                   pop rax
/// 1a: ff 25 08 00 00 00    jmp qword ptr [rip+0x08] ; trampoline pointer at 0x28
/// 20: u64 absolute address of TARGET_RANDOM or TARGET_PED
/// 28: u64 absolute address of the copied-prologue trampoline
/// ```
///
/// The dword compare matches `AtomicU32` (f32 bits): `INACTIVE` is nonzero and
/// only an exact 0.0 value takes the skip path.
fn density_guard_stub(check: usize, trampoline: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(GUARD_STUB_LEN);
    out.extend_from_slice(&[0x50, 0x9c]);
    out.extend_from_slice(&[0x48, 0x8b, 0x05]);
    let check_disp = (GUARD_STUB_CHECK_SLOT as i32 - 9).to_le_bytes();
    out.extend_from_slice(&check_disp);
    out.extend_from_slice(&[
        0x83, 0x38, 0x00, // cmp dword ptr [rax], 0
        0x75, 0x0a, // jne nonzero
        0x48, 0x83, 0xc4, 0x10, // add rsp, 0x10
        0x31, 0xc0, // xor eax, eax
        0x0f, 0x57, 0xc0, // xorps xmm0, xmm0
        0xc3, // ret
        0x9d, 0x58, // popfq; pop rax
        0xff, 0x25, // jmp qword ptr [rip+disp32]
    ]);
    let tramp_disp = (GUARD_STUB_TRAMP_SLOT as i32 - 32).to_le_bytes();
    out.extend_from_slice(&tramp_disp);
    debug_assert_eq!(out.len(), GUARD_STUB_CHECK_SLOT);
    out.extend_from_slice(&(check as u64).to_le_bytes());
    debug_assert_eq!(out.len(), GUARD_STUB_TRAMP_SLOT);
    out.extend_from_slice(&(trampoline as u64).to_le_bytes());
    debug_assert_eq!(out.len(), GUARD_STUB_LEN);
    out
}

struct Arena {
    base: *mut u8,
    offset: usize,
    cap: usize,
}

impl Arena {
    fn alloc(&mut self, len: usize) -> Result<usize, &'static str> {
        let aligned = (self.offset + 15) & !15;
        if aligned + len > self.cap {
            return Err("density trampoline arena full");
        }
        self.offset = aligned + len;
        Ok(self.base as usize + aligned)
    }
}

fn alloc_near_page(near_base: usize, image_size: usize) -> Option<*mut u8> {
    const GRANULARITY: usize = 0x10000;
    const MAX_DIST: usize = 0x7000_0000;

    let try_range = |start: usize, end: usize| -> Option<*mut u8> {
        let mut cur = (start + GRANULARITY - 1) & !(GRANULARITY - 1);
        while cur < end {
            let mut mbi: MemoryBasicInformation = unsafe { std::mem::zeroed() };
            let got = unsafe {
                VirtualQuery(
                    cur as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MemoryBasicInformation>(),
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

fn write_code(addr: usize, bytes: &[u8]) {
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len());
    }
}

fn patch_bytes(site: usize, expected: &[u8], replacement: &[u8]) -> Result<(), &'static str> {
    if expected.len() != replacement.len() {
        return Err("invalid patch lengths");
    }
    let mut seen = [0u8; 10];
    let dst = seen
        .get_mut(..expected.len())
        .ok_or("invalid patch length")?;
    if !read_bytes(site, dst) {
        return Err("patch site unreadable");
    }
    if dst != expected {
        return Err("patch site bytes changed");
    }
    let mut old = 0u32;
    if unsafe {
        VirtualProtect(
            site as *mut c_void,
            replacement.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        )
    } == 0
    {
        return Err("VirtualProtect(RWX) failed");
    }
    write_code(site, replacement);
    unsafe {
        FlushInstructionCache(
            GetCurrentProcess(),
            site as *const c_void,
            replacement.len(),
        );
    }
    let mut ignored = 0u32;
    let _ = unsafe {
        VirtualProtect(
            site as *mut c_void,
            replacement.len(),
            old,
            &mut ignored,
        )
    };
    Ok(())
}

fn restore_site(site: usize, original: &[u8]) {
    let mut old = 0u32;
    if unsafe {
        VirtualProtect(
            site as *mut c_void,
            original.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        )
    } == 0
    {
        return;
    }
    write_code(site, original);
    unsafe {
        FlushInstructionCache(GetCurrentProcess(), site as *const c_void, original.len());
    }
    let mut ignored = 0u32;
    let _ = unsafe {
        VirtualProtect(
            site as *mut c_void,
            original.len(),
            old,
            &mut ignored,
        )
    };
}

#[inline]
fn store_f32(addr: usize, bits: u32) {
    unsafe {
        (addr as *mut u32).write_volatile(bits);
    }
}

fn apply_ped(base: usize) -> bool {
    let ped = TARGET_PED.load(Ordering::Acquire);
    if ped == INACTIVE {
        return false;
    }
    for slot in PED_SLOTS {
        store_f32(base + PED_BLOCK_RVA + slot * 4, ped);
    }
    true
}

unsafe extern "win64" fn hook_vehicle_reset() {
    let orig = ORIG_VEHICLE.load(Ordering::Acquire);
    if orig != 0 {
        let func: unsafe extern "win64" fn() = unsafe { std::mem::transmute(orig) };
        unsafe { func() };
    }
    VEHICLE_CALLS.fetch_add(1, Ordering::Relaxed);
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let mut applied = false;
    let random = TARGET_RANDOM.load(Ordering::Acquire);
    if random != INACTIVE {
        store_f32(base + RANDOM_DENSITY_RVA, random);
        // The vehicle reset also clears a second random/traffic multiplier;
        // leaving it at 1.0 kept vehicle generators spawning at Traffic 0.
        store_f32(base + VEHICLE_EXTRA_DENSITY_RVA, random);
        applied = true;
    }
    let parked = TARGET_PARKED.load(Ordering::Acquire);
    if parked != INACTIVE {
        store_f32(base + PARKED_DENSITY_RVA, parked);
        applied = true;
    }
    if applied {
        VEHICLE_APPLIED.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe extern "win64" fn hook_ped_reset() {
    let orig = ORIG_PED.load(Ordering::Acquire);
    if orig != 0 {
        let func: unsafe extern "win64" fn() = unsafe { std::mem::transmute(orig) };
        unsafe { func() };
    }
    PED_CALLS.fetch_add(1, Ordering::Relaxed);
    let base = GAME_BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    if apply_ped(base) {
        PED_APPLIED.fetch_add(1, Ordering::Relaxed);
    }
}

// Only zero overrides the game. Nonzero legacy slider positions are released.
fn resolve_targets(traffic: usize, people: usize) -> (u32, u32, u32) {
    let target = |value| if value == 0 { 0 } else { INACTIVE };
    (target(traffic), target(traffic), target(people))
}

pub fn set_targets(traffic: usize, people: usize) {
    let (random_value, parked_value, ped_value) = resolve_targets(traffic, people);
    TARGET_RANDOM.store(random_value, Ordering::Release);
    TARGET_PARKED.store(parked_value, Ordering::Release);
    TARGET_PED.store(ped_value, Ordering::Release);
}

pub fn clear_targets() {
    TARGET_RANDOM.store(INACTIVE, Ordering::Release);
    TARGET_PARKED.store(INACTIVE, Ordering::Release);
    TARGET_PED.store(INACTIVE, Ordering::Release);
}

/// Applies the current active targets once without waiting for the next frame.
/// Used when a switch changes so the immediate readback is already consistent.
pub fn apply_now(base: usize) {
    if base == 0 {
        return;
    }
    let random = TARGET_RANDOM.load(Ordering::Acquire);
    if random != INACTIVE {
        store_f32(base + RANDOM_DENSITY_RVA, random);
        store_f32(base + VEHICLE_EXTRA_DENSITY_RVA, random);
    }
    let parked = TARGET_PARKED.load(Ordering::Acquire);
    if parked != INACTIVE {
        store_f32(base + PARKED_DENSITY_RVA, parked);
    }
    apply_ped(base);
}

pub fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

pub fn stats() -> Stats {
    Stats {
        installed: installed(),
        vehicle_calls: VEHICLE_CALLS.load(Ordering::Relaxed),
        vehicle_applied: VEHICLE_APPLIED.load(Ordering::Relaxed),
        ped_calls: PED_CALLS.load(Ordering::Relaxed),
        ped_applied: PED_APPLIED.load(Ordering::Relaxed),
    }
}

/// Installs both reset hooks. Safe to call repeatedly; only the first call
/// patches game code.
pub fn install(base: usize, size: usize) -> Result<(), &'static str> {
    let _guard = INSTALL_LOCK.lock().unwrap();
    if INSTALLED.load(Ordering::Acquire) {
        return Ok(());
    }
    probe(base, size)?;
    let page = alloc_near_page(base, size.max(0x1000))
        .ok_or("failed to allocate trampoline page near image")?;
    let mut arena = Arena {
        base: page,
        offset: 0,
        cap: 0x1000,
    };

    let relay_vehicle = arena.alloc(14)?;
    write_code(relay_vehicle, &abs_jmp(hook_vehicle_reset as *const () as usize));
    let relay_ped = arena.alloc(14)?;
    write_code(relay_ped, &abs_jmp(hook_ped_reset as *const () as usize));

    let mut plan_relay = 0usize;
    let mut plan_tramp = 0usize;
    let mut seen = [0u8; 8];
    if read_bytes(base + RVA_TRAFFIC_PLAN, &mut seen) && seen == TRAFFIC_PLAN_VERIFY {
        plan_tramp = arena.alloc(8 + 14)?;
        let mut bytes = Vec::with_capacity(8 + 14);
        bytes.extend_from_slice(&TRAFFIC_PLAN_VERIFY);
        bytes.extend(abs_jmp(base + RVA_TRAFFIC_PLAN + 8));
        write_code(plan_tramp, &bytes);
        plan_relay = arena.alloc(GUARD_STUB_LEN)?;
        let check = std::ptr::addr_of!(TARGET_RANDOM) as usize;
        write_code(plan_relay, &density_guard_stub(check, plan_tramp));
    } else {
        log("world density guard skipped rva=0x3110a40 signature mismatch");
    }
    let mut probability_relay = 0usize;
    let mut probability_tramp = 0usize;
    let mut seen = [0u8; 8];
    if read_bytes(base + RVA_PED_PROBABILITY, &mut seen) && seen == PED_PROBABILITY_VERIFY {
        probability_tramp = arena.alloc(8 + 14)?;
        let mut bytes = Vec::with_capacity(8 + 14);
        bytes.extend_from_slice(&PED_PROBABILITY_VERIFY);
        bytes.extend(abs_jmp(base + RVA_PED_PROBABILITY + 8));
        write_code(probability_tramp, &bytes);
        probability_relay = arena.alloc(GUARD_STUB_LEN)?;
        let check = std::ptr::addr_of!(TARGET_PED) as usize;
        write_code(
            probability_relay,
            &density_guard_stub(check, probability_tramp),
        );
    } else {
        log("world density guard skipped rva=0x4ea8400 signature mismatch");
    }

    // Vehicle trampoline: run the original 10-byte prologue, then resume.
    let vehicle_tramp = arena.alloc(VEHICLE_RESET_LEN + 14)?;
    let mut vehicle_bytes = Vec::with_capacity(VEHICLE_RESET_LEN + 14);
    vehicle_bytes.extend_from_slice(&VEHICLE_RESET_VERIFY);
    vehicle_bytes.extend(abs_jmp(base + RVA_VEHICLE_RESET + VEHICLE_RESET_LEN));
    write_code(vehicle_tramp, &vehicle_bytes);

    // Ped trampoline: rebuild `sub rsp, 0x28` + relocated `call 0x62f300`,
    // then resume at `0x62f2a9`.
    let ped_tramp = arena.alloc(4 + 5 + 14)?;
    let mut ped_bytes = Vec::with_capacity(4 + 5 + 14);
    ped_bytes.extend_from_slice(&PED_RESET_VERIFY[..4]);
    let call_from_end = ped_tramp + 4 + 5;
    let call_rel = rel32(call_from_end, base + RVA_PED_RESET_TARGET)
        .ok_or("ped reset trampoline call out of range")?;
    ped_bytes.push(0xe8);
    ped_bytes.extend_from_slice(&call_rel);
    ped_bytes.extend(abs_jmp(base + RVA_PED_RESET + PED_RESET_LEN));
    write_code(ped_tramp, &ped_bytes);

    let mut old = 0u32;
    if unsafe { VirtualProtect(page as *mut c_void, 0x1000, PAGE_EXECUTE_READ, &mut old) } == 0 {
        return Err("VirtualProtect(RX) on trampoline page failed");
    }
    unsafe {
        FlushInstructionCache(GetCurrentProcess(), page as *const c_void, arena.offset);
    }

    GAME_BASE.store(base, Ordering::Release);
    ORIG_VEHICLE.store(vehicle_tramp, Ordering::Release);
    ORIG_PED.store(ped_tramp, Ordering::Release);
    ORIG_TRAFFIC_PLAN.store(plan_tramp, Ordering::Release);
    ORIG_PED_PROBABILITY.store(probability_tramp, Ordering::Release);

    let mut vehicle_patch = [0x90u8; VEHICLE_RESET_LEN];
    vehicle_patch[0] = 0xe9;
    let vehicle_rel = rel32(base + RVA_VEHICLE_RESET + 5, relay_vehicle)
        .ok_or("vehicle relay out of rel32 range")?;
    vehicle_patch[1..5].copy_from_slice(&vehicle_rel);

    let mut ped_patch = [0x90u8; PED_RESET_LEN];
    ped_patch[0] = 0xe9;
    let ped_rel = rel32(base + RVA_PED_RESET + 5, relay_ped)
        .ok_or("ped relay out of rel32 range")?;
    ped_patch[1..5].copy_from_slice(&ped_rel);

    if let Err(e) = patch_bytes(
        base + RVA_VEHICLE_RESET,
        &VEHICLE_RESET_VERIFY,
        &vehicle_patch,
    ) {
        GAME_BASE.store(0, Ordering::Release);
        ORIG_VEHICLE.store(0, Ordering::Release);
        ORIG_PED.store(0, Ordering::Release);
        return Err(e);
    }
    if let Err(e) = patch_bytes(base + RVA_PED_RESET, &PED_RESET_VERIFY, &ped_patch) {
        restore_site(base + RVA_VEHICLE_RESET, &VEHICLE_RESET_VERIFY);
        GAME_BASE.store(0, Ordering::Release);
        ORIG_VEHICLE.store(0, Ordering::Release);
        ORIG_PED.store(0, Ordering::Release);
        return Err(e);
    }
    let mut plan_patched = false;
    let mut probability_patched = false;
    if plan_relay != 0
        && let Some(rel) = rel32(base + RVA_TRAFFIC_PLAN + 5, plan_relay)
    {
        let mut patch = [0x90u8; 8];
        patch[0] = 0xe9;
        patch[1..5].copy_from_slice(&rel);
        match patch_bytes(base + RVA_TRAFFIC_PLAN, &TRAFFIC_PLAN_VERIFY, &patch) {
            Ok(_) => plan_patched = true,
            Err(e) => {
                log(format!("world density guard patch failed rva=0x3110a40: {e}"));
                ORIG_TRAFFIC_PLAN.store(0, Ordering::Release);
            }
        }
    }
    if probability_relay != 0
        && let Some(rel) = rel32(base + RVA_PED_PROBABILITY + 5, probability_relay)
    {
        let mut patch = [0x90u8; 8];
        patch[0] = 0xe9;
        patch[1..5].copy_from_slice(&rel);
        match patch_bytes(base + RVA_PED_PROBABILITY, &PED_PROBABILITY_VERIFY, &patch) {
            Ok(_) => probability_patched = true,
            Err(e) => {
                log(format!("world density guard patch failed rva=0x4ea8400: {e}"));
                ORIG_PED_PROBABILITY.store(0, Ordering::Release);
            }
        }
    }
    log(format!(
        "world density guards traffic_plan={} ped_probability={}",
        if plan_patched { "installed" } else { "skipped" },
        if probability_patched { "installed" } else { "skipped" }
    ));
    INSTALLED.store(true, Ordering::Release);
    Ok(())
}

/// Restores both patched prologues so unloading leaves the image byte-exact.
pub fn uninstall() {
    let _guard = INSTALL_LOCK.lock().unwrap();
    clear_targets();
    let base = GAME_BASE.swap(0, Ordering::AcqRel);
    if base != 0 {
        if INSTALLED.swap(false, Ordering::AcqRel) {
            restore_site(base + RVA_VEHICLE_RESET, &VEHICLE_RESET_VERIFY);
            restore_site(base + RVA_PED_RESET, &PED_RESET_VERIFY);
            if ORIG_TRAFFIC_PLAN.swap(0, Ordering::AcqRel) != 0 {
                restore_site(base + RVA_TRAFFIC_PLAN, &TRAFFIC_PLAN_VERIFY);
            }
            if ORIG_PED_PROBABILITY.swap(0, Ordering::AcqRel) != 0 {
                restore_site(base + RVA_PED_PROBABILITY, &PED_PROBABILITY_VERIFY);
            }
        }
    } else {
        INSTALLED.store(false, Ordering::Release);
    }
    ORIG_VEHICLE.store(0, Ordering::Release);
    ORIG_PED.store(0, Ordering::Release);
    ORIG_TRAFFIC_PLAN.store(0, Ordering::Release);
    ORIG_PED_PROBABILITY.store(0, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_release_or_zero_all_related_targets() {
        assert_eq!(resolve_targets(0, 0), (0, 0, 0));
        for on in 1..=4 {
            assert_eq!(resolve_targets(on, on), (INACTIVE, INACTIVE, INACTIVE));
            assert_eq!(resolve_targets(0, on), (0, 0, INACTIVE));
            assert_eq!(resolve_targets(on, 0), (INACTIVE, INACTIVE, 0));
        }
    }

    #[test]
    fn abs_jmp_is_rip_indirect_without_clobbering_registers() {
        let target = 0x1122_3344_5566_7788usize;
        let bytes = abs_jmp(target);
        assert_eq!(&bytes[..6], &[0xff, 0x25, 0, 0, 0, 0]);
        assert_eq!(u64::from_le_bytes(bytes[6..14].try_into().unwrap()), target as u64);
    }

    #[test]
    fn population_leaves_scenario_slot_to_game_reset() {
        assert!(!PED_SLOTS.contains(&3));
        assert!(PED_SLOTS.contains(&5));
    }

    #[test]
    fn guard_stub_bytes_are_exact_and_rip_relative_slots_are_fixed() {
        let check = 0x1122_3344_5566_7788u64;
        let trampoline = 0x99aa_bbcc_ddee_ff00u64;
        let stub = density_guard_stub(check as usize, trampoline as usize);
        let mut want = vec![
            0x50, 0x9c, // push rax; pushfq
            0x48, 0x8b, 0x05, 0x17, 0x00, 0x00, 0x00, // mov rax, [rip+0x17]
            0x83, 0x38, 0x00, // cmp dword ptr [rax], 0
            0x75, 0x0a, // jne nonzero (0x18)
            0x48, 0x83, 0xc4, 0x10, // add rsp, 0x10
            0x31, 0xc0, // xor eax, eax
            0x0f, 0x57, 0xc0, // xorps xmm0, xmm0
            0xc3, // ret
            0x9d, 0x58, // popfq; pop rax
            0xff, 0x25, 0x08, 0x00, 0x00, 0x00, // jmp qword ptr [rip+0x08]
        ];
        want.extend_from_slice(&check.to_le_bytes());
        want.extend_from_slice(&trampoline.to_le_bytes());
        assert_eq!(stub.len(), GUARD_STUB_LEN);
        assert_eq!(stub, want);
    }

    #[test]
    fn rel32_encodes_forward_and_backward_offsets() {
        assert_eq!(rel32(0x2000, 0x2010), Some(0x10i32.to_le_bytes()));
        assert_eq!(rel32(0x2000, 0x1ff0), Some((-0x10i32).to_le_bytes()));
        assert_eq!(rel32(0x2000, 0x2000 + 0x9000_0000), None);
    }
}
