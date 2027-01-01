use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::camera;
use super::config;
use super::input::{self, FREECAM_ACTIVE};
use super::win32::{
    CloseHandle, CreateToolhelp32Snapshot, FlushInstructionCache, GetCurrentProcess, GetLastError,
    INVALID_HANDLE_VALUE, MEM_COMMIT, MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION,
    MODULEENTRY32W, Module32FirstW, Module32NextW, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
    PAGE_READWRITE, ReadProcessMemory, TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32, VirtualAlloc,
    VirtualProtect, VirtualQuery,
};

/// Minimum PE `SizeOfImage` used by WeatherFix.dll to identify `game_scarlett_master.exe`.
const MIN_GAME_IMAGE_SIZE: u32 = 0x0abc_e3a0;

// ---------------------------------------------------------------------------
// Verified RVAs and original bytes for retail build 1.0.2.1 (preferred base 0x140000000)
// ---------------------------------------------------------------------------

/// Single call site to `camInterface::UpdateCachedFrame(rcx = local_camFrame)` inside
/// `camInterface::Update()` (`0x00c6c630`). Overriding `rcx` here updates `ms_CachedFrame`
/// (`0x0a02cf40`), keeping the Hair Manager (`g_HairSimCamPos` `0x07c17890`), audio listener,
/// and `grcViewport` (`g_frame_viewports_q`) completely synchronized without touching
/// `camGameplayDirector` or colliding with larp's FOV hook at `0x04a24896`.
const RVA_UPDATE_CACHED_FRAME_SITE: usize = 0x00c6_cb20;
const RVA_UPDATE_CACHED_FRAME_TARGET: usize = 0x00f5_1cb0;
const VERIFY_UPDATE_CACHED_FRAME_SITE: [u8; 5] = [0xE8, 0x8B, 0x51, 0x2E, 0x00];

/// `grcViewport::FromCamFrame(rcx = viewport, rdx = camFrame)` entry hook.
/// Used for two purposes without colliding with larp's call-site FOV hook at `0x04a24896`:
/// - When `HairFix = false`, applies the freecam transform directly to the viewport copy.
/// - When `HairFix = true` and `Fov > 0`, re-applies the configured FOV after larp's `fov.rs`.
const RVA_VIEWPORT_FROM_FRAME: usize = 0x0087_4e80;
const VERIFY_VIEWPORT_FROM_FRAME: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, // push r15, r14, rsi, rdi, rbx (7 bytes replaced)
    0x48, 0x81, 0xEC, 0x90, 0x01, 0x00, 0x00, // sub rsp, 0x190
];
const REPLACE_VIEWPORT_FROM_FRAME_LEN: usize = 7;

/// `camCinematicDirector::IsIdleCamActive(rcx = cin_dir) -> bool`
/// Returning `0` while freecam is on blocks all 5 callers (including `0x0044f270` which
/// sets the cinematic idle-camera activation bit and letterbox bars).
const RVA_IS_IDLE_CAM: usize = 0x0044_f2b0;
const VERIFY_IS_IDLE_CAM: [u8; 12] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, // push rsi; sub rsp, 0x20 (5 bytes replaced)
    0x48, 0x8B, 0x81, 0x80, 0x02, 0x00, 0x00, // mov rax, [rcx + 0x280]
];
const REPLACE_IS_IDLE_CAM_LEN: usize = 5;

/// Idle-camera timer globals refreshed every tick while freecam is active so the idle
/// timer starts fresh when freecam turns off.
const RVA_CAM_GAMEPLAY_DIRECTOR: usize = 0x099f_ece8;
const OFF_GAMEPLAY_DIR_LAST_INPUT_MS: usize = 0x0a74;
const RVA_CAM_TIME_MS: usize = 0x0a95_8358;
const RVA_LAST_CTRL_INPUT_MS: usize = 0x0ab7_b0e4;
const RVA_LAST_ACTIVITY_MS: usize = 0x09ae_a458;
const RVA_GET_TIME_MS: usize = 0x04e4_ba80;
const VERIFY_GET_TIME_MS: [u8; 9] = [0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00];

/// `GetCurrentGamepadReading(rcx=dev, rdx=out_reading)`
const RVA_PAD_GET_CUR: usize = 0x0221_1b40;
const VERIFY_PAD_GET_CUR: [u8; 9] = [
    0x41, 0x56, 0x56, 0x57, 0x53, // push r14, rsi, rdi, rbx (5 bytes replaced)
    0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
];
const REPLACE_PAD_GET_CUR_LEN: usize = 5;

/// `GetNextGamepadReading(rcx=dev, rdx=out_reading, r8=prev_reading)`
const RVA_PAD_GET_NEXT: usize = 0x0221_1be0;
const VERIFY_PAD_GET_NEXT: [u8; 11] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, // push r15, r14, rsi, rdi, rbx (7 bytes replaced)
    0x48, 0x83, 0xEC, 0x30, // sub rsp, 0x30
];
const REPLACE_PAD_GET_NEXT_LEN: usize = 7;

/// `UpdateKeyboardState()` — updates 256-byte held key array at `0x09ab19e8` and double-buffer at `0x09ab17e8`.
const RVA_KBD_UPDATE: usize = 0x043a_1c30;
const VERIFY_KBD_UPDATE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, // push r15, r14, r13 (6 bytes replaced)
    0x41, 0x54, 0x56, 0x57, 0x55, 0x53, // push r12, rsi, rdi, rbp, rbx
    0x48, 0x81, 0xEC, 0x48, 0x0C, 0x00, 0x00, // sub rsp, 0xc48
];
const REPLACE_KBD_UPDATE_LEN: usize = 6;
const RVA_KBD_BUF_CUR: usize = 0x09ab_19e8; // 0x100 bytes
const RVA_KBD_BUF_DBL: usize = 0x09ab_17e8; // 0x200 bytes (2 x 0x100)

/// `look_pull(rcx=LookInputBlock, rdx=flag)` — both larp & VODKA hook its entry (`0x00e4e3d0`);
/// redirecting its only two call sites avoids colliding with their entry hooks.
const RVA_LOOK_PULL: usize = 0x00e4_e3d0;
const RVA_LOOK_PULL_SITE_1: usize = 0x0322_0cd3;
const VERIFY_LOOK_PULL_SITE_1: [u8; 5] = [0xE8, 0xF8, 0xD6, 0xC2, 0xFD];
const RVA_LOOK_PULL_SITE_2: usize = 0x0420_a142;
const VERIFY_LOOK_PULL_SITE_2: [u8; 5] = [0xE8, 0x89, 0x42, 0xC4, 0xFC];

static GAME_BASE: AtomicUsize = AtomicUsize::new(0);
static GET_TIME_MS_VERIFIED: AtomicBool = AtomicBool::new(false);
static ORIG_IS_IDLE_CAM: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAD_GET_CUR: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAD_GET_NEXT: AtomicUsize = AtomicUsize::new(0);
static ORIG_KBD_UPDATE: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
struct Regs {
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rdx: u64,
    rcx: u64,
    rax: u64,
    flags: u64,
    ret: u64,
}

#[derive(Clone, Copy)]
pub struct GameModule {
    pub base: usize,
    pub size_of_image: u32,
    pub timestamp: u32,
}

fn ptr_ok(p: usize) -> bool {
    p >= 0x1_0000 && (p >> 47) == 0 && (p & 3) == 0
}

/// Safely reads memory from the current process via `ReadProcessMemory` to avoid AVs.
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
    if e_lfanew < 0x40 || e_lfanew > 0x1000 {
        return None;
    }
    let mut nt = [0u8; 0x60];
    if !safe_read(base + e_lfanew, &mut nt) {
        return None;
    }
    // Signature "PE\0\0", Machine AMD64 (0x8664), OptionalHeader Magic PE32+ (0x020B)
    if &nt[0..4] != b"PE\0\0" {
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

/// Scans loaded modules in the current process for `game_scarlett_master.exe`.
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

/// Allocates a single 4 KiB RW page within +/- 1.75 GiB of `near_base` for `rel32` jumps.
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

    // Try above the image first, then below.
    let above_start = near_base.saturating_add(image_size);
    let above_end = near_base.saturating_add(MAX_DIST);
    if let Some(p) = try_range(above_start, above_end) {
        return Some(p);
    }
    let below_start = near_base.saturating_sub(MAX_DIST).max(0x1000_0000);
    let below_end = near_base.saturating_sub(GRANULARITY);
    try_range(below_start, below_end)
}

/// Decides whether the camera call site may be hooked and where our thunk must resume.
/// Accepts the original `E8 rel32` or a foreign `E8 rel32` (launcher trampoline) whose target
/// lies outside the game image and is executable. Returns the decoded call target.
fn decide_cam_site(
    bytes: &[u8; 5],
    site: usize,
    image: std::ops::Range<usize>,
    is_exec: impl Fn(usize) -> bool,
) -> Result<usize, String> {
    if bytes[0] != 0xE8 {
        return Err("not a rel32 call".into());
    }
    let rel = i32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
    let target = (site as i64 + 5 + rel as i64) as usize;
    if *bytes == VERIFY_UPDATE_CACHED_FRAME_SITE {
        return Ok(target);
    }
    foreign_target(target, image, is_exec)
}

/// Where another component's hook at the start of a function jumps to (`E9 rel32`).
fn decide_entry_jump(
    bytes: &[u8],
    site: usize,
    image: std::ops::Range<usize>,
    is_exec: impl Fn(usize) -> bool,
) -> Result<usize, String> {
    let &[0xE9, a, b, c, d, ..] = bytes else {
        return Err("not a rel32 jump".into());
    };
    let target = (site as i64 + 5 + i32::from_le_bytes([a, b, c, d]) as i64) as usize;
    foreign_target(target, image, is_exec)
}

fn foreign_target(
    target: usize,
    image: std::ops::Range<usize>,
    is_exec: impl Fn(usize) -> bool,
) -> Result<usize, String> {
    if image.contains(&target) {
        return Err(format!("foreign call target {target:#x} lies inside the game image"));
    }
    if !is_exec(target) {
        return Err(format!("foreign call target {target:#x} is not committed executable memory"));
    }
    Ok(target)
}

/// True if `addr` is in committed, executable, non-guard, accessible memory.
fn is_exec_memory(addr: usize) -> bool {
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let got = unsafe {
        VirtualQuery(addr as *const c_void, &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>())
    };
    got != 0 && prot_is_exec(mbi.State, mbi.Protect)
}

fn prot_is_exec(state: u32, protect: u32) -> bool {
    const PAGE_NOACCESS: u32 = 0x01;
    const PAGE_GUARD: u32 = 0x100;
    const EXEC_MASK: u32 = 0x10 | 0x20 | 0x40 | 0x80;
    state == MEM_COMMIT && protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && protect & EXEC_MASK != 0
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4], String> {
    let diff = to as i64 - from_end as i64;
    i32::try_from(diff)
        .map(i32::to_le_bytes)
        .map_err(|_| format!("rel32 out of range: from {from_end:#x} to {to:#x}"))
}

/// Emits a `before`-callback thunk that preserves flags, volatile GPRs, and XMM0..5
/// with strict 16-byte Win64 stack alignment, runs `before(&Regs)`, restores everything,
/// executes `replaced` bytes (empty for call-site redirects), and jumps to `resume`.
fn emit_before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = Vec::with_capacity(140);
    // pushfq; push rax, rcx, rdx, r8, r9, r10, r11
    c.extend([0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53]);
    // sub rsp, 0x88 (0x20 shadow + 6*0x10 xmm + 0x08 alignment)
    c.extend([0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00]);
    for x in 0..6u8 {
        // movdqu [rsp + 0x20 + 0x10*x], xmmN
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | (x << 3), 0x24, 0x20 + 0x10 * x]);
    }
    // lea rcx, [rsp + 0x88] (&Regs)
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0x00, 0x00, 0x00]);
    // mov rax, imm64(before); call rax
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]);
    for x in 0..6u8 {
        // movdqu xmmN, [rsp + 0x20 + 0x10*x]
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | (x << 3), 0x24, 0x20 + 0x10 * x]);
    }
    // add rsp, 0x88
    c.extend([0x48, 0x81, 0xC4, 0x88, 0x00, 0x00, 0x00]);
    // pop r11, r10, r9, r8, rdx, rcx, rax; popfq
    c.extend([0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
    // original replaced prologue bytes (none for call-site redirects)
    c.extend_from_slice(replaced);
    // jmp qword ptr [rip + 0]; dq resume
    c.extend([0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
    c.extend((resume as u64).to_le_bytes());
    c
}

/// Emits `[prefix_bytes...] jmp qword ptr [rip+0]; dq target`.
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

/// Verifies `expected` at `addr` and patches the first `patch.len()` bytes (<= 8)
/// using a single 8-byte volatile store under `VirtualProtect(RWX)`.
unsafe fn verify_and_patch(name: &str, addr: usize, expected: &[u8], patch: &[u8]) -> Result<(), String> {
    assert!(patch.len() <= 8 && patch.len() <= expected.len());
    let mut actual = vec![0u8; expected.len().max(8)];
    if !safe_read(addr, &mut actual) {
        return Err(format!("{name}: failed to read bytes at {addr:#x}"));
    }
    if &actual[..expected.len()] != expected {
        return Err(format!(
            "{name}: byte mismatch at {addr:#x} (expected [{}], found [{}])",
            hex_bytes(expected),
            hex_bytes(&actual[..expected.len()])
        ));
    }
    let mut qword_bytes = [0u8; 8];
    qword_bytes.copy_from_slice(&actual[..8]);
    qword_bytes[..patch.len()].copy_from_slice(patch);
    let patched_u64 = u64::from_le_bytes(qword_bytes);

    let mut old_prot = 0u32;
    if unsafe { VirtualProtect(addr as *mut c_void, 8, PAGE_EXECUTE_READWRITE, &mut old_prot) } == 0 {
        return Err(format!("{name}: VirtualProtect(RWX) failed (err={})", unsafe { GetLastError() }));
    }
    unsafe {
        (addr as *mut u64).write_unaligned(patched_u64);
        let mut tmp = 0u32;
        VirtualProtect(addr as *mut c_void, 8, old_prot, &mut tmp);
        FlushInstructionCache(GetCurrentProcess(), addr as *const c_void, 8);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Hook callbacks
// ---------------------------------------------------------------------------

/// Refreshes the game's idle-camera timestamps while freecam is active so the idle
/// timer does not expire during freecam and starts fresh when freecam turns off.
unsafe fn refresh_idle_timers(base: usize) {
    if base == 0 {
        return;
    }
    unsafe {
        let cam_time_ms = ((base + RVA_CAM_TIME_MS) as *const u32).read_volatile();
        let gameplay_dir = ((base + RVA_CAM_GAMEPLAY_DIRECTOR) as *const usize).read_volatile();
        if ptr_ok(gameplay_dir) {
            ((gameplay_dir + OFF_GAMEPLAY_DIR_LAST_INPUT_MS) as *mut u32).write_volatile(cam_time_ms);
        }
        if GET_TIME_MS_VERIFIED.load(Ordering::Acquire) {
            let get_time_ms: unsafe extern "win64" fn() -> u32 =
                std::mem::transmute(base + RVA_GET_TIME_MS);
            let sys_ms = get_time_ms();
            ((base + RVA_LAST_CTRL_INPUT_MS) as *mut u32).write_volatile(sys_ms);
            ((base + RVA_LAST_ACTIVITY_MS) as *mut u32).write_volatile(sys_ms);
        }
    }
}

unsafe extern "C" fn on_update_cached_frame(regs: *mut Regs) {
    let _ = std::panic::catch_unwind(|| {
        if !FREECAM_ACTIVE.load(Ordering::Acquire) {
            return;
        }
        let base = GAME_BASE.load(Ordering::Acquire);
        if config::block_idle_cam() {
            unsafe { refresh_idle_timers(base) };
        }
        if config::hair_fix() {
            let frame_ptr = unsafe { (*regs).rcx } as *mut u8;
            unsafe { camera::apply_to_cam_frame(frame_ptr, base) };
        }
    });
}

unsafe extern "C" fn on_viewport_from_frame(regs: *mut Regs) {
    let _ = std::panic::catch_unwind(|| {
        if !FREECAM_ACTIVE.load(Ordering::Acquire) {
            return;
        }
        let frame_ptr = unsafe { (*regs).rdx } as *mut u8;
        if frame_ptr.is_null() {
            return;
        }
        if !config::hair_fix() {
            let base = GAME_BASE.load(Ordering::Acquire);
            unsafe { camera::apply_to_cam_frame(frame_ptr, base) };
        } else if let Some(fov) = config::fov_override() {
            unsafe {
                (frame_ptr.add(camera::OFF_CAM_FRAME_FOV) as *mut f32).write_unaligned(fov);
            }
        }
    });
}

unsafe extern "win64" fn hook_is_idle_cam(cin_dir: usize) -> u8 {
    if FREECAM_ACTIVE.load(Ordering::Acquire) && config::block_idle_cam() {
        return 0;
    }
    let orig_addr = ORIG_IS_IDLE_CAM.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: unsafe extern "win64" fn(usize) -> u8 = unsafe { std::mem::transmute(orig_addr) };
        unsafe { orig(cin_dir) }
    } else {
        0
    }
}

fn block_game_input() -> bool {
    crate::player::clipping()
        || (FREECAM_ACTIVE.load(Ordering::Acquire) && config::freeze_player_input())
}

fn write_pad_reading(out_reading: *mut usize) {
    if out_reading.is_null() {
        return;
    }
    if crate::player::clipping() {
        let (rx, ry) = crate::freecam::noclip_pad_look_axes();
        input::set_look_pad(rx, ry);
    } else {
        input::set_look_pad(0.0, 0.0);
    }
    unsafe { out_reading.write(input::dummy_reading_ptr()) };
}

unsafe extern "win64" fn hook_pad_get_cur(dev: usize, out_reading: *mut usize) {
    if block_game_input() {
        write_pad_reading(out_reading);
        return;
    }
    let orig_addr = ORIG_PAD_GET_CUR.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: unsafe extern "win64" fn(usize, *mut usize) = unsafe { std::mem::transmute(orig_addr) };
        unsafe { orig(dev, out_reading) };
    }
}

unsafe extern "win64" fn hook_pad_get_next(dev: usize, out_reading: *mut usize, prev: usize) {
    if block_game_input() {
        if crate::player::clipping() {
            write_pad_reading(out_reading);
        } else if !out_reading.is_null() {
            unsafe { out_reading.write(0) };
        }
        return;
    }
    let orig_addr = ORIG_PAD_GET_NEXT.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: unsafe extern "win64" fn(usize, *mut usize, usize) =
            unsafe { std::mem::transmute(orig_addr) };
        unsafe { orig(dev, out_reading, prev) };
    }
}

unsafe extern "win64" fn hook_kbd_update() {
    let orig_addr = ORIG_KBD_UPDATE.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: unsafe extern "win64" fn() = unsafe { std::mem::transmute(orig_addr) };
        unsafe { orig() };
    }
    // Leave mouse look live while NoClip reads physical keys on the game fiber.
    if block_game_input() {
        let base = GAME_BASE.load(Ordering::Acquire);
        if base != 0 {
            unsafe {
                std::ptr::write_bytes((base + RVA_KBD_BUF_CUR) as *mut u8, 0, 0x100);
                std::ptr::write_bytes((base + RVA_KBD_BUF_DBL) as *mut u8, 0, 0x200);
            }
        }
    }
}

unsafe extern "win64" fn hook_look_pull(block: *mut u8, flag: u8, r8: u64, r9: u64) -> u64 {
    let base = GAME_BASE.load(Ordering::Acquire);
    let ret = if base != 0 {
        let orig: unsafe extern "win64" fn(*mut u8, u8, u64, u64) -> u64 =
            unsafe { std::mem::transmute(base + RVA_LOOK_PULL) };
        unsafe { orig(block, flag, r8, r9) }
    } else {
        0
    };
    if FREECAM_ACTIVE.load(Ordering::Acquire) && config::freeze_player_input() && !block.is_null() {
        unsafe {
            (block.add(0x00) as *mut f32).write_unaligned(0.0);
            (block.add(0x04) as *mut f32).write_unaligned(0.0);
        }
    }
    ret
}

// ---------------------------------------------------------------------------
// Installer
// ---------------------------------------------------------------------------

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

/// Verifies original bytes and installs the camera, idle-cam suppression, and input-freeze hooks.
/// Returns `true` if the core camera hook (`UPDATE_CACHED_FRAME_SITE`) was installed.
pub fn install_all(gm: GameModule) -> bool {
    let base = gm.base;
    super::log::log_info!(
        "found game image: base={base:#x} SizeOfImage={:#x} TimeDateStamp={:#x}",
        gm.size_of_image,
        gm.timestamp
    );

    // Pre-verify the primary camera hook before allocating or changing anything.
    let mut probe = [0u8; VERIFY_UPDATE_CACHED_FRAME_SITE.len()];
    let site_ok = safe_read(base + RVA_UPDATE_CACHED_FRAME_SITE, &mut probe);
    let cam_resume = if site_ok {
        decide_cam_site(
            &probe,
            base + RVA_UPDATE_CACHED_FRAME_SITE,
            base..base + gm.size_of_image as usize,
            is_exec_memory,
        )
    } else {
        Err("unreadable".to_string())
    };
    let Ok(cam_resume) = cam_resume else {
        super::log::log_info!(
            "ABORT: UPDATE_CACHED_FRAME_SITE ({:#x}) bytes mismatch; expected [{}], found [{}] ({}). No patches applied.",
            RVA_UPDATE_CACHED_FRAME_SITE,
            hex_bytes(&VERIFY_UPDATE_CACHED_FRAME_SITE),
            hex_bytes(&probe),
            cam_resume.err().unwrap_or_default()
        );
        return false;
    };
    let chained = cam_resume != base + RVA_UPDATE_CACHED_FRAME_TARGET;
    if chained {
        super::log::log_info!(
            "CHAINING: UPDATE_CACHED_FRAME_SITE @ RVA {RVA_UPDATE_CACHED_FRAME_SITE:#x} already redirected by another hook (target {cam_resume:#x}); resuming there after our callback"
        );
    }

    // Verify GetTimeInMilliseconds() prologue for idle-timer refresh.
    let mut time_probe = [0u8; VERIFY_GET_TIME_MS.len()];
    if safe_read(base + RVA_GET_TIME_MS, &mut time_probe) && time_probe == VERIFY_GET_TIME_MS {
        GET_TIME_MS_VERIFIED.store(true, Ordering::Release);
        super::log::log_info!("VERIFIED: GET_TIME_MS @ RVA {RVA_GET_TIME_MS:#x} (for idle-timer refresh)");
    } else {
        super::log::log_info!(
            "SKIPPED: GET_TIME_MS @ RVA {RVA_GET_TIME_MS:#x} byte mismatch (expected [{}], found [{}])",
            hex_bytes(&VERIFY_GET_TIME_MS),
            hex_bytes(&time_probe)
        );
    }

    let Some(page) = alloc_near_page(base, gm.size_of_image as usize) else {
        super::log::log_info!("ABORT: failed to allocate trampoline page within rel32 reach of {base:#x}");
        return false;
    };
    let mut arena = CodeArena { base: page, offset: 0, cap: 0x1000 };

    // Build all thunks / trampolines / relays into the RW page before making it RX.
    let cam_thunk = match arena.emit(&emit_before_thunk(
        on_update_cached_frame as *const () as usize,
        &[],
        cam_resume,
    )) {
        Ok(a) => a,
        Err(e) => {
            super::log::log_info!("ABORT: {e}");
            return false;
        }
    };

    let vp_thunk = arena
        .emit(&emit_before_thunk(
            on_viewport_from_frame as *const () as usize,
            &VERIFY_VIEWPORT_FROM_FRAME[..REPLACE_VIEWPORT_FROM_FRAME_LEN],
            base + RVA_VIEWPORT_FROM_FRAME + REPLACE_VIEWPORT_FROM_FRAME_LEN,
        ))
        .unwrap();

    let idle_tramp = arena
        .emit(&emit_abs_jmp(
            &VERIFY_IS_IDLE_CAM[..REPLACE_IS_IDLE_CAM_LEN],
            base + RVA_IS_IDLE_CAM + REPLACE_IS_IDLE_CAM_LEN,
        ))
        .unwrap();
    let idle_relay = arena
        .emit(&emit_abs_jmp(&[], hook_is_idle_cam as *const () as usize))
        .unwrap();

    let pad_cur_tramp = arena
        .emit(&emit_abs_jmp(
            &VERIFY_PAD_GET_CUR[..REPLACE_PAD_GET_CUR_LEN],
            base + RVA_PAD_GET_CUR + REPLACE_PAD_GET_CUR_LEN,
        ))
        .unwrap();
    let pad_cur_relay = arena
        .emit(&emit_abs_jmp(&[], hook_pad_get_cur as *const () as usize))
        .unwrap();

    let pad_next_tramp = arena
        .emit(&emit_abs_jmp(
            &VERIFY_PAD_GET_NEXT[..REPLACE_PAD_GET_NEXT_LEN],
            base + RVA_PAD_GET_NEXT + REPLACE_PAD_GET_NEXT_LEN,
        ))
        .unwrap();
    let pad_next_relay = arena
        .emit(&emit_abs_jmp(&[], hook_pad_get_next as *const () as usize))
        .unwrap();

    let kbd_tramp = arena
        .emit(&emit_abs_jmp(
            &VERIFY_KBD_UPDATE[..REPLACE_KBD_UPDATE_LEN],
            base + RVA_KBD_UPDATE + REPLACE_KBD_UPDATE_LEN,
        ))
        .unwrap();
    let kbd_relay = arena
        .emit(&emit_abs_jmp(&[], hook_kbd_update as *const () as usize))
        .unwrap();

    let look_relay = arena
        .emit(&emit_abs_jmp(&[], hook_look_pull as *const () as usize))
        .unwrap();

    // Darner and Tequila Native replace the keyboard update as a whole; their reader is then the original to call.
    let kbd_site = base + RVA_KBD_UPDATE;
    let mut kbd_expected = VERIFY_KBD_UPDATE;
    let mut kbd_orig = kbd_tramp;
    let mut kbd_probe = [0u8; VERIFY_KBD_UPDATE.len()];
    if safe_read(kbd_site, &mut kbd_probe)
        && let Ok(target) =
            decide_entry_jump(&kbd_probe, kbd_site, base..base + gm.size_of_image as usize, is_exec_memory)
    {
        super::log::log_info!("CHAINING: KBD_UPDATE already replaced by another hook (target {target:#x})");
        kbd_expected = kbd_probe;
        kbd_orig = target;
    }

    // Publish trampoline addresses and lock arena page as RX.
    GAME_BASE.store(base, Ordering::Release);
    ORIG_IS_IDLE_CAM.store(idle_tramp, Ordering::Release);
    ORIG_PAD_GET_CUR.store(pad_cur_tramp, Ordering::Release);
    ORIG_PAD_GET_NEXT.store(pad_next_tramp, Ordering::Release);
    ORIG_KBD_UPDATE.store(kbd_orig, Ordering::Release);

    let mut old_prot = 0u32;
    if unsafe { VirtualProtect(page as *mut c_void, 0x1000, PAGE_EXECUTE_READ, &mut old_prot) } == 0 {
        super::log::log_info!("ABORT: VirtualProtect(RX) on trampoline page failed (err={})", unsafe {
            GetLastError()
        });
        return false;
    }
    unsafe { FlushInstructionCache(GetCurrentProcess(), page as *const c_void, arena.offset) };
    super::log::log_info!(
        "allocated trampoline page at {:#x} ({} bytes used)",
        page as usize,
        arena.offset
    );

    // 1. Core camera hook: UPDATE_CACHED_FRAME_SITE (0x00c6cb20 -> 0x00f51cb0)
    let mut cam_patch = [0u8; 5];
    cam_patch[0] = 0xE8;
    match rel32(base + RVA_UPDATE_CACHED_FRAME_SITE + 5, cam_thunk) {
        Ok(r) => cam_patch[1..5].copy_from_slice(&r),
        Err(e) => {
            super::log::log_info!("ABORT: UPDATE_CACHED_FRAME_SITE {e}");
            return false;
        }
    }
    if let Err(e) = unsafe {
        verify_and_patch(
            "UPDATE_CACHED_FRAME_SITE",
            base + RVA_UPDATE_CACHED_FRAME_SITE,
            &probe,
            &cam_patch,
        )
    } {
        super::log::log_info!("ABORT: {e}");
        return false;
    }
    super::log::log_info!(
        "PATCH APPLIED: UPDATE_CACHED_FRAME_SITE @ RVA {RVA_UPDATE_CACHED_FRAME_SITE:#x} (target {cam_resume:#x}{})",
        if chained { ", chained" } else { ", original" }
    );

    // 2. Viewport-from-frame hook: supports HairFix=false fallback & post-larp FOV override
    apply_jmp_patch(
        "VIEWPORT_FROM_FRAME",
        base + RVA_VIEWPORT_FROM_FRAME,
        RVA_VIEWPORT_FROM_FRAME,
        &VERIFY_VIEWPORT_FROM_FRAME,
        REPLACE_VIEWPORT_FROM_FRAME_LEN,
        vp_thunk,
    );

    // 3. Cinematic idle camera suppression: IS_IDLE_CAM
    apply_jmp_patch(
        "IS_IDLE_CAM",
        base + RVA_IS_IDLE_CAM,
        RVA_IS_IDLE_CAM,
        &VERIFY_IS_IDLE_CAM,
        REPLACE_IS_IDLE_CAM_LEN,
        idle_relay,
    );

    // 3. Gamepad current reading freeze: PAD_GET_CUR
    apply_jmp_patch(
        "PAD_GET_CUR",
        base + RVA_PAD_GET_CUR,
        RVA_PAD_GET_CUR,
        &VERIFY_PAD_GET_CUR,
        REPLACE_PAD_GET_CUR_LEN,
        pad_cur_relay,
    );

    // 4. Gamepad next reading freeze: PAD_GET_NEXT
    apply_jmp_patch(
        "PAD_GET_NEXT",
        base + RVA_PAD_GET_NEXT,
        RVA_PAD_GET_NEXT,
        &VERIFY_PAD_GET_NEXT,
        REPLACE_PAD_GET_NEXT_LEN,
        pad_next_relay,
    );

    // 5. Keyboard update freeze: KBD_UPDATE
    apply_jmp_patch(
        "KBD_UPDATE",
        kbd_site,
        RVA_KBD_UPDATE,
        &kbd_expected,
        REPLACE_KBD_UPDATE_LEN,
        kbd_relay,
    );

    // Darner's TrueKeys wants these two call sites itself and falls back to a worse mouse look
    // when they are taken. The freecam overrides the camera anyway. Under Tequila Native a TrueKeys
    // mod may still come after this, and the player is held there as well.
    if crate::runtime().freecam_locks_input() {
        super::log::log_info!("SKIPPED: LOOK_PULL sites left to {}", crate::runtime().name());
        return true;
    }

    // 6 & 7. Direct mouse look_pull call-site freeze (no collision with larp/VODKA entry hook)
    apply_call_patch(
        "LOOK_PULL_SITE_1",
        base + RVA_LOOK_PULL_SITE_1,
        RVA_LOOK_PULL_SITE_1,
        &VERIFY_LOOK_PULL_SITE_1,
        look_relay,
    );
    apply_call_patch(
        "LOOK_PULL_SITE_2",
        base + RVA_LOOK_PULL_SITE_2,
        RVA_LOOK_PULL_SITE_2,
        &VERIFY_LOOK_PULL_SITE_2,
        look_relay,
    );

    true
}

fn apply_jmp_patch(
    name: &str,
    addr: usize,
    rva: usize,
    verify: &[u8],
    replace_len: usize,
    target: usize,
) {
    let mut patch = vec![0x90u8; replace_len];
    patch[0] = 0xE9;
    match rel32(addr + 5, target) {
        Ok(r) => patch[1..5].copy_from_slice(&r),
        Err(e) => {
            super::log::log_info!("PATCH SKIPPED: {name} @ RVA {rva:#x} ({e})");
            return;
        }
    }
    match unsafe { verify_and_patch(name, addr, verify, &patch) } {
        Ok(()) => super::log::log_info!("PATCH APPLIED: {name} @ RVA {rva:#x}"),
        Err(e) => super::log::log_info!("PATCH SKIPPED: {e}"),
    }
}

fn apply_call_patch(name: &str, addr: usize, rva: usize, verify: &[u8; 5], target: usize) {
    let mut patch = [0u8; 5];
    patch[0] = 0xE8;
    match rel32(addr + 5, target) {
        Ok(r) => patch[1..5].copy_from_slice(&r),
        Err(e) => {
            super::log::log_info!("PATCH SKIPPED: {name} @ RVA {rva:#x} ({e})");
            return;
        }
    }
    match unsafe { verify_and_patch(name, addr, verify, &patch) } {
        Ok(()) => super::log::log_info!("PATCH APPLIED: {name} @ RVA {rva:#x}"),
        Err(e) => super::log::log_info!("PATCH SKIPPED: {e}"),
    }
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

    const BASE: usize = 0x1_4000_0000;
    const IMG: usize = 0x0abc_e3a0;
    fn decide(b: [u8; 5], exec: bool) -> Result<usize, String> {
        decide_cam_site(&b, BASE + RVA_UPDATE_CACHED_FRAME_SITE, BASE..BASE + IMG, |_| exec)
    }

    #[test]
    fn cam_site_original_bytes() {
        assert_eq!(decide(VERIFY_UPDATE_CACHED_FRAME_SITE, false), Ok(BASE + RVA_UPDATE_CACHED_FRAME_TARGET));
    }

    #[test]
    fn cam_site_launcher_redirect() {
        assert_eq!(decide([0xE8, 0xDB, 0x34, 0x2E, 0xFF], true), Ok(0x1_3FF5_0000));
    }

    #[test]
    fn cam_site_rejects_bad_cases() {
        assert!(decide([0xE9, 0xDB, 0x34, 0x2E, 0xFF], true).is_err()); // not a call
        assert!(decide([0xE8, 0x10, 0x00, 0x00, 0x00], true).is_err()); // inside image, not original
        assert!(decide([0xE8, 0xDB, 0x34, 0x2E, 0xFF], false).is_err()); // not executable
    }

    #[test]
    fn entry_jump_of_another_hook() {
        let site = BASE + RVA_KBD_UPDATE;
        let decide = |b: &[u8], exec: bool| decide_entry_jump(b, site, BASE..BASE + IMG, |_| exec);
        let darner = [0xE9, 0xAB, 0xE5, 0xB6, 0xFB, 0xCC, 0xCC, 0xCC];
        assert_eq!(decide(&darner, true), Ok(0x1_3FF1_01E0));
        assert!(decide(&darner, false).is_err()); // not executable
        assert!(decide(&[0xE9, 0x10, 0, 0, 0], true).is_err()); // inside the image
        assert!(decide(&VERIFY_KBD_UPDATE, true).is_err()); // original code
    }

    #[test]
    fn exec_protection_rules() {
        assert!(prot_is_exec(MEM_COMMIT, 0x20));
        assert!(prot_is_exec(MEM_COMMIT, 0x40));
        assert!(!prot_is_exec(MEM_COMMIT, 0x04));
        assert!(!prot_is_exec(MEM_COMMIT, 0x20 | 0x100));
        assert!(!prot_is_exec(MEM_RESERVE, 0x20));
    }

    #[test]
    fn before_thunk_structure() {
        let t = emit_before_thunk(0x1122_3344_5566_7788, &[], 0x140f5_1cb0);
        assert_eq!(t[0], 0x9C); // pushfq
        assert_eq!(&t[t.len() - 14..t.len() - 8], &[0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(&t[t.len() - 8..], &0x140f5_1cb0u64.to_le_bytes());
    }
}
